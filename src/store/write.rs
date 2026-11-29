//! Writes, each preceded by an undo-log snapshot of the row it changes.
//!
//! [`Writer`] is the only way to change tasks, projects and tags, so every
//! change lands in `undo_log`: before a row is inserted, updated or deleted,
//! its current state is copied there as JSON (built by SQLite's
//! `json_object`), or as NULL if the row does not exist yet.

use std::collections::BTreeSet;

use jiff::Timestamp;
use rusqlite::{Connection, ToSql, params};

use super::read::{Reader, is_busy};
use super::rows::{date_text, timestamp_text};
use crate::error::{Error, Result};
use crate::model::{Priority, Project, ShortId, Tag, Task};

/// Write access inside one `BEGIN IMMEDIATE` transaction, which is one undo
/// group.
pub(crate) struct Writer<'a> {
    pub(super) conn: &'a Connection,
    /// The undo group's ID (ULID text).
    pub(super) group: String,
    /// What the group did, e.g. `"add 12"`; shown by undo.
    pub(super) description: String,
    /// The operation's time, as stored.
    pub(super) now: String,
}

/// The undo snapshot of one row of each table: its key expression, the JSON
/// of every column, and how the row is found.
struct Snapshot {
    table: &'static str,
    key: &'static str,
    json: &'static str,
    find: &'static str,
}

const TASKS: Snapshot = Snapshot {
    table: "tasks",
    key: "id",
    json: "json_object('id', id, 'short_id', short_id, 'title', title, 'notes', notes,
        'status', status, 'priority', priority, 'due_date', due_date,
        'project_id', project_id, 'parent_id', parent_id, 'recur_rule', recur_rule,
        'recur_anchor', recur_anchor, 'completed_at', completed_at,
        'created_at', created_at, 'updated_at', updated_at, 'deleted_at', deleted_at)",
    find: "id = ?4",
};

const PROJECTS: Snapshot = Snapshot {
    table: "projects",
    key: "id",
    json: "json_object('id', id, 'name', name, 'created_at', created_at,
        'updated_at', updated_at, 'deleted_at', deleted_at)",
    find: "id = ?4",
};

const TAGS: Snapshot = Snapshot {
    table: "tags",
    ..PROJECTS
};

const TASK_TAGS: Snapshot = Snapshot {
    table: "task_tags",
    key: "task_id || '|' || tag_id",
    json: "json_object('task_id', task_id, 'tag_id', tag_id)",
    find: "task_id = ?4 AND tag_id = ?5",
};

impl Writer<'_> {
    /// Read access to the same transaction.
    pub(crate) fn reader(&self) -> Reader<'_> {
        Reader { conn: self.conn }
    }

    /// Replaces the undo description, for when it depends on what happened
    /// inside the transaction (`"add 12"` once 12 is known).
    pub(crate) fn set_description(&mut self, description: String) {
        self.description = description;
    }

    /// Takes the next short ID. The counter is not in the undo log, so an
    /// undone task's short ID is never handed out again.
    pub(crate) fn next_short_id(&mut self) -> Result<ShortId> {
        let text: String = self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'next_short_id'",
                [],
                |row| row.get(0),
            )
            .map_err(write_error)?;
        let bad = || Error::BadRow {
            table: "meta",
            key: "next_short_id".to_string(),
            column: "value",
        };
        let id = text.parse().ok().and_then(ShortId::new).ok_or_else(bad)?;
        let next = id.get().checked_add(1).ok_or_else(bad)?;
        self.conn
            .execute(
                "UPDATE meta SET value = ?1 WHERE key = 'next_short_id'",
                params![next.to_string()],
            )
            .map_err(write_error)?;
        Ok(id)
    }

    /// Adds a project.
    pub(crate) fn insert_project(&mut self, p: &Project) -> Result<()> {
        let row = NamedRow {
            id: p.id.to_string(),
            name: p.name.as_str(),
            created_at: p.created_at,
            updated_at: p.updated_at,
            deleted_at: p.deleted_at,
        };
        self.named(&PROJECTS, &row, true)
    }

    /// Saves a changed project (including soft delete).
    #[allow(dead_code)] // first used by complete/edit/delete (PRs 3.3-3.4)
    pub(crate) fn update_project(&mut self, p: &Project) -> Result<()> {
        let row = NamedRow {
            id: p.id.to_string(),
            name: p.name.as_str(),
            created_at: p.created_at,
            updated_at: p.updated_at,
            deleted_at: p.deleted_at,
        };
        self.named(&PROJECTS, &row, false)
    }

    /// Adds a tag.
    pub(crate) fn insert_tag(&mut self, t: &Tag) -> Result<()> {
        let row = NamedRow {
            id: t.id.to_string(),
            name: t.name.as_str(),
            created_at: t.created_at,
            updated_at: t.updated_at,
            deleted_at: t.deleted_at,
        };
        self.named(&TAGS, &row, true)
    }

    /// Saves a changed tag (including soft delete).
    #[allow(dead_code)] // first used by complete/edit/delete (PRs 3.3-3.4)
    pub(crate) fn update_tag(&mut self, t: &Tag) -> Result<()> {
        let row = NamedRow {
            id: t.id.to_string(),
            name: t.name.as_str(),
            created_at: t.created_at,
            updated_at: t.updated_at,
            deleted_at: t.deleted_at,
        };
        self.named(&TAGS, &row, false)
    }

    /// Adds a task and links its tags, which must exist as live tags.
    pub(crate) fn insert_task(&mut self, t: &Task) -> Result<()> {
        let id = t.id.to_string();
        self.log(&TASKS, &id, None)?;
        let values = TaskValues::of(t);
        self.conn
            .execute(
                "INSERT INTO tasks (id, short_id, title, notes, status, priority, due_date,
                     project_id, parent_id, recur_rule, recur_anchor, completed_at,
                     created_at, updated_at, deleted_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                values.params(),
            )
            .map_err(write_error)?;
        self.sync_tags(t)
    }

    /// Saves a changed task (including soft delete) and makes its links
    /// match `t.tags`: tags already linked keep their link, new names are
    /// linked to the live tag of that name, removed names are unlinked.
    #[allow(dead_code)] // first used by complete/edit/delete (PRs 3.3-3.4)
    pub(crate) fn update_task(&mut self, t: &Task) -> Result<()> {
        let id = t.id.to_string();
        self.log(&TASKS, &id, None)?;
        let values = TaskValues::of(t);
        self.conn
            .execute(
                "UPDATE tasks SET short_id = ?2, title = ?3, notes = ?4, status = ?5,
                     priority = ?6, due_date = ?7, project_id = ?8, parent_id = ?9,
                     recur_rule = ?10, recur_anchor = ?11, completed_at = ?12,
                     created_at = ?13, updated_at = ?14, deleted_at = ?15
                 WHERE id = ?1",
                values.params(),
            )
            .map_err(write_error)?;
        self.sync_tags(t)
    }

    fn sync_tags(&mut self, t: &Task) -> Result<()> {
        let task_id = t.id.to_string();
        let linked = self.reader().linked_tags(&task_id)?;
        let linked_names: BTreeSet<&str> = linked.iter().map(|(_, name)| name.as_str()).collect();
        for (tag_id, name) in &linked {
            if !t.tags.iter().any(|wanted| wanted.as_str() == name) {
                self.log(&TASK_TAGS, &task_id, Some(tag_id))?;
                self.conn
                    .execute(
                        "DELETE FROM task_tags WHERE task_id = ?1 AND tag_id = ?2",
                        params![task_id, tag_id],
                    )
                    .map_err(write_error)?;
            }
        }
        for name in &t.tags {
            if linked_names.contains(name.as_str()) {
                continue;
            }
            let tag = self
                .reader()
                .tag_by_name(name)?
                .ok_or_else(|| Error::BadRow {
                    table: "task_tags",
                    key: task_id.clone(),
                    column: "tag_id",
                })?;
            let tag_id = tag.id.to_string();
            self.log(&TASK_TAGS, &task_id, Some(&tag_id))?;
            self.conn
                .execute(
                    "INSERT INTO task_tags (task_id, tag_id) VALUES (?1, ?2)",
                    params![task_id, tag_id],
                )
                .map_err(write_error)?;
        }
        Ok(())
    }

    /// Inserts or updates a project or tag row (both have the same columns).
    fn named(&mut self, snapshot: &Snapshot, row: &NamedRow<'_>, insert: bool) -> Result<()> {
        let table = snapshot.table;
        self.log(snapshot, &row.id, None)?;
        let sql = if insert {
            format!(
                "INSERT INTO {table} (id, name, created_at, updated_at, deleted_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)"
            )
        } else {
            format!(
                "UPDATE {table} SET name = ?2, created_at = ?3, updated_at = ?4,
                 deleted_at = ?5 WHERE id = ?1"
            )
        };
        self.conn
            .execute(
                &sql,
                params![
                    row.id,
                    row.name,
                    timestamp_text(row.created_at),
                    timestamp_text(row.updated_at),
                    row.deleted_at.map(timestamp_text),
                ],
            )
            .map_err(write_error)?;
        Ok(())
    }

    /// Copies a row's current state into the undo log, or NULL if the row
    /// does not exist yet. `second` is the tag ID for `task_tags`.
    fn log(&mut self, s: &Snapshot, key: &str, second: Option<&str>) -> Result<()> {
        let copied = self
            .conn
            .execute(
                &format!(
                    "INSERT INTO undo_log
                         (group_id, description, table_name, row_key, before_json, created_at)
                     SELECT ?1, ?2, '{}', {}, {}, ?3 FROM {} WHERE {}",
                    s.table, s.key, s.json, s.table, s.find
                ),
                rusqlite::params_from_iter(
                    [&self.group, &self.description, &self.now, key]
                        .into_iter()
                        .chain(second),
                ),
            )
            .map_err(write_error)?;
        if copied == 0 {
            let row_key = match second {
                Some(tag) => format!("{key}|{tag}"),
                None => key.to_string(),
            };
            self.conn
                .execute(
                    "INSERT INTO undo_log
                         (group_id, description, table_name, row_key, before_json, created_at)
                     VALUES (?1, ?2, ?3, ?4, NULL, ?5)",
                    params![self.group, self.description, s.table, row_key, self.now],
                )
                .map_err(write_error)?;
        }
        Ok(())
    }

    /// Ends the group: gives all its log rows the final description.
    pub(super) fn finish(&self) -> Result<()> {
        self.conn
            .execute(
                "UPDATE undo_log SET description = ?1 WHERE group_id = ?2",
                params![self.description, self.group],
            )
            .map_err(write_error)?;
        Ok(())
    }
}

/// A project or tag row (they have the same columns).
struct NamedRow<'a> {
    id: String,
    name: &'a str,
    created_at: Timestamp,
    updated_at: Timestamp,
    deleted_at: Option<Timestamp>,
}

/// A task's column values as stored.
struct TaskValues {
    id: String,
    short_id: i64,
    title: String,
    notes: Option<String>,
    status: &'static str,
    priority: u8,
    due_date: Option<String>,
    project_id: Option<String>,
    parent_id: Option<String>,
    recur_rule: Option<String>,
    recur_anchor: Option<String>,
    completed_at: Option<String>,
    created_at: String,
    updated_at: String,
    deleted_at: Option<String>,
}

impl TaskValues {
    fn of(t: &Task) -> Self {
        let recurrence = t.schedule.recurrence();
        Self {
            id: t.id.to_string(),
            short_id: i64::try_from(t.short_id.get()).unwrap_or(i64::MAX),
            title: t.title.as_str().to_string(),
            notes: t.notes.clone(),
            status: if t.status.is_done() { "done" } else { "open" },
            priority: t.priority.map_or(0, Priority::level),
            due_date: t.schedule.due().map(date_text),
            project_id: t.project.as_ref().map(|p| p.id.to_string()),
            parent_id: t.parent.map(|p| p.to_string()),
            recur_rule: recurrence.map(|r| r.rule.to_string()),
            recur_anchor: recurrence.map(|r| date_text(r.anchor)),
            completed_at: t.status.completed_at().map(timestamp_text),
            created_at: timestamp_text(t.created_at),
            updated_at: timestamp_text(t.updated_at),
            deleted_at: t.deleted_at.map(timestamp_text),
        }
    }

    /// Parameters `?1`–`?15` in the column order of the task SQL above.
    fn params(&self) -> [&dyn ToSql; 15] {
        [
            &self.id,
            &self.short_id,
            &self.title,
            &self.notes,
            &self.status,
            &self.priority,
            &self.due_date,
            &self.project_id,
            &self.parent_id,
            &self.recur_rule,
            &self.recur_anchor,
            &self.completed_at,
            &self.created_at,
            &self.updated_at,
            &self.deleted_at,
        ]
    }
}

pub(super) fn write_error(source: rusqlite::Error) -> Error {
    if is_busy(&source) {
        return Error::DatabaseBusy;
    }
    Error::Database {
        context: "cannot write to the database".to_string(),
        source,
    }
}
