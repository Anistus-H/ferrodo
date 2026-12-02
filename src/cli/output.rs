//! The message lines the commands print on success.

use crate::model::Task;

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
