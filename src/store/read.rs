//! Queries: loading tasks (with their project and tags), projects and tags.
//!
//! Columns are read as raw SQLite values and checked here, so a value of the
//! wrong type (say a hand-edited `priority = 2.5`) becomes [`Error::BadRow`]
//! naming the row and column, like any other value this code cannot read.

use std::collections::{BTreeSet, HashMap};

use rusqlite::types::{Value, ValueRef};
use rusqlite::{Connection, OptionalExtension, Row, ToSql, params};

use super::rows::Field;
use crate::error::{Error, Result};
use crate::model::{Project, ProjectName, ProjectRef, ShortId, Tag, TagName, Task, TaskId};

/// Read access inside a transaction. Every query sees the same snapshot.
pub(crate) struct Reader<'a> {
    pub(super) conn: &'a Connection,
}

/// The task columns, in the order [`RawTask::from_row`] reads them, joined
/// with the task's project. Callers append a `WHERE` clause on `t`.
const TASK_SELECT: &str = "
SELECT t.id, t.short_id, t.title, t.notes, t.status, t.priority,
       t.due_date, t.recur_rule, t.recur_anchor, t.completed_at,
       t.created_at, t.updated_at, t.deleted_at, t.parent_id,
       t.project_id, p.name
FROM tasks t LEFT JOIN projects p ON p.id = t.project_id";

const PROJECT_SELECT: &str = "SELECT id, name, created_at, updated_at, deleted_at FROM projects";
const TAG_SELECT: &str = "SELECT id, name, created_at, updated_at, deleted_at FROM tags";

impl Reader<'_> {
    /// A task by ID, live or deleted.
    pub(crate) fn task(&self, id: TaskId) -> Result<Option<Task>> {
        let id = id.to_string();
        Ok(self.tasks("WHERE t.id = ?1", &[&id])?.pop())
    }

    /// A live task by its short ID.
    pub(crate) fn task_by_short_id(&self, id: ShortId) -> Result<Option<Task>> {
        let short_id = i64::try_from(id.get()).unwrap_or(i64::MAX);
        Ok(self
            .tasks(
                "WHERE t.short_id = ?1 AND t.deleted_at IS NULL",
                &[&short_id],
            )?
            .pop())
    }

    /// The live subtasks of `parent`, oldest first.
    pub(crate) fn subtasks(&self, parent: TaskId) -> Result<Vec<Task>> {
        let parent = parent.to_string();
        self.tasks(
            "WHERE t.parent_id = ?1 AND t.deleted_at IS NULL",
            &[&parent],
        )
    }

    /// Every live task, in no particular order (the views sort in memory,
    /// and sorting here costs time).
    pub(crate) fn live_tasks(&self) -> Result<Vec<Task>> {
        self.load("WHERE t.deleted_at IS NULL", "", &[], Links::All)
    }

    /// The live project with this name, compared without regard to case.
    pub(crate) fn project_by_name(&self, name: &ProjectName) -> Result<Option<Project>> {
        let sql = format!("{PROJECT_SELECT} WHERE name = ?1 COLLATE NOCASE AND deleted_at IS NULL");
        let row = self
            .conn
            .query_row(&sql, params![name.as_str()], RawNamed::from_row)
            .optional()
            .map_err(read_error)?;
        row.map(RawNamed::project).transpose()
    }

    /// The live tag with this (lowercase) name.
    pub(crate) fn tag_by_name(&self, name: &TagName) -> Result<Option<Tag>> {
        let sql = format!("{TAG_SELECT} WHERE name = ?1 AND deleted_at IS NULL");
        let row = self
            .conn
            .query_row(&sql, params![name.as_str()], RawNamed::from_row)
            .optional()
            .map_err(read_error)?;
        row.map(RawNamed::tag).transpose()
    }

    /// The (tag ID, name) of every tag linked to the task, including tags
    /// whose row is soft-deleted. Used by the writer to sync links.
    pub(super) fn linked_tags(&self, task: &str) -> Result<Vec<(String, String)>> {
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT g.id, g.name FROM task_tags tt JOIN tags g ON g.id = tt.tag_id
                 WHERE tt.task_id = ?1",
            )
            .map_err(read_error)?;
        stmt.query_map(params![task], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(read_error)?
            .collect::<rusqlite::Result<_>>()
            .map_err(read_error)
    }

    /// The tasks matching `filter` (a `WHERE` clause on `t`), oldest first
    /// (ties, such as tasks added in the same millisecond, by short ID),
    /// with their tags.
    fn tasks(&self, filter: &str, params: &[&dyn ToSql]) -> Result<Vec<Task>> {
        self.load(
            filter,
            "ORDER BY t.created_at, t.short_id",
            params,
            Links::Matching,
        )
    }

    /// Loads tasks and their tags: one query for the tasks, one for the tag
    /// links, and one per distinct tag for its name.
    fn load(
        &self,
        filter: &str,
        order: &str,
        params: &[&dyn ToSql],
        links: Links,
    ) -> Result<Vec<Task>> {
        let sql = format!("{TASK_SELECT} {filter} {order}");
        let mut stmt = self.conn.prepare(&sql).map_err(read_error)?;
        let raws = stmt
            .query_map(params, RawTask::from_row)
            .map_err(read_error)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(read_error)?;
        if raws.is_empty() {
            return Ok(Vec::new());
        }
        let mut links = self.links(filter, params, links)?;
        let mut names = HashMap::new();
        raws.into_iter()
            .map(|raw| {
                let mut tags = BTreeSet::new();
                for tag in links.remove(&raw.id).unwrap_or_default() {
                    if let Some(name) = self.tag_name(&mut names, &tag)? {
                        tags.insert(name);
                    }
                }
                raw.into_task(tags)
            })
            .collect()
    }

    /// The tag IDs linked to each task, by task ID: for the tasks matching
    /// `filter`, or for every task (cheaper than matching when most tasks
    /// are loaded; the extra links are never used).
    fn links(
        &self,
        filter: &str,
        params: &[&dyn ToSql],
        which: Links,
    ) -> Result<HashMap<String, Vec<String>>> {
        let (sql, params) = match which {
            Links::All => ("SELECT task_id, tag_id FROM task_tags".to_string(), &[][..]),
            Links::Matching => (
                format!(
                    "SELECT task_id, tag_id FROM task_tags
                     WHERE task_id IN (SELECT t.id FROM tasks t {filter})"
                ),
                params,
            ),
        };
        let mut stmt = self.conn.prepare(&sql).map_err(read_error)?;
        let mut rows = stmt.query(params).map_err(read_error)?;
        let mut links: HashMap<String, Vec<String>> = HashMap::new();
        while let Some(row) = rows.next().map_err(read_error)? {
            let tag = text_ref(row, 1)?.to_string();
            let task = text_ref(row, 0)?;
            match links.get_mut(task) {
                Some(list) => list.push(tag),
                None => {
                    links.insert(task.to_string(), vec![tag]);
                }
            }
        }
        Ok(links)
    }

    /// The name of the tag with this ID, checked once and then kept in
    /// `names`. `None` if no such tag row exists (only possible with
    /// foreign keys turned off), matching the old join, which skipped it.
    fn tag_name(&self, names: &mut HashMap<String, TagName>, id: &str) -> Result<Option<TagName>> {
        if let Some(name) = names.get(id) {
            return Ok(Some(name.clone()));
        }
        let mut stmt = self
            .conn
            .prepare_cached("SELECT name FROM tags WHERE id = ?1")
            .map_err(read_error)?;
        let Some(raw) = stmt
            .query_row(params![id], |row| row.get::<_, Value>(0))
            .optional()
            .map_err(read_error)?
        else {
            return Ok(None);
        };
        // A bad name is reported against the tag row that holds it.
        let field = Field {
            table: "tags",
            key: id,
        };
        let name = field.tag_name("name", text(field, &raw, "name")?)?;
        names.insert(id.to_string(), name.clone());
        Ok(Some(name))
    }
}

/// Which tag links [`Reader::load`] reads.
#[derive(Debug, Clone, Copy)]
enum Links {
    /// Only those of the tasks being loaded.
    Matching,
    /// All of them.
    All,
}

/// A key column (task or tag ID) as text, read in place. Keys are declared
/// `TEXT PRIMARY KEY`/`REFERENCES`, so another type is a broken row.
fn text_ref<'r>(row: &'r Row<'_>, column: usize) -> Result<&'r str> {
    match row.get_ref(column).map_err(read_error)? {
        ValueRef::Text(bytes) => std::str::from_utf8(bytes).map_err(|_| bad_key(row, column)),
        _ => Err(bad_key(row, column)),
    }
}

fn bad_key(row: &Row<'_>, column: usize) -> Error {
    let value = row
        .get::<_, Value>(column)
        .map_or_else(|_| "?".to_string(), key_text);
    Error::BadRow {
        table: "task_tags",
        key: value,
        column: if column == 0 { "task_id" } else { "tag_id" },
    }
}

/// Whether SQLite gave up waiting for another connection's lock.
pub(super) fn is_busy(err: &rusqlite::Error) -> bool {
    matches!(
        err.sqlite_error_code(),
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
    )
}

pub(super) fn read_error(source: rusqlite::Error) -> Error {
    if is_busy(&source) {
        return Error::DatabaseBusy;
    }
    Error::Database {
        context: "cannot read the database".to_string(),
        source,
    }
}

fn bad(field: Field<'_>, column: &'static str) -> Error {
    Error::BadRow {
        table: field.table,
        key: field.key.to_string(),
        column,
    }
}

/// A TEXT value.
fn text<'v>(field: Field<'_>, value: &'v Value, column: &'static str) -> Result<&'v str> {
    match value {
        Value::Text(text) => Ok(text),
        _ => Err(bad(field, column)),
    }
}

/// A TEXT value or NULL.
fn opt_text<'v>(
    field: Field<'_>,
    value: &'v Value,
    column: &'static str,
) -> Result<Option<&'v str>> {
    match value {
        Value::Null => Ok(None),
        Value::Text(text) => Ok(Some(text)),
        _ => Err(bad(field, column)),
    }
}

/// An INTEGER value.
fn integer(field: Field<'_>, value: &Value, column: &'static str) -> Result<i64> {
    match value {
        Value::Integer(n) => Ok(*n),
        _ => Err(bad(field, column)),
    }
}

/// The row's primary key as text, for error messages. TEXT keys are used
/// as they are; anything else is shown as SQLite would print it.
fn key_text(value: Value) -> String {
    match value {
        Value::Text(text) => text,
        Value::Integer(n) => n.to_string(),
        Value::Real(x) => x.to_string(),
        Value::Null => "NULL".to_string(),
        Value::Blob(_) => "<blob>".to_string(),
    }
}

/// A task row as SQLite returns it, before validation.
struct RawTask {
    id: String,
    short_id: Value,
    title: Value,
    notes: Value,
    status: Value,
    priority: Value,
    due_date: Value,
    recur_rule: Value,
    recur_anchor: Value,
    completed_at: Value,
    created_at: Value,
    updated_at: Value,
    deleted_at: Value,
    parent_id: Value,
    project_id: Value,
    project_name: Value,
}

impl RawTask {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: key_text(row.get(0)?),
            short_id: row.get(1)?,
            title: row.get(2)?,
            notes: row.get(3)?,
            status: row.get(4)?,
            priority: row.get(5)?,
            due_date: row.get(6)?,
            recur_rule: row.get(7)?,
            recur_anchor: row.get(8)?,
            completed_at: row.get(9)?,
            created_at: row.get(10)?,
            updated_at: row.get(11)?,
            deleted_at: row.get(12)?,
            parent_id: row.get(13)?,
            project_id: row.get(14)?,
            project_name: row.get(15)?,
        })
    }

    /// Checks every value and builds the task.
    fn into_task(self, tags: BTreeSet<TagName>) -> Result<Task> {
        let f = Field {
            table: "tasks",
            key: &self.id,
        };
        let project = match opt_text(f, &self.project_id, "project_id")? {
            None => None,
            Some(id) => {
                // A project ID that points at no project (possible only with
                // foreign keys turned off) is reported, not silently dropped.
                let name = opt_text(f, &self.project_name, "project_id")?
                    .ok_or_else(|| bad(f, "project_id"))?;
                Some(ProjectRef {
                    id: f.project_id("project_id", id)?,
                    name: f.project_name("project_id", name)?,
                })
            }
        };
        let short_id = u64::try_from(integer(f, &self.short_id, "short_id")?)
            .ok()
            .and_then(ShortId::new)
            .ok_or_else(|| bad(f, "short_id"))?;
        Ok(Task {
            id: f.task_id("id", &self.id)?,
            short_id,
            title: f.title("title", text(f, &self.title, "title")?)?,
            notes: opt_text(f, &self.notes, "notes")?.map(str::to_string),
            status: f.status(
                text(f, &self.status, "status")?,
                opt_text(f, &self.completed_at, "completed_at")?,
            )?,
            priority: f.priority("priority", integer(f, &self.priority, "priority")?)?,
            schedule: f.schedule(
                opt_text(f, &self.due_date, "due_date")?,
                opt_text(f, &self.recur_rule, "recur_rule")?,
                opt_text(f, &self.recur_anchor, "recur_anchor")?,
            )?,
            project,
            tags,
            parent: opt_text(f, &self.parent_id, "parent_id")?
                .map(|id| f.task_id("parent_id", id))
                .transpose()?,
            created_at: f.timestamp("created_at", text(f, &self.created_at, "created_at")?)?,
            updated_at: f.timestamp("updated_at", text(f, &self.updated_at, "updated_at")?)?,
            deleted_at: opt_text(f, &self.deleted_at, "deleted_at")?
                .map(|t| f.timestamp("deleted_at", t))
                .transpose()?,
        })
    }
}

/// A project or tag row (same columns) before validation.
struct RawNamed {
    id: String,
    name: Value,
    created_at: Value,
    updated_at: Value,
    deleted_at: Value,
}

/// The checked columns shared by projects and tags.
struct Named<'a> {
    name: &'a str,
    created_at: jiff::Timestamp,
    updated_at: jiff::Timestamp,
    deleted_at: Option<jiff::Timestamp>,
}

impl RawNamed {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: key_text(row.get(0)?),
            name: row.get(1)?,
            created_at: row.get(2)?,
            updated_at: row.get(3)?,
            deleted_at: row.get(4)?,
        })
    }

    fn check(&self, table: &'static str) -> Result<Named<'_>> {
        let f = Field {
            table,
            key: &self.id,
        };
        Ok(Named {
            name: text(f, &self.name, "name")?,
            created_at: f.timestamp("created_at", text(f, &self.created_at, "created_at")?)?,
            updated_at: f.timestamp("updated_at", text(f, &self.updated_at, "updated_at")?)?,
            deleted_at: opt_text(f, &self.deleted_at, "deleted_at")?
                .map(|t| f.timestamp("deleted_at", t))
                .transpose()?,
        })
    }

    fn project(self) -> Result<Project> {
        let named = self.check("projects")?;
        let f = Field {
            table: "projects",
            key: &self.id,
        };
        Ok(Project {
            id: f.project_id("id", &self.id)?,
            name: f.project_name("name", named.name)?,
            created_at: named.created_at,
            updated_at: named.updated_at,
            deleted_at: named.deleted_at,
        })
    }

    fn tag(self) -> Result<Tag> {
        let named = self.check("tags")?;
        let f = Field {
            table: "tags",
            key: &self.id,
        };
        Ok(Tag {
            id: f.tag_id("id", &self.id)?,
            name: f.tag_name("name", named.name)?,
            created_at: named.created_at,
            updated_at: named.updated_at,
            deleted_at: named.deleted_at,
        })
    }
}
