//! Schema migrations.
//!
//! `PRAGMA user_version` holds the schema version. Migration *n* in
//! [`MIGRATIONS`] (counting from 1) brings the schema from version *n − 1* to
//! *n*. Migrations are only ever appended: a released one is never edited.

use std::fs::{self, OpenOptions};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, TransactionBehavior};

use crate::{Error, Result};

/// The schema version this build of ferrodo creates and understands.
pub const SCHEMA_VERSION: u32 = 1;

/// Marks a file as a ferrodo database (`PRAGMA application_id`), so ferrodo
/// never mistakes another program's SQLite file for its own. The bytes spell
/// "fdo!" in ASCII.
pub const APPLICATION_ID: i32 = 0x6664_6F21;

/// Every migration, oldest first.
pub(crate) const MIGRATIONS: &[&str] = &[MIGRATION_1];

/// Version 1: the initial schema. The `application_id` value must equal
/// [`APPLICATION_ID`] (a test checks this).
const MIGRATION_1: &str = "
PRAGMA application_id = 1717858081;

CREATE TABLE meta (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
INSERT INTO meta (key, value) VALUES ('next_short_id', '1');

CREATE TABLE projects (
  id          TEXT PRIMARY KEY,
  name        TEXT NOT NULL,
  created_at  TEXT NOT NULL,
  updated_at  TEXT NOT NULL,
  deleted_at  TEXT
);
CREATE UNIQUE INDEX projects_name_live
  ON projects(name COLLATE NOCASE) WHERE deleted_at IS NULL;

CREATE TABLE tags (
  id          TEXT PRIMARY KEY,
  name        TEXT NOT NULL,            -- stored lowercase
  created_at  TEXT NOT NULL,
  updated_at  TEXT NOT NULL,
  deleted_at  TEXT
);
CREATE UNIQUE INDEX tags_name_live ON tags(name) WHERE deleted_at IS NULL;

CREATE TABLE tasks (
  id            TEXT PRIMARY KEY,
  short_id      INTEGER NOT NULL UNIQUE,
  title         TEXT NOT NULL CHECK (length(trim(title)) BETWEEN 1 AND 500),
  notes         TEXT,
  status        TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open','done')),
  priority      INTEGER NOT NULL DEFAULT 0 CHECK (priority BETWEEN 0 AND 3),
                -- 0 none, 1 low, 2 med, 3 high
  due_date      TEXT,
  project_id    TEXT REFERENCES projects(id),
  parent_id     TEXT REFERENCES tasks(id),
  recur_rule    TEXT,                    -- canonical rule text, NULL = not recurring
  recur_anchor  TEXT,                    -- date the series is computed from
  completed_at  TEXT,
  created_at    TEXT NOT NULL,
  updated_at    TEXT NOT NULL,
  deleted_at    TEXT,
  CHECK ((status = 'done') = (completed_at IS NOT NULL)),
  CHECK ((recur_rule IS NULL) = (recur_anchor IS NULL)),
  CHECK (recur_rule IS NULL OR due_date IS NOT NULL)
);
CREATE INDEX tasks_parent  ON tasks(parent_id);
CREATE INDEX tasks_project ON tasks(project_id);
CREATE INDEX tasks_due     ON tasks(due_date) WHERE deleted_at IS NULL;
CREATE INDEX tasks_status  ON tasks(status)   WHERE deleted_at IS NULL;

CREATE TABLE task_tags (
  task_id  TEXT NOT NULL REFERENCES tasks(id),
  tag_id   TEXT NOT NULL REFERENCES tags(id),
  PRIMARY KEY (task_id, tag_id)
);

CREATE TABLE undo_log (
  seq          INTEGER PRIMARY KEY AUTOINCREMENT,
  group_id     TEXT NOT NULL,            -- ULID: one user operation
  description  TEXT NOT NULL,            -- e.g. 'complete 12'
  table_name   TEXT NOT NULL,
  row_key      TEXT NOT NULL,            -- primary key (task_tags: 'task_id|tag_id')
  before_json  TEXT,                     -- NULL = row did not exist before
  created_at   TEXT NOT NULL
);
CREATE INDEX undo_log_group ON undo_log(group_id);
";

/// Brings the database at `path`, open as `conn`, up to the last version in
/// `migrations`.
///
/// Everything happens in one `BEGIN IMMEDIATE` transaction, which no other
/// process can hold at the same time and which blocks other writers. Inside
/// it: the version is read again (another process may have migrated
/// already); if the old version is above 0, a backup `<path>.bak-v<old>` is
/// written first; then all pending migrations run and the new version is
/// set. If anything fails, nothing changes.
///
/// # Errors
///
/// [`Error::SchemaTooNew`] if the database is newer than `migrations`;
/// [`Error::Database`] or [`Error::Io`] if the backup or a migration fails.
pub(crate) fn migrate(conn: &mut Connection, path: &Path, migrations: &[&str]) -> Result<()> {
    let target = u32::try_from(migrations.len()).unwrap_or(u32::MAX);
    let database_error = |context: String| move |source| Error::Database { context, source };
    let lock_context = || format!("cannot migrate database {}", path.display());

    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(database_error(lock_context()))?;
    let old: u32 = tx
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(database_error(lock_context()))?;

    if old > target {
        return Err(Error::SchemaTooNew {
            found: old,
            supported: target,
        });
    }
    if old < target {
        if old > 0 {
            backup(path, old)?;
        }
        let step_context = format!(
            "cannot migrate database {} to schema v{target}",
            path.display()
        );
        for sql in &migrations[old as usize..] {
            tx.execute_batch(sql)
                .map_err(database_error(step_context.clone()))?;
        }
        tx.pragma_update(None, "user_version", target)
            .map_err(database_error(step_context))?;
    }
    tx.commit().map_err(database_error(lock_context()))
}

/// The backup written before migrating from version `old`.
fn backup_path(path: &Path, old: u32) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".bak-v{old}"));
    PathBuf::from(name)
}

/// Writes a consistent copy of the database at `path` to its backup path.
///
/// Called while the migration lock is held, so nothing changes during the
/// copy. `VACUUM` is not allowed inside a transaction, so the copy is made
/// through a second connection; `VACUUM INTO` includes changes still in the
/// `-wal` file, which a plain file copy could miss.
fn backup(path: &Path, old: u32) -> Result<()> {
    let target = backup_path(path, old);
    let context = format!("cannot back up database to {}", target.display());
    let io_error = |source| Error::Io {
        context: context.clone(),
        source,
    };

    // An existing backup comes from an earlier attempt; this one is newer.
    match fs::remove_file(&target) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(io_error(err)),
    }
    // Create it empty and private first: VACUUM INTO keeps an empty file's
    // permissions, and would otherwise create it readable by everyone.
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&target)
        .map_err(io_error)?;

    // The path goes in as raw bytes, so any Linux path works, including ones
    // that are not valid UTF-8.
    let target_bytes = target.as_os_str().as_bytes();
    let copied = super::connect(path)
        .and_then(|reader| reader.execute("VACUUM INTO CAST(?1 AS TEXT)", [target_bytes]));
    if let Err(source) = copied {
        // Don't leave an empty or partial file that looks like a backup.
        let _ = fs::remove_file(&target);
        return Err(Error::Database { context, source });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use tempfile::TempDir;

    /// Migration 1 plus one extra step, to exercise upgrades and backups.
    const FAKE: &[&str] = &[MIGRATION_1, "CREATE TABLE extra (x INTEGER);"];
    /// Migration 1 plus a step that fails halfway.
    const FAILING: &[&str] = &[MIGRATION_1, "CREATE TABLE half (x); THIS IS NOT SQL;"];

    fn temp_db() -> (TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ferrodo.db");
        (dir, path)
    }

    fn open_wal(path: &Path) -> Connection {
        let conn = Connection::open(path).unwrap();
        let mode: String = conn
            .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        conn
    }

    fn version(conn: &Connection) -> u32 {
        conn.pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap()
    }

    fn has_table(conn: &Connection, name: &str) -> bool {
        conn.query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [name],
            |row| row.get::<_, i64>(0),
        )
        .unwrap()
            == 1
    }

    fn backup_of(path: &Path, version: u32) -> PathBuf {
        let mut name = path.as_os_str().to_owned();
        name.push(format!(".bak-v{version}"));
        PathBuf::from(name)
    }

    /// A v1 database with one project row that is still in the WAL file.
    fn v1_with_a_project(path: &Path) -> Connection {
        let mut conn = open_wal(path);
        migrate(&mut conn, path, MIGRATIONS).unwrap();
        conn.execute(
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('P1', 'work', 't', 't')",
            [],
        )
        .unwrap();
        conn
    }

    #[test]
    fn schema_version_matches_the_list() {
        assert_eq!(SCHEMA_VERSION as usize, MIGRATIONS.len());
    }

    #[test]
    fn fresh_database_gets_schema_1() {
        let (_dir, path) = temp_db();
        let mut conn = open_wal(&path);
        migrate(&mut conn, &path, MIGRATIONS).unwrap();

        assert_eq!(version(&conn), 1);
        for table in ["meta", "projects", "tags", "tasks", "task_tags", "undo_log"] {
            assert!(has_table(&conn, table), "{table}");
        }
        let next: String = conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'next_short_id'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(next, "1");
        assert!(!backup_of(&path, 0).exists());
        let app_id: i32 = conn
            .pragma_query_value(None, "application_id", |row| row.get(0))
            .unwrap();
        assert_eq!(app_id, APPLICATION_ID);
    }

    #[test]
    fn current_database_is_left_alone() {
        let (_dir, path) = temp_db();
        let mut conn = open_wal(&path);
        migrate(&mut conn, &path, MIGRATIONS).unwrap();
        migrate(&mut conn, &path, MIGRATIONS).unwrap();
        assert_eq!(version(&conn), 1);
        assert!(!backup_of(&path, 1).exists());
    }

    #[test]
    fn schema_checks_are_in_place() {
        let (_dir, path) = temp_db();
        let mut conn = open_wal(&path);
        conn.pragma_update(None, "foreign_keys", "ON").unwrap();
        migrate(&mut conn, &path, MIGRATIONS).unwrap();

        let done_without_time = conn.execute(
            "INSERT INTO tasks (id, short_id, title, status, created_at, updated_at)
             VALUES ('T1', 1, 'x', 'done', 't', 't')",
            [],
        );
        assert!(done_without_time.is_err());

        let unknown_project = conn.execute(
            "INSERT INTO tasks (id, short_id, title, project_id, created_at, updated_at)
             VALUES ('T2', 2, 'x', 'NOPE', 't', 't')",
            [],
        );
        assert!(unknown_project.is_err());
    }

    #[test]
    fn upgrade_writes_a_backup_first() {
        let (_dir, path) = temp_db();
        let mut conn = v1_with_a_project(&path);
        migrate(&mut conn, &path, FAKE).unwrap();
        assert_eq!(version(&conn), 2);
        assert!(has_table(&conn, "extra"));

        let backup = backup_of(&path, 1);
        let mode = fs::metadata(&backup).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let old = Connection::open(&backup).unwrap();
        assert_eq!(version(&old), 1);
        let projects: i64 = old
            .query_row("SELECT count(*) FROM projects", [], |row| row.get(0))
            .unwrap();
        assert_eq!(
            projects, 1,
            "the row still in the WAL must be in the backup"
        );
        assert!(!has_table(&old, "extra"));
    }

    #[test]
    fn existing_backup_is_replaced() {
        let (_dir, path) = temp_db();
        let mut conn = v1_with_a_project(&path);
        fs::write(backup_of(&path, 1), b"junk from an earlier attempt").unwrap();

        migrate(&mut conn, &path, FAKE).unwrap();
        let old = Connection::open(backup_of(&path, 1)).unwrap();
        assert_eq!(version(&old), 1);
    }

    #[test]
    fn failed_migration_changes_nothing() {
        let (_dir, path) = temp_db();
        let mut conn = v1_with_a_project(&path);
        let err = migrate(&mut conn, &path, FAILING).unwrap_err();
        assert!(matches!(err, Error::Database { .. }), "{err:?}");
        assert_eq!(version(&conn), 1);
        assert!(!has_table(&conn, "half"));
    }

    #[test]
    fn newer_than_the_list_is_refused() {
        let (_dir, path) = temp_db();
        let mut conn = open_wal(&path);
        migrate(&mut conn, &path, FAKE).unwrap();

        let err = migrate(&mut conn, &path, MIGRATIONS).unwrap_err();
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
        assert_eq!(version(&conn), 2);
    }

    #[test]
    fn odd_path_works() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("tâches").join("it's");
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("ferrodo.db");

        let mut conn = v1_with_a_project(&path);
        migrate(&mut conn, &path, FAKE).unwrap();
        assert_eq!(version(&conn), 2);
        let old = Connection::open(backup_of(&path, 1)).unwrap();
        assert_eq!(version(&old), 1);
    }

    #[test]
    fn non_utf8_path_gets_a_backup() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join(OsStr::from_bytes(b"caf\xe9")); // Latin-1 "café"
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("ferrodo.db");

        let mut conn = v1_with_a_project(&path);
        migrate(&mut conn, &path, FAKE).unwrap();
        let old = Connection::open(backup_of(&path, 1)).unwrap();
        assert_eq!(version(&old), 1);
    }
}
