//! The message lines the commands print on success.

use std::collections::HashSet;

use jiff::civil::Date;

use super::format;
use super::table::{Cell, Line, Paint, Table};
use crate::model::{ShortId, Task};
use crate::service::{CompleteReport, DeleteReport, ReopenReport, ViewRow};

use super::commands::Output;

/// `added 12: Fix login bug`
pub(crate) fn added(task: &Task) -> String {
    format!("added {}: {}", task.short_id.get(), task.title)
}

/// `undid: complete 12`, or `nothing to undo`.
pub(crate) fn undid(description: Option<&str>) -> String {
    match description {
        Some(description) => format!("undid: {description}"),
        None => "nothing to undo".to_string(),
    }
}

/// One line per requested task, in the order asked for, then one per parent
/// completed because its last subtask was:
///
/// - `completed 12`, `completed 4 (with subtasks 5 6)` (forced),
///   `completed 4 (its last subtask is done)`;
/// - a recurring task adds `; next: 31 due 2026-10-13`, or `; no later date
///   in its series`;
/// - `12 was already done`.
pub(crate) fn completed(report: &CompleteReport, ids: &[ShortId]) -> Vec<String> {
    let line = |id: ShortId, note: &str| {
        let series = if let Some(next) = report.next.iter().find(|n| n.completed == id) {
            format!("; next: {} due {}", next.next.get(), next.due)
        } else if report.series_ended.contains(&id) {
            "; no later date in its series".to_string()
        } else {
            String::new()
        };
        format!("completed {}{note}{series}", id.get())
    };
    let mut lines: Vec<String> = in_request_order(ids)
        .map(|id| {
            if report.already_done.contains(&id) {
                return format!("{} was already done", id.get());
            }
            let subtasks = subtasks_of(id, &report.subtasks_completed);
            line(id, &subtasks)
        })
        .collect();
    lines.extend(
        report
            .parents_completed
            .iter()
            .map(|&parent| line(parent, " (its last subtask is done)")),
    );
    lines
}

/// `reopened 12` or `12 was already open` per requested task, in the order
/// asked for, then `reopened 4 (parent of 7)` per parent reopened with it.
pub(crate) fn reopened(report: &ReopenReport, ids: &[ShortId]) -> Vec<String> {
    let mut lines: Vec<String> = in_request_order(ids)
        .map(|id| {
            if report.already_open.contains(&id) {
                format!("{} was already open", id.get())
            } else {
                format!("reopened {}", id.get())
            }
        })
        .collect();
    lines.extend(
        report.parents_reopened.iter().map(|(parent, child)| {
            format!("reopened {} (parent of {})", parent.get(), child.get())
        }),
    );
    lines
}

/// `deleted 12`, or `deleted 4 (with subtasks 5 6)` with `force`, per task.
pub(crate) fn deleted(report: &DeleteReport) -> Vec<String> {
    report
        .deleted
        .iter()
        .map(|&id| {
            format!(
                "deleted {}{}",
                id.get(),
                subtasks_of(id, &report.subtasks_deleted)
            )
        })
        .collect()
}

/// The requested IDs, each once, in the order given.
fn in_request_order(ids: &[ShortId]) -> impl Iterator<Item = ShortId> + '_ {
    let mut seen = HashSet::new();
    ids.iter().copied().filter(move |id| seen.insert(*id))
}

/// ` (with subtasks 5 6)` for the `(parent, subtask)` pairs of `parent`, or
/// nothing.
fn subtasks_of(parent: ShortId, pairs: &[(ShortId, ShortId)]) -> String {
    let subtasks: Vec<String> = pairs
        .iter()
        .filter(|(p, _)| *p == parent)
        .map(|(_, sub)| sub.get().to_string())
        .collect();
    if subtasks.is_empty() {
        String::new()
    } else {
        format!(" (with subtasks {})", subtasks.join(" "))
    }
}

/// Which columns and grouping a listing uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layout {
    /// The DUE column (Today, Inbox, All).
    Due,
    /// Grouped under date lines, no DUE column (Upcoming).
    Upcoming,
    /// A DONE column with the completion date (Done).
    Done,
}

/// The lines of a listing; empty when there are no rows.
///
/// Columns: ID, PRI, then DUE (or DONE, or nothing for Upcoming, which is
/// grouped under date lines), TITLE, and PROJECT and TAGS when any task in
/// the listing has one. Subtasks sit under their row with `├ [x]` / `└ [ ]`;
/// a context row's title is in parentheses (and dim); a parent shows
/// `(done/total)` over all its subtasks; a done task outside the Done view
/// is marked `[x]`.
pub(crate) fn listing(
    rows: &[ViewRow],
    layout: Layout,
    today: Date,
    output: &Output,
) -> Vec<String> {
    if rows.is_empty() {
        return Vec::new();
    }
    let tasks = || {
        rows.iter()
            .flat_map(|row| std::iter::once(&row.task).chain(&row.subtasks))
    };
    let has_project = tasks().any(|task| task.project.is_some());
    let has_tags = tasks().any(|task| !task.tags.is_empty());

    let mut headers = vec!["ID", "PRI"];
    match layout {
        Layout::Due => headers.push("DUE"),
        Layout::Done => headers.push("DONE"),
        Layout::Upcoming => {}
    }
    let flex = headers.len();
    headers.push("TITLE");
    if has_project {
        headers.push("PROJECT");
    }
    if has_tags {
        headers.push("TAGS");
    }
    let mut right = vec![false; headers.len()];
    right[0] = true;

    // A row's cells; subtasks leave PROJECT empty (it is always the parent's).
    let cells = |task: &Task, title: Cell, top: bool| {
        let mut cells = vec![
            Cell::plain(task.short_id.get().to_string()),
            Cell::plain(format::priority(task.priority)),
        ];
        match layout {
            Layout::Due => {
                let (text, paint) = task
                    .schedule
                    .due()
                    .map_or((String::new(), Paint::Plain), |due| format::due(due, today));
                cells.push(Cell::painted(text, paint));
            }
            Layout::Done => {
                let done = task.status.completed_at().map_or(String::new(), |at| {
                    format::done_on(at.to_zoned_datetime(output.tz.clone()).date(), today)
                });
                cells.push(Cell::plain(done));
            }
            Layout::Upcoming => {}
        }
        cells.push(title);
        if has_project {
            let project = task.project.as_ref().filter(|_| top);
            cells.push(Cell::plain(project.map_or("", |p| p.name.as_str())));
        }
        if has_tags {
            cells.push(Cell::plain(format::tags(&task.tags)));
        }
        cells
    };

    let mut lines = Vec::new();
    let mut heading = None;
    for row in rows {
        if layout == Layout::Upcoming {
            let date = upcoming_date(row);
            if date != heading {
                lines.extend(date.map(|date| Line::Heading(date_heading(date, today))));
                heading = date;
            }
        }
        lines.push(Line::Row(cells(&row.task, row_title(row, layout), true)));
        for (n, sub) in row.subtasks.iter().enumerate() {
            let branch = if n + 1 == row.subtasks.len() {
                '└'
            } else {
                '├'
            };
            let mark = if sub.status.is_done() { "[x]" } else { "[ ]" };
            let title = format!("{branch} {mark} {}", sub.title);
            lines.push(Line::Row(cells(sub, Cell::plain(title), false)));
        }
    }
    Table {
        headers,
        right,
        flex,
        lines,
    }
    .render(output.width, output.color)
}

/// A top-level row's title cell: `(title)` dim for a context row, `[x]`
/// before a done task outside the Done view, and ` (done/total)` progress.
fn row_title(row: &ViewRow, layout: Layout) -> Cell {
    let task = &row.task;
    let title = if row.context {
        format!("({})", task.title)
    } else if task.status.is_done() && layout != Layout::Done {
        format!("[x] {}", task.title)
    } else {
        task.title.to_string()
    };
    let title = match row.subtask_counts {
        (_, 0) => title,
        (done, total) => format!("{title} ({done}/{total})"),
    };
    let paint = if row.context {
        Paint::Dim
    } else {
        Paint::Plain
    };
    Cell::painted(title, paint)
}

/// The date an Upcoming row is listed under: its due date, or for a context
/// row the earliest due date of its subtasks.
fn upcoming_date(row: &ViewRow) -> Option<Date> {
    if row.context {
        row.subtasks
            .iter()
            .filter_map(|sub| sub.schedule.due())
            .min()
    } else {
        row.task.schedule.due()
    }
}

/// `Sat Oct 10 (tomorrow)`, `Mon Oct 12`, `Tue Jan 05 2027`.
fn date_heading(date: Date, today: Date) -> String {
    let mut text = format!("{} {}", date.strftime("%a"), format::date(date, today));
    if today.tomorrow().is_ok_and(|tomorrow| tomorrow == date) {
        text.push_str(" (tomorrow)");
    }
    text
}
