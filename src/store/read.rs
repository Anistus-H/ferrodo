//! Queries: loading tasks (with their project and tags), projects and tags.

use std::collections::BTreeSet;

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::rows::Field;
use crate::error::{Error, Result};
use crate::model::{Project, ProjectName, ProjectRef, ShortId, Tag, TagName, Task, TaskId};

/// Read access inside a transaction. Every query sees the same snapshot.
pub(crate) struct Reader<'a> {
    pub(super) conn: &'a Connection,
}

/// The task columns, in the order [`task_from_row`] reads them, joined with
/// the task's project.
const TASK_SELECT: &str = "
SELECT t.id, t.short_id, t.title, t.notes, t.status, t.priority,
       t.due_date, t.recur_rule, t.recur_anchor, t.completed_at,
       t.created_at, t.updated_at, t.deleted_at, t.parent_id,
       p.id, p.name
FROM tasks t LEFT JOIN projects p ON p.id = t.project_id";

const PROJECT_SELECT: &str = "SELECT id, name, created_at, updated_at, deleted_at FROM projects";
const TAG_SELECT: &str = "SELECT id, name, created_at, updated_at, deleted_at FROM tags";

impl Reader<'_> {
    /// A task by ID, live or deleted.
    pub(crate) fn task(&self, id: TaskId) -> Result<Option<Task>> {
        self.one_task(&format!("{TASK_SELECT} WHERE t.id = ?1"), &id.to_string())
    }

    /// A live task by its short ID.
    pub(crate) fn task_by_short_id(&self, id: ShortId) -> Result<Option<Task>> {
        let short_id = i64::try_from(id.get()).unwrap_or(i64::MAX);
        let sql = format!("{TASK_SELECT} WHERE t.short_id = ?1 AND t.deleted_at IS NULL");
        let row = self
            .conn
            .query_row(&sql, params![short_id], RawTask::from_row)
            .optional()
            .map_err(read_error)?;
        row.map(|raw| self.finish_task(raw)).transpose()
    }

    /// The live subtasks of `parent`, oldest first.
    pub(crate) fn subtasks(&self, parent: TaskId) -> Result<Vec<Task>> {
        self.tasks(
            &format!(
                "{TASK_SELECT} WHERE t.parent_id = ?1 AND t.deleted_at IS NULL
                 ORDER BY t.created_at, t.id"
            ),
            params![parent.to_string()],
        )
    }

    /// Every live task, oldest first.
    pub(crate) fn live_tasks(&self) -> Result<Vec<Task>> {
        self.tasks(
            &format!("{TASK_SELECT} WHERE t.deleted_at IS NULL ORDER BY t.created_at, t.id"),
            params![],
        )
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

    /// The names of every tag linked to the task, including tags whose row
    /// is soft-deleted.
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

    fn one_task(&self, sql: &str, key: &str) -> Result<Option<Task>> {
        let row = self
            .conn
            .query_row(sql, params![key], RawTask::from_row)
            .optional()
            .map_err(read_error)?;
        row.map(|raw| self.finish_task(raw)).transpose()
    }

    fn tasks(&self, sql: &str, params: impl rusqlite::Params) -> Result<Vec<Task>> {
        let mut stmt = self.conn.prepare(sql).map_err(read_error)?;
        let raws = stmt
            .query_map(params, RawTask::from_row)
            .map_err(read_error)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(read_error)?;
        raws.into_iter().map(|raw| self.finish_task(raw)).collect()
    }

    /// Converts a raw row and loads the task's tags.
    fn finish_task(&self, raw: RawTask) -> Result<Task> {
        let field = Field {
            table: "tasks",
            key: &raw.id,
        };
        let tags = self
            .linked_tags(&raw.id)?
            .iter()
            .map(|(_, name)| field.tag_name("tags", name))
            .collect::<Result<BTreeSet<_>>>()?;
        let project = match (&raw.project_id, &raw.project_name) {
            (Some(id), Some(name)) => Some(ProjectRef {
                id: field.project_id("project_id", id)?,
                name: field.project_name("project_id", name)?,
            }),
            _ => None,
        };
        let short_id = u64::try_from(raw.short_id)
            .ok()
            .and_then(ShortId::new)
            .ok_or_else(|| bad(field, "short_id"))?;
        Ok(Task {
            id: field.task_id("id", &raw.id)?,
            short_id,
            title: field.title("title", &raw.title)?,
            notes: raw.notes,
            status: field.status(&raw.status, raw.completed_at.as_deref())?,
            priority: field.priority("priority", raw.priority)?,
            schedule: field.schedule(
                raw.due_date.as_deref(),
                raw.recur_rule.as_deref(),
                raw.recur_anchor.as_deref(),
            )?,
            project,
            tags,
            parent: raw
                .parent_id
                .as_deref()
                .map(|id| field.task_id("parent_id", id))
                .transpose()?,
            created_at: field.timestamp("created_at", &raw.created_at)?,
            updated_at: field.timestamp("updated_at", &raw.updated_at)?,
            deleted_at: raw
                .deleted_at
                .as_deref()
                .map(|t| field.timestamp("deleted_at", t))
                .transpose()?,
        })
    }
}

fn bad(field: Field<'_>, column: &'static str) -> Error {
    Error::BadRow {
        table: field.table,
        key: field.key.to_string(),
        column,
    }
}

pub(super) fn read_error(source: rusqlite::Error) -> Error {
    Error::Database {
        context: "cannot read the database".to_string(),
        source,
    }
}

/// A task row as SQLite returns it, before validation.
struct RawTask {
    id: String,
    short_id: i64,
    title: String,
    notes: Option<String>,
    status: String,
    priority: i64,
    due_date: Option<String>,
    recur_rule: Option<String>,
    recur_anchor: Option<String>,
    completed_at: Option<String>,
    created_at: String,
    updated_at: String,
    deleted_at: Option<String>,
    parent_id: Option<String>,
    project_id: Option<String>,
    project_name: Option<String>,
}

impl RawTask {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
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
}

/// A project or tag row (same columns) before validation.
struct RawNamed {
    id: String,
    name: String,
    created_at: String,
    updated_at: String,
    deleted_at: Option<String>,
}

impl RawNamed {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            name: row.get(1)?,
            created_at: row.get(2)?,
            updated_at: row.get(3)?,
            deleted_at: row.get(4)?,
        })
    }

    fn project(self) -> Result<Project> {
        let field = Field {
            table: "projects",
            key: &self.id,
        };
        Ok(Project {
            id: field.project_id("id", &self.id)?,
            name: field.project_name("name", &self.name)?,
            created_at: field.timestamp("created_at", &self.created_at)?,
            updated_at: field.timestamp("updated_at", &self.updated_at)?,
            deleted_at: self
                .deleted_at
                .as_deref()
                .map(|t| field.timestamp("deleted_at", t))
                .transpose()?,
        })
    }

    fn tag(self) -> Result<Tag> {
        let field = Field {
            table: "tags",
            key: &self.id,
        };
        Ok(Tag {
            id: field.tag_id("id", &self.id)?,
            name: field.tag_name("name", &self.name)?,
            created_at: field.timestamp("created_at", &self.created_at)?,
            updated_at: field.timestamp("updated_at", &self.updated_at)?,
            deleted_at: self
                .deleted_at
                .as_deref()
                .map(|t| field.timestamp("deleted_at", t))
                .transpose()?,
        })
    }
}
