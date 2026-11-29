//! Undoing the newest group, and trimming old groups.
//!
//! A group's log rows are applied newest first. A row logged with NULL
//! (it did not exist before) is deleted; any other row is written back from
//! its JSON with an upsert, never `REPLACE`, which would delete the row first
//! and break the foreign keys pointing at it. Restored tasks, projects and
//! tags get `updated_at = now`, so a future sync sees them as changed.

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::{Error, Result};

use super::write::write_error;

/// Undoes the newest group and deletes its log rows. Returns the group's
/// description, or `None` if the log is empty.
pub(super) fn undo_newest(conn: &Connection, now: &str) -> Result<Option<String>> {
    let newest: Option<(String, String)> = conn
        .query_row(
            "SELECT group_id, description FROM undo_log ORDER BY seq DESC LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(write_error)?;
    let Some((group, description)) = newest else {
        return Ok(None);
    };

    let mut stmt = conn
        .prepare(
            "SELECT seq, table_name, row_key, before_json FROM undo_log
             WHERE group_id = ?1 ORDER BY seq DESC",
        )
        .map_err(write_error)?;
    let rows = stmt
        .query_map(params![group], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })
        .map_err(write_error)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(write_error)?;

    for (seq, table, key, before) in rows {
        let bad = |column| Error::BadRow {
            table: "undo_log",
            key: seq.to_string(),
            column,
        };
        let sql = match (table.as_str(), &before) {
            ("tasks" | "projects" | "tags", None) => {
                conn.execute(&format!("DELETE FROM {table} WHERE id = ?1"), params![key])
                    .map_err(write_error)?;
                continue;
            }
            ("task_tags", None) => {
                let (task, tag) = key.split_once('|').ok_or_else(|| bad("row_key"))?;
                conn.execute(
                    "DELETE FROM task_tags WHERE task_id = ?1 AND tag_id = ?2",
                    params![task, tag],
                )
                .map_err(write_error)?;
                continue;
            }
            ("tasks", Some(_)) => RESTORE_TASK,
            ("projects", Some(_)) => RESTORE_PROJECT,
            ("tags", Some(_)) => RESTORE_TAG,
            ("task_tags", Some(_)) => RESTORE_TASK_TAG,
            _ => return Err(bad("table_name")),
        };
        conn.execute(sql, params![before, now])
            .map_err(write_error)?;
    }

    conn.execute("DELETE FROM undo_log WHERE group_id = ?1", params![group])
        .map_err(write_error)?;
    Ok(Some(description))
}

/// Deletes the log rows of every group except the newest `depth` ones.
pub(super) fn trim(conn: &Connection, depth: usize) -> Result<()> {
    let depth = i64::try_from(depth).unwrap_or(i64::MAX);
    conn.execute(
        "DELETE FROM undo_log WHERE group_id NOT IN (
             SELECT group_id FROM undo_log GROUP BY group_id
             ORDER BY max(seq) DESC LIMIT ?1)",
        params![depth],
    )
    .map_err(write_error)?;
    Ok(())
}

// `?1` is the row's JSON, `?2` the undo's "now".

const RESTORE_TASK: &str = "
INSERT INTO tasks (id, short_id, title, notes, status, priority, due_date, project_id,
                   parent_id, recur_rule, recur_anchor, completed_at, created_at,
                   updated_at, deleted_at)
VALUES (json_extract(?1, '$.id'), json_extract(?1, '$.short_id'),
        json_extract(?1, '$.title'), json_extract(?1, '$.notes'),
        json_extract(?1, '$.status'), json_extract(?1, '$.priority'),
        json_extract(?1, '$.due_date'), json_extract(?1, '$.project_id'),
        json_extract(?1, '$.parent_id'), json_extract(?1, '$.recur_rule'),
        json_extract(?1, '$.recur_anchor'), json_extract(?1, '$.completed_at'),
        json_extract(?1, '$.created_at'), ?2, json_extract(?1, '$.deleted_at'))
ON CONFLICT(id) DO UPDATE SET
    short_id = excluded.short_id, title = excluded.title, notes = excluded.notes,
    status = excluded.status, priority = excluded.priority, due_date = excluded.due_date,
    project_id = excluded.project_id, parent_id = excluded.parent_id,
    recur_rule = excluded.recur_rule, recur_anchor = excluded.recur_anchor,
    completed_at = excluded.completed_at, created_at = excluded.created_at,
    updated_at = excluded.updated_at, deleted_at = excluded.deleted_at";

const RESTORE_PROJECT: &str = "
INSERT INTO projects (id, name, created_at, updated_at, deleted_at)
VALUES (json_extract(?1, '$.id'), json_extract(?1, '$.name'),
        json_extract(?1, '$.created_at'), ?2, json_extract(?1, '$.deleted_at'))
ON CONFLICT(id) DO UPDATE SET
    name = excluded.name, created_at = excluded.created_at,
    updated_at = excluded.updated_at, deleted_at = excluded.deleted_at";

const RESTORE_TAG: &str = "
INSERT INTO tags (id, name, created_at, updated_at, deleted_at)
VALUES (json_extract(?1, '$.id'), json_extract(?1, '$.name'),
        json_extract(?1, '$.created_at'), ?2, json_extract(?1, '$.deleted_at'))
ON CONFLICT(id) DO UPDATE SET
    name = excluded.name, created_at = excluded.created_at,
    updated_at = excluded.updated_at, deleted_at = excluded.deleted_at";

// SQLite's parser needs a WHERE clause between `INSERT … SELECT` and
// `ON CONFLICT`; using `?2` there also gives every restore statement the
// same two parameters. `?2` (the undo's time) is never NULL.
const RESTORE_TASK_TAG: &str = "
INSERT INTO task_tags (task_id, tag_id)
SELECT json_extract(?1, '$.task_id'), json_extract(?1, '$.tag_id')
WHERE ?2 IS NOT NULL
ON CONFLICT DO NOTHING";
