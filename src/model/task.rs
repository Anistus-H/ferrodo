//! Tasks.

use std::collections::BTreeSet;
use std::fmt;

use jiff::Timestamp;
use jiff::civil::Date;

use crate::model::{Priority, ProjectRef, Recurrence, ShortId, Status, TagName, TaskId};

/// The longest allowed title, in characters.
const MAX_TITLE_CHARS: usize = 500;

/// A task title: one line of 1 to 500 characters, with no surrounding
/// whitespace.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Title(String);

impl Title {
    /// A title from `text` with surrounding whitespace removed; `None` if
    /// the result is empty, longer than 500 characters, or contains a control
    /// character such as a newline or tab.
    #[must_use]
    pub fn new(text: &str) -> Option<Self> {
        let text = text.trim();
        let valid = !text.is_empty()
            && text.chars().count() <= MAX_TITLE_CHARS
            && !text.chars().any(char::is_control);
        valid.then(|| Self(text.to_owned()))
    }

    /// The title as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Title {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// When a task is due, and whether it repeats.
///
/// A recurring task always has a due date: there is no way to write one
/// without it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Schedule {
    /// No due date.
    Unscheduled,
    /// Due on a date, once.
    Due(Date),
    /// Due on a date, and repeats after it is completed.
    Recurring {
        /// The current occurrence's due date.
        due: Date,
        /// How the task repeats.
        recurrence: Recurrence,
    },
}

impl Schedule {
    /// The due date, if there is one.
    #[must_use]
    pub fn due(&self) -> Option<Date> {
        match self {
            Self::Unscheduled => None,
            Self::Due(due) | Self::Recurring { due, .. } => Some(*due),
        }
    }

    /// The recurrence, if the task repeats.
    #[must_use]
    pub fn recurrence(&self) -> Option<&Recurrence> {
        match self {
            Self::Recurring { recurrence, .. } => Some(recurrence),
            Self::Unscheduled | Self::Due(_) => None,
        }
    }
}

/// A task as loaded from the store.
///
/// Every field's type enforces its own rules. Rules that involve other tasks
/// (one level of subtasks, a subtask shares its parent's project, subtasks
/// don't repeat, a done parent has no open subtasks) are enforced by the
/// service, which sees all tasks.
///
/// This is a read model: `project` carries the project's name for display,
/// but the store writes only its ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    /// The row's ID.
    pub id: TaskId,
    /// The number people type to refer to the task.
    pub short_id: ShortId,
    /// What the task is.
    pub title: Title,
    /// Free-form notes, edited in the user's editor.
    pub notes: Option<String>,
    /// Open, or done with a completion time.
    pub status: Status,
    /// The priority, if one is set.
    pub priority: Option<Priority>,
    /// Due date and recurrence.
    pub schedule: Schedule,
    /// The project the task belongs to, if any.
    pub project: Option<ProjectRef>,
    /// The task's tags; a set, so there are no duplicates and they are
    /// always in sorted order.
    pub tags: BTreeSet<TagName>,
    /// The parent task, if this is a subtask.
    pub parent: Option<TaskId>,
    /// When the task was created.
    pub created_at: Timestamp,
    /// When the task last changed.
    pub updated_at: Timestamp,
    /// When the task was deleted, if it was.
    pub deleted_at: Option<Timestamp>,
}

impl Task {
    /// Whether the task has been deleted.
    #[must_use]
    pub fn is_deleted(&self) -> bool {
        self.deleted_at.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Interval, RecurRule, Unit};
    use jiff::civil::date;

    fn ts(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    fn sample_task() -> Task {
        let now = ts("2026-10-09T10:00:00Z");
        Task {
            id: TaskId::from_parts(now, 1),
            short_id: ShortId::new(12).unwrap(),
            title: Title::new("Buy milk").unwrap(),
            notes: None,
            status: Status::Open,
            priority: None,
            schedule: Schedule::Unscheduled,
            project: None,
            tags: BTreeSet::new(),
            parent: None,
            created_at: now,
            updated_at: now,
            deleted_at: None,
        }
    }

    #[test]
    fn title_is_trimmed() {
        assert_eq!(Title::new("  Buy milk  ").unwrap().as_str(), "Buy milk");
        assert_eq!(
            Title::new("\u{a0}Buy milk\u{a0}").unwrap().as_str(),
            "Buy milk"
        );
    }

    #[test]
    fn title_rejects_empty() {
        for text in ["", "   "] {
            assert_eq!(Title::new(text), None, "{text:?}");
        }
    }

    #[test]
    fn title_length_counts_characters() {
        // "é" is 2 bytes but 1 character; the limit is 500 characters.
        assert!(Title::new(&"é".repeat(500)).is_some());
        assert_eq!(Title::new(&"é".repeat(501)), None);
        assert_eq!(Title::new(&"a".repeat(501)), None);
    }

    #[test]
    fn title_rejects_control_characters() {
        for text in ["a\nb", "a\tb", "a\rb", "a\u{7f}b"] {
            assert_eq!(Title::new(text), None, "{text:?}");
        }
    }

    #[test]
    fn title_displays_its_text() {
        assert_eq!(Title::new("Buy milk").unwrap().to_string(), "Buy milk");
    }

    #[test]
    fn schedule_accessors() {
        let due = date(2026, 10, 9);
        let recurrence = Recurrence {
            rule: RecurRule::Every(Interval::new(1, Unit::Week).unwrap()),
            anchor: due,
        };

        assert_eq!(Schedule::Unscheduled.due(), None);
        assert_eq!(Schedule::Unscheduled.recurrence(), None);

        assert_eq!(Schedule::Due(due).due(), Some(due));
        assert_eq!(Schedule::Due(due).recurrence(), None);

        let recurring = Schedule::Recurring { due, recurrence };
        assert_eq!(recurring.due(), Some(due));
        assert_eq!(recurring.recurrence(), Some(&recurrence));
    }

    #[test]
    fn task_is_deleted_follows_deleted_at() {
        let mut task = sample_task();
        assert!(!task.is_deleted());
        task.deleted_at = Some(ts("2026-10-10T10:00:00Z"));
        assert!(task.is_deleted());
    }
}
