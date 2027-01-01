//! The SQLite database: the only code in ferrodo that talks to SQLite.

#[cfg(test)]
mod access_tests;
mod migrations;
mod read;
mod rows;
mod undo;
mod write;

use std::fs::{self, DirBuilder, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use jiff::Timestamp;
use rusqlite::{Connection, ErrorCode, OpenFlags, TransactionBehavior};
use ulid::Ulid;

pub(crate) use read::Reader;
pub(crate) use write::Writer;

pub use migrations::SCHEMA_VERSION;

use crate::{Error, Result};

/// How long to wait for another process's lock before giving up.
const LOCK_WAIT: Duration = Duration::from_secs(5);

/// How often to retry switching a database to WAL mode while it is locked.
const WAL_RETRY_INTERVAL: Duration = Duration::from_millis(50);

/// An open, migrated ferrodo database.
#[derive(Debug)]
pub struct Store {
    conn: Connection,
}

impl Store {
    /// Opens the database at `path`, creating it if needed, and brings its
    /// schema up to [`SCHEMA_VERSION`].
    ///
    /// - Missing directories are created readable only by the user (`0700`),
    ///   and a new database file likewise (`0600`). Existing ones keep their
    ///   permissions.
    /// - Every connection uses foreign keys, WAL mode with
    ///   `synchronous=NORMAL` (`FULL` on a filesystem that can't do WAL), and
    ///   waits up to 5 seconds for another process's lock.
    /// - Another program's SQLite file, and a database written by a newer
    ///   `fdo`, are refused before anything is written to them.
    /// - Before an existing database is migrated, a backup
    ///   `<path>.bak-v<old version>` is written next to it.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] if the directory or file cannot be created,
    /// [`Error::Database`] if SQLite fails (including "file is not a
    /// database"), [`Error::NotFerrodoDatabase`] for another program's
    /// database, [`Error::SchemaTooNew`] for a database from a newer `fdo`.
    pub fn open(path: &Path) -> Result<Self> {
        create_private_file(path)?;

        let open_error = |source| Error::Database {
            context: format!("cannot open database {}", path.display()),
            source,
        };
        let mut conn = connect(path).map_err(open_error)?;
        conn.busy_timeout(LOCK_WAIT).map_err(open_error)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(open_error)?;

        // Refuse other programs' databases and newer schemas before anything
        // writes to the file.
        let not_ours = || Error::NotFerrodoDatabase {
            path: path.display().to_string(),
        };
        // A file that isn't a database at all (a text file) is reported
        // like another program's database, not as a raw SQLite error.
        let ours = is_ferrodo_or_empty(&conn).map_err(|err| {
            if is_not_a_database(&err) {
                not_ours()
            } else {
                open_error(err)
            }
        })?;
        if !ours {
            return Err(not_ours());
        }
        let version = user_version(&conn).map_err(open_error)?;
        if version > SCHEMA_VERSION {
            return Err(Error::SchemaTooNew {
                found: version,
                supported: SCHEMA_VERSION,
            });
        }

        let journal_mode = enable_wal(&conn).map_err(open_error)?;
        conn.pragma_update(None, "synchronous", synchronous_for(&journal_mode))
            .map_err(open_error)?;
        if version < SCHEMA_VERSION {
            migrations::migrate(&mut conn, path, migrations::MIGRATIONS)?;
        }
        Ok(Self { conn })
    }

    /// The schema version of the open database.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] if it cannot be read.
    pub fn schema_version(&self) -> Result<u32> {
        user_version(&self.conn).map_err(|source| Error::Database {
            context: "cannot read schema version".to_string(),
            source,
        })
    }

    /// SQLite's `PRAGMA data_version` for this connection: it changes when
    /// another connection commits, so a long-running reader (the TUI) can
    /// tell when to reload.
    ///
    /// # Errors
    ///
    /// [`Error::Database`] if it cannot be read.
    pub fn data_version(&mut self) -> Result<i64> {
        self.conn
            .pragma_query_value(None, "data_version", |row| row.get(0))
            .map_err(|source| Error::Database {
                context: "cannot read the database's data version".to_string(),
                source,
            })
    }

    /// Runs `f` in a read transaction, so all its queries see one snapshot.
    pub(crate) fn read<T>(&mut self, f: impl FnOnce(&Reader<'_>) -> Result<T>) -> Result<T> {
        let tx = self.conn.transaction().map_err(read::read_error)?;
        let value = f(&Reader { conn: &tx })?;
        tx.commit().map_err(read::read_error)?;
        Ok(value)
    }

    /// Runs `f` as one user operation: one `BEGIN IMMEDIATE` transaction and
    /// one undo group. If `f` fails, nothing is changed.
    ///
    /// `BEGIN IMMEDIATE` takes the write lock up front: in WAL mode a
    /// transaction that reads first and writes later can fail at once when
    /// another process wrote in between.
    pub(crate) fn write<T>(
        &mut self,
        op: &Operation,
        f: impl FnOnce(&mut Writer<'_>) -> Result<T>,
    ) -> Result<T> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(write::write_error)?;
        let millis = u64::try_from(op.now.as_millisecond()).unwrap_or(0);
        let group = Ulid::from_parts(millis, Ulid::generate().random()).to_string();
        let mut writer = Writer {
            conn: &tx,
            group,
            description: op.description.clone(),
            now: rows::timestamp_text(op.now),
        };
        let value = f(&mut writer)?;
        writer.finish()?;
        undo::trim(&tx, op.undo_depth)?;
        tx.commit().map_err(write::write_error)?;
        Ok(value)
    }

    /// Undoes the newest operation, in one `BEGIN IMMEDIATE` transaction,
    /// and returns its description; `None` if there is nothing to undo.
    /// Restored rows get `updated_at = now`. Undo itself is not logged, so
    /// there is no redo.
    pub(crate) fn undo(&mut self, now: Timestamp) -> Result<Option<String>> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(write::write_error)?;
        let description = undo::undo_newest(&tx, &rows::timestamp_text(now))?;
        tx.commit().map_err(write::write_error)?;
        Ok(description)
    }

    /// Shortens the lock wait so busy-database tests run quickly.
    #[cfg(test)]
    fn set_busy_timeout(&self, wait: Duration) {
        self.conn.busy_timeout(wait).unwrap();
    }
}

/// One user-level change, as the undo log records it.
#[derive(Debug, Clone)]
pub(crate) struct Operation {
    /// What it does, e.g. `"complete 12"`; undo reports it.
    pub description: String,
    /// The command's single "now", already truncated to milliseconds.
    pub now: Timestamp,
    /// How many undo groups to keep after this write.
    pub undo_depth: usize,
}

/// Opens a connection to an existing database file.
///
/// Unlike rusqlite's default, SQLite may not create the file (that is done
/// by [`create_private_file`], with private permissions) and may not read a
/// path starting with `file:` as a URI.
fn connect(path: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
}

/// Creates the database file's directory (`0700`) and the file itself
/// (`0600`) if they don't exist yet. Existing ones are left as they are.
///
/// Symlinks are followed: a link to a file that doesn't exist yet gets its
/// target created, privately.
fn create_private_file(path: &Path) -> Result<()> {
    if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        // `recursive` succeeds for a directory that already exists and only
        // applies the mode to directories it creates.
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|source| Error::Io {
                context: format!("cannot create data directory {}", dir.display()),
                source,
            })?;
    }

    let create_error = |source| Error::Io {
        context: format!("cannot create database file {}", path.display()),
        source,
    };
    // `metadata` follows symlinks, so a dangling link counts as missing.
    match fs::metadata(path) {
        Ok(_) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            // Not `create_new`: that refuses to follow a symlink. Two `fdo`s
            // creating the file at the same moment is fine; nothing is
            // truncated.
            OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .mode(0o600)
                .open(path)
                .map(drop)
                .map_err(create_error)
        }
        Err(err) => Err(create_error(err)),
    }
}

/// Whether SQLite refused the file as not a database at all.
fn is_not_a_database(err: &rusqlite::Error) -> bool {
    matches!(
        err,
        rusqlite::Error::SqliteFailure(failure, _)
            if failure.code == rusqlite::ErrorCode::NotADatabase
    )
}

/// Whether the database is ferrodo's (it carries [`migrations::APPLICATION_ID`])
/// or brand new (no ID, no version, no tables). Anything else belongs to
/// another program.
///
/// All three values are read in one statement, so they come from one
/// snapshot. Read separately, another `fdo` could create the schema in
/// between: "no ID yet" followed by "has tables" looks like a foreign file.
fn is_ferrodo_or_empty(conn: &Connection) -> rusqlite::Result<bool> {
    let (app_id, version, objects): (i32, u32, i64) = conn.query_row(
        "SELECT (SELECT application_id FROM pragma_application_id()),
                (SELECT user_version FROM pragma_user_version()),
                (SELECT count(*) FROM sqlite_master)",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    Ok(app_id == migrations::APPLICATION_ID || (app_id == 0 && version == 0 && objects == 0))
}

/// The `synchronous` setting that is safe with `journal_mode`: `NORMAL` is
/// crash-safe in WAL mode, but in rollback-journal modes it can corrupt the
/// database on power loss, so they get `FULL`.
fn synchronous_for(journal_mode: &str) -> &'static str {
    if journal_mode.eq_ignore_ascii_case("wal") {
        "NORMAL"
    } else {
        "FULL"
    }
}

/// The schema version stored in the database header.
fn user_version(conn: &Connection) -> rusqlite::Result<u32> {
    conn.pragma_query_value(None, "user_version", |row| row.get(0))
}

/// Switches the database to WAL mode.
///
/// The first switch of a file to WAL fails at once with "database is locked"
/// if another connection holds a lock (it does not use the busy timeout), so
/// it is retried for up to [`LOCK_WAIT`]. A filesystem that can't do WAL
/// leaves the database in its old mode; that is accepted.
///
/// Returns the journal mode now in effect (`"wal"` normally).
fn enable_wal(conn: &Connection) -> rusqlite::Result<String> {
    let deadline = Instant::now() + LOCK_WAIT;
    loop {
        match conn
            .pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get::<_, String>(0))
        {
            Ok(mode) => return Ok(mode),
            Err(err)
                if err.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
                    && Instant::now() < deadline =>
            {
                thread::sleep(WAL_RETRY_INTERVAL);
            }
            Err(err) => return Err(err),
        }
    }
}

#[cfg(test)]
mod tests {

    use super::*;
    use std::fs;
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    use std::path::Path;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use rusqlite::Connection;

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn pragma_text(conn: &Connection, name: &str) -> String {
        conn.query_row(&format!("PRAGMA {name}"), [], |row| row.get(0))
            .unwrap()
    }

    fn pragma_int(conn: &Connection, name: &str) -> i64 {
        conn.query_row(&format!("PRAGMA {name}"), [], |row| row.get(0))
            .unwrap()
    }

    fn has_backup(dir: &Path) -> bool {
        fs::read_dir(dir).unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains(".bak-")
        })
    }

    #[test]
    fn open_creates_private_directory_and_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("a").join("b").join("ferrodo.db");
        Store::open(&path).unwrap();
        assert_eq!(mode(&tmp.path().join("a")), 0o700);
        assert_eq!(mode(&tmp.path().join("a").join("b")), 0o700);
        assert_eq!(mode(&path), 0o600);
    }

    #[test]
    fn open_keeps_existing_directory_mode() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("data");
        fs::DirBuilder::new().mode(0o755).create(&dir).unwrap();
        Store::open(&dir.join("ferrodo.db")).unwrap();
        assert_eq!(mode(&dir), 0o755);
    }

    #[test]
    fn open_sets_connection_pragmas() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(&tmp.path().join("ferrodo.db")).unwrap();
        assert_eq!(pragma_text(&store.conn, "journal_mode"), "wal");
        assert_eq!(pragma_int(&store.conn, "foreign_keys"), 1);
        assert_eq!(pragma_int(&store.conn, "synchronous"), 1); // NORMAL
        assert_eq!(pragma_int(&store.conn, "busy_timeout"), 5000);
    }

    #[test]
    fn fresh_database_is_migrated() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(&tmp.path().join("ferrodo.db")).unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        assert!(!has_backup(tmp.path()));
    }

    #[test]
    fn reopen_is_harmless() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("ferrodo.db");
        drop(Store::open(&path).unwrap());
        let store = Store::open(&path).unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        assert!(!has_backup(tmp.path()));
    }

    #[test]
    fn newer_schema_is_refused_untouched() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("ferrodo.db");
        {
            // A ferrodo database from a future version: our ID, schema v2.
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "application_id", migrations::APPLICATION_ID)
                .unwrap();
            conn.pragma_update(None, "user_version", 2).unwrap();
        }

        let err = Store::open(&path).err().unwrap();
        assert!(
            matches!(
                err,
                Error::SchemaTooNew {
                    found: 2,
                    supported: 1
                }
            ),
            "{err:?}"
        );

        let conn = Connection::open(&path).unwrap();
        assert_eq!(pragma_int(&conn, "user_version"), 2);
        assert_eq!(pragma_text(&conn, "journal_mode"), "delete");
        assert!(!tmp.path().join("ferrodo.db-wal").exists());
    }

    #[test]
    fn first_wal_switch_waits_for_a_lock() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("ferrodo.db");
        {
            // A v1 database still in the default rollback-journal mode.
            let mut conn = Connection::open(&path).unwrap();
            migrations::migrate(&mut conn, &path, migrations::MIGRATIONS).unwrap();
        }

        // Another process holds a write lock for a while.
        let (locked, wait_for_lock) = mpsc::channel();
        let holder_path = path.clone();
        let holder = thread::spawn(move || {
            let mut conn = Connection::open(&holder_path).unwrap();
            let tx = conn.transaction().unwrap();
            tx.execute(
                "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('P', 'p', 't', 't')",
                [],
            )
            .unwrap();
            locked.send(()).unwrap();
            thread::sleep(Duration::from_millis(200));
            tx.commit().unwrap();
        });
        wait_for_lock.recv().unwrap();

        let store = Store::open(&path).unwrap();
        holder.join().unwrap();
        assert_eq!(pragma_text(&store.conn, "journal_mode"), "wal");
    }

    /// Many `fdo`s opening the same brand-new file at once must all see a
    /// ferrodo database (or an empty one), never "another program's". The
    /// race is timing-dependent, so this repeats it many times with the
    /// openers released together.
    #[test]
    fn simultaneous_opens_of_a_new_file_all_succeed() {
        // 40 rounds failed in 8 of 10 runs before the fix (2026-11-29).
        const ROUNDS: usize = 40;
        const OPENERS: usize = 8;
        for round in 0..ROUNDS {
            let tmp = tempfile::tempdir().unwrap();
            let path = tmp.path().join("ferrodo.db");
            let start = std::sync::Arc::new(std::sync::Barrier::new(OPENERS));
            let openers: Vec<_> = (0..OPENERS)
                .map(|_| {
                    let path = path.clone();
                    let start = start.clone();
                    thread::spawn(move || {
                        start.wait();
                        Store::open(&path).map(drop)
                    })
                })
                .collect();
            for opener in openers {
                let result = opener.join().unwrap();
                assert!(result.is_ok(), "round {round}: {result:?}");
            }
        }
    }

    #[test]
    fn concurrent_opens_create_one_schema() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("ferrodo.db");
        let openers: Vec<_> = (0..2)
            .map(|_| {
                let path = path.clone();
                thread::spawn(move || Store::open(&path).map(drop))
            })
            .collect();
        for opener in openers {
            opener.join().unwrap().unwrap();
        }

        let conn = Connection::open(&path).unwrap();
        assert_eq!(pragma_int(&conn, "user_version"), 1);
        let rows: i64 = conn
            .query_row(
                "SELECT count(*) FROM meta WHERE key = 'next_short_id'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(rows, 1);
    }

    #[test]
    fn parent_is_a_file() {
        let tmp = tempfile::tempdir().unwrap();
        let not_a_dir = tmp.path().join("notadir");
        fs::write(&not_a_dir, b"").unwrap();

        let err = Store::open(&not_a_dir.join("ferrodo.db")).err().unwrap();
        let Error::Io { context, .. } = &err else {
            panic!("expected Io, got {err:?}");
        };
        assert!(context.contains("notadir"), "{context}");
    }

    /// Asserts that opening `path` is refused as "not a ferrodo database" and
    /// that the file's bytes and journal mode are unchanged.
    fn assert_refused_untouched(dir: &Path, path: &Path) {
        let before = fs::read(path).unwrap();
        let err = Store::open(path).err().unwrap();
        assert!(matches!(err, Error::NotFerrodoDatabase { .. }), "{err:?}");
        assert_eq!(fs::read(path).unwrap(), before);
        assert!(!dir.join("other.db-wal").exists());
        let conn = Connection::open(path).unwrap();
        assert_eq!(pragma_text(&conn, "journal_mode"), "delete");
    }

    #[test]
    fn other_programs_database_is_refused_untouched() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("other.db");
        Connection::open(&path)
            .unwrap()
            .execute_batch("CREATE TABLE bookmarks (url TEXT);")
            .unwrap();
        assert_refused_untouched(tmp.path(), &path);
    }

    #[test]
    fn other_application_id_is_refused_untouched() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("other.db");
        Connection::open(&path)
            .unwrap()
            .pragma_update(None, "application_id", 1234)
            .unwrap();
        assert_refused_untouched(tmp.path(), &path);
    }

    #[test]
    fn other_programs_versioned_database_is_refused_untouched() {
        // Not mistaken for a newer ferrodo schema either.
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("other.db");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE notes (body TEXT);")
            .unwrap();
        conn.pragma_update(None, "user_version", 7).unwrap();
        drop(conn);
        assert_refused_untouched(tmp.path(), &path);
    }

    #[test]
    fn garbage_file_is_not_a_database() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("ferrodo.db");
        let garbage = b"hello, not sqlite\n";
        fs::write(&path, garbage).unwrap();

        // Reported like another program's database, with its hint, not as a
        // raw SQLite error.
        let err = Store::open(&path).err().unwrap();
        assert!(matches!(err, Error::NotFerrodoDatabase { .. }), "{err:?}");
        assert!(err.hint().is_some());
        assert_eq!(fs::read(&path).unwrap(), garbage);
    }

    #[test]
    fn path_is_a_directory() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(Store::open(tmp.path()).is_err());
    }

    #[test]
    fn unwritable_parent_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("locked");
        fs::DirBuilder::new().mode(0o500).create(&dir).unwrap();
        let path = dir.join("ferrodo.db");

        let result = Store::open(&path);
        let created_anyway = path.exists(); // running as root ignores modes
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        if created_anyway {
            return;
        }

        let err = result.err().unwrap();
        let Error::Io { context, .. } = &err else {
            panic!("expected Io, got {err:?}");
        };
        assert!(context.contains("cannot create database file"), "{context}");
    }

    #[test]
    fn odd_path_opens() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("tâches").join("it's").join("ferrodo.db");
        let store = Store::open(&path).unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
    }

    #[test]
    fn dangling_symlink_target_is_created_private() {
        // e.g. ~/.local/share/ferrodo/ferrodo.db -> ~/Sync/ferrodo.db
        // before the first run.
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("synced.db");
        let link = tmp.path().join("ferrodo.db");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        Store::open(&link).unwrap();
        assert_eq!(mode(&target), 0o600);
    }

    #[test]
    fn synchronous_is_full_without_wal() {
        // WAL makes NORMAL safe; the rollback journal needs FULL.
        assert_eq!(synchronous_for("wal"), "NORMAL");
        assert_eq!(synchronous_for("delete"), "FULL");
        assert_eq!(synchronous_for("truncate"), "FULL");
    }

    #[test]
    fn data_version_changes_after_another_connection_writes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ferrodo.db");
        let mut watcher = Store::open(&path).unwrap();
        let before = watcher.data_version().unwrap();
        let other = Connection::open(&path).unwrap();
        other
            .execute("INSERT INTO meta (key, value) VALUES ('x', 'y')", [])
            .unwrap();
        assert_ne!(watcher.data_version().unwrap(), before);
    }

    #[test]
    fn data_version_is_stable_without_writes() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("ferrodo.db")).unwrap();
        let first = store.data_version().unwrap();
        assert_eq!(store.data_version().unwrap(), first);
    }
}
