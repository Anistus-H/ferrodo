//! The message lines the commands print on success.

use std::collections::HashSet;

use crate::model::{ShortId, Task};
use crate::service::{CompleteReport, DeleteReport, ReopenReport};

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
