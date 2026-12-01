//! Tasks.

use std::collections::BTreeSet;
use std::fmt;

use jiff::Timestamp;
use jiff::civil::Date;

use crate::model::{Priority, ProjectRef, Recurrence, ShortId, Status, TagName, TaskId};

/// The longest allowed title, in characters.
pub(crate) const MAX_TITLE_CHARS: usize = 500;

/// A task title: one line of 1 to 500 characters, words separated by single
/// spaces, with no surrounding whitespace.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Title(String);

impl Title {
    /// A title from `text`, normalized so that it shows the same everywhere
    /// and survives editing unchanged.
    ///
    /// Surrounding whitespace is removed and every run of whitespace inside
    /// (spaces, no-break spaces and other Unicode spaces) becomes one space.
    ///
    /// Returns `None` if `text` contains a character that would break the
    /// one-line display (control characters such as newline or tab, line and
    /// paragraph separators, bidirectional controls, zero-width spaces), if
    /// it has no visible character, or if the result is longer than 500
    /// characters. Joining characters that real text needs, such as the
    /// zero-width joiner in emoji, are kept.
    #[must_use]
    pub fn new(text: &str) -> Option<Self> {
        // Fast path for text already in normal form (every stored title):
        // check it in one pass and keep it as it is.
        let mut normal = true;
        let mut after_space = true; // a leading space is not normal
        let mut visible = false;
        let mut chars = 0;
        for c in text.chars() {
            if is_forbidden_in_title(c) {
                return None;
            }
            chars += 1;
            if c.is_whitespace() {
                normal &= c == ' ' && !after_space;
                after_space = true;
            } else {
                after_space = false;
                visible |= is_visible(c);
            }
        }
        if normal && !(after_space && chars > 0) {
            return (visible && chars <= MAX_TITLE_CHARS).then(|| Self(text.to_string()));
        }
        let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let valid =
            collapsed.chars().any(is_visible) && collapsed.chars().count() <= MAX_TITLE_CHARS;
        valid.then_some(Self(collapsed))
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

/// Characters a title may not contain: they break a title onto several
/// lines, reorder the text around them, or are invisible.
pub(crate) fn is_forbidden_in_title(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{2028}' | '\u{2029}'                    // line, paragraph separator
                | '\u{202A}'..='\u{202E}'              // bidi embeddings, overrides
                | '\u{2066}'..='\u{2069}'              // bidi isolates
                | '\u{200E}' | '\u{200F}' | '\u{061C}' // bidi marks
                | '\u{200B}' | '\u{2060}' | '\u{FEFF}' // zero-width spaces
        )
}

/// Whether `c` is something a reader can see. Whitespace, the zero-width
/// joiners and emoji variation selectors are allowed in titles but don't
/// count as visible on their own.
fn is_visible(c: char) -> bool {
    !c.is_whitespace() && !matches!(c, '\u{200C}' | '\u{200D}' | '\u{FE00}'..='\u{FE0F}')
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
    fn title_collapses_inner_whitespace() {
        for (text, expected) in [
            ("Buy   milk", "Buy milk"),
            ("Buy\u{a0}milk", "Buy milk"), // no-break space
            ("a \u{3000} b", "a b"),       // ideographic space
            ("  a  b  c  ", "a b c"),
        ] {
            assert_eq!(Title::new(text).unwrap().as_str(), expected, "{text:?}");
        }
    }

    #[test]
    fn title_length_is_checked_after_collapsing() {
        // 250 words of one letter, separated by 3 spaces: 998 characters
        // as typed, 499 after collapsing.
        let text = vec!["a"; 250].join("   ");
        assert_eq!(Title::new(&text).unwrap().as_str().chars().count(), 499);
    }

    #[test]
    fn title_rejects_line_and_paragraph_separators() {
        for text in ["a\u{2028}b", "a\u{2029}b"] {
            assert_eq!(Title::new(text), None, "{text:?}");
        }
    }

    #[test]
    fn title_rejects_bidi_controls() {
        for text in [
            "a\u{202E}b", // right-to-left override
            "a\u{202A}b", // left-to-right embedding
            "a\u{2066}b", // left-to-right isolate
            "a\u{2069}b", // pop directional isolate
            "a\u{200E}b", // left-to-right mark
            "a\u{200F}b", // right-to-left mark
            "a\u{061C}b", // Arabic letter mark
        ] {
            assert_eq!(Title::new(text), None, "{text:?}");
        }
    }

    #[test]
    fn title_rejects_invisible_spaces() {
        for text in [
            "a\u{200B}b", // zero-width space
            "\u{FEFF}a",  // zero-width no-break space (byte order mark)
            "a\u{2060}b", // word joiner
        ] {
            assert_eq!(Title::new(text), None, "{text:?}");
        }
    }

    #[test]
    fn title_needs_a_visible_character() {
        for text in ["\u{200D}", "\u{200C}", "\u{FE0F}", " \u{200D} "] {
            assert_eq!(Title::new(text), None, "{text:?}");
        }
    }

    #[test]
    fn title_keeps_emoji_and_joining_characters() {
        for text in [
            "Call family 👨\u{200D}👩\u{200D}👧", // emoji joined with ZWJ
            "Love ❤\u{FE0F}",                     // emoji variation selector
            "می\u{200C}خواهم",                    // Persian, needs ZWNJ
            "Café au lait",
        ] {
            assert_eq!(Title::new(text).unwrap().as_str(), text, "{text:?}");
        }
    }

    /// The general rule, without the fast path for normal text.
    fn collapsed(text: &str) -> Option<String> {
        if text.chars().any(is_forbidden_in_title) {
            return None;
        }
        let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let valid =
            collapsed.chars().any(is_visible) && collapsed.chars().count() <= MAX_TITLE_CHARS;
        valid.then_some(collapsed)
    }

    #[test]
    fn title_fast_path_agrees_with_the_general_rule() {
        let long = "x".repeat(MAX_TITLE_CHARS);
        let too_long = "x".repeat(MAX_TITLE_CHARS + 1);
        let long_spaced = format!("{long} ");
        for text in [
            "",
            " ",
            "a",
            " a",
            "a ",
            "a b",
            "a  b",
            "a\u{a0}b",
            "a \u{a0}b",
            "\u{200D}",
            "a\u{200D}b",
            "\u{FE0F} ",
            "x \u{200D}",
            "a\tb",
            "a\u{2028}",
            &long,
            &too_long,
            &long_spaced,
            "Fix login bug",
            "ÄÖ ü",
        ] {
            assert_eq!(
                Title::new(text).map(|t| t.as_str().to_string()),
                collapsed(text),
                "{text:?}"
            );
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
