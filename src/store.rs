//! The SQLite database: the only code in ferrodo that talks to SQLite.

mod migrations;

use std::fs::{DirBuilder, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use rusqlite::{Connection, ErrorCode};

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
    /// - Every connection uses foreign keys, `synchronous=NORMAL`, WAL mode
    ///   and waits up to 5 seconds for another process's lock.
    /// - A database written by a newer `fdo` is refused before anything is
    ///   written to it.
    /// - Before an existing database is migrated, a backup
    ///   `<path>.bak-v<old version>` is written next to it.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] if the directory or file cannot be created,
    /// [`Error::Database`] if SQLite fails (including "file is not a
    /// database"), [`Error::SchemaTooNew`] for a database from a newer `fdo`.
    pub fn open(path: &Path) -> Result<Self> {
        create_private_file(path)?;

        let open_error = |source| Error::Database {
            context: format!("cannot open database {}", path.display()),
            source,
        };
        let mut conn = Connection::open(path).map_err(open_error)?;
        conn.busy_timeout(LOCK_WAIT).map_err(open_error)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(open_error)?;
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(open_error)?;

        // Refuse a newer schema before anything writes to the file.
        let version = user_version(&conn).map_err(open_error)?;
        if version > SCHEMA_VERSION {
            return Err(Error::SchemaTooNew {
                found: version,
                supported: SCHEMA_VERSION,
            });
        }

        enable_wal(&conn).map_err(open_error)?;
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
}

/// Creates the database file's directory (`0700`) and the file itself
/// (`0600`) if they don't exist yet. Existing ones are left as they are.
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

    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
    {
        // Already exists (maybe created a moment ago by another `fdo`): fine.
        Ok(_) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(source) => Err(Error::Io {
            context: format!("cannot create database file {}", path.display()),
            source,
        }),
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
fn enable_wal(conn: &Connection) -> rusqlite::Result<()> {
    let deadline = Instant::now() + LOCK_WAIT;
    loop {
        match conn
            .pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get::<_, String>(0))
        {
            Ok(_mode) => return Ok(()),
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
            let conn = Connection::open(&path).unwrap();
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

    #[test]
    fn garbage_file_is_not_a_database() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("ferrodo.db");
        let garbage = b"hello, not sqlite\n";
        fs::write(&path, garbage).unwrap();

        let err = Store::open(&path).err().unwrap();
        assert!(matches!(err, Error::Database { .. }), "{err:?}");
        assert!(err.report().contains("not a database"), "{}", err.report());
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
}
