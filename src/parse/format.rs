//! The canonical one-line form of a task:
//! `title [@project] [+tag…] [p:prio] [due:YYYY-MM-DD] [every:rule]`.
//!
//! It is what the TUI edit box is pre-filled with, and parsing it with
//! [`parse_quick_add`](super::parse_quick_add) gives back the same fields.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use jiff::civil::Date;

use crate::model::{Priority, ProjectName, RecurRule, TagName, Task, Title};

use super::TaskDraft;

/// Writes a draft in canonical form.
#[must_use]
pub fn format_draft(draft: &TaskDraft) -> String {
    format_fields(&Fields {
        title: &draft.title,
        project: draft.project.as_ref(),
        tags: &draft.tags,
        priority: draft.priority,
        due: draft.due,
        every: draft.every,
    })
}

/// Writes a task in canonical form. Notes, status, subtasks and IDs are not
/// part of it.
#[must_use]
pub fn format_task(task: &Task) -> String {
    format_fields(&Fields {
        title: &task.title,
        project: task.project.as_ref().map(|project| &project.name),
        tags: &task.tags,
        priority: task.priority,
        due: task.schedule.due(),
        every: task.schedule.recurrence().map(|recurrence| recurrence.rule),
    })
}

/// The line the TUI edit box starts with: [`format_task`] without the
/// project for a subtask, whose project follows its parent.
#[must_use]
pub fn edit_line(task: &Task) -> String {
    format_fields(&Fields {
        title: &task.title,
        project: task
            .project
            .as_ref()
            .filter(|_| task.parent.is_none())
            .map(|project| &project.name),
        tags: &task.tags,
        priority: task.priority,
        due: task.schedule.due(),
        every: task.schedule.recurrence().map(|recurrence| recurrence.rule),
    })
}

/// The fields the canonical form covers, borrowed from a draft or a task.
struct Fields<'a> {
    title: &'a Title,
    project: Option<&'a ProjectName>,
    tags: &'a BTreeSet<TagName>,
    priority: Option<Priority>,
    due: Option<Date>,
    every: Option<RecurRule>,
}

fn format_fields(fields: &Fields<'_>) -> String {
    let mut line = fields
        .title
        .as_str()
        .split(' ')
        .map(escape)
        .collect::<Vec<_>>()
        .join(" ");
    // Writing to a String cannot fail.
    if let Some(project) = fields.project {
        let _ = write!(line, " @{project}");
    }
    for tag in fields.tags {
        let _ = write!(line, " +{tag}");
    }
    if let Some(priority) = fields.priority {
        let _ = write!(line, " p:{}", priority.name());
    }
    if let Some(due) = fields.due {
        let _ = write!(line, " due:{due}");
    }
    if let Some(rule) = fields.every {
        let _ = write!(line, " every:{rule}");
    }
    line
}

/// Adds a leading `\` to a title word that quick-add would otherwise read as
/// a token (or as an escape).
fn escape(word: &str) -> String {
    let has_key = ["p:", "due:", "every:"].iter().any(|key| {
        word.get(..key.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(key))
    });
    if has_key || word.starts_with(['@', '+', '\\']) {
        format!("\\{word}")
    } else {
        word.to_string()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use jiff::Timestamp;
    use jiff::civil::{Date, Weekday};
    use proptest::prelude::*;

    use super::*;
    use crate::model::{
        Interval, Priority, ProjectId, ProjectName, ProjectRef, RecurRule, Recurrence, Schedule,
        ShortId, Status, TagName, TaskId, Title, Unit, WeekdaySet,
    };
    use crate::parse::{parse_quick_add, parse_rule};

    fn d(s: &str) -> Date {
        s.parse().unwrap()
    }

    fn draft(title: &str) -> TaskDraft {
        TaskDraft {
            title: Title::new(title).unwrap(),
            project: None,
            tags: BTreeSet::new(),
            priority: None,
            due: None,
            every: None,
        }
    }

    #[test]
    fn abbreviations_round_trip() {
        let today = d("2026-10-09");
        let parsed = parse_quick_add("x due:thurs every:tues,thu", today).unwrap();
        assert_eq!(format_draft(&parsed), "x due:2026-10-15 every:tue,thu");
        assert_eq!(
            parse_quick_add(&format_draft(&parsed), today).unwrap(),
            parsed
        );
    }

    fn full_draft() -> TaskDraft {
        TaskDraft {
            project: ProjectName::new("work"),
            tags: ["be", "api"]
                .iter()
                .map(|t| TagName::new(t).unwrap())
                .collect(),
            priority: Some(Priority::High),
            due: Some(d("2026-10-16")),
            every: parse_rule("2w"),
            ..draft("Fix bug")
        }
    }

    #[test]
    fn full_draft_in_canonical_order() {
        assert_eq!(
            format_draft(&full_draft()),
            "Fix bug @work +api +be p:high due:2026-10-16 every:2w"
        );
    }

    #[test]
    fn title_only() {
        assert_eq!(format_draft(&draft("Buy milk")), "Buy milk");
    }

    #[test]
    fn words_that_look_like_tokens_are_escaped() {
        assert_eq!(
            format_draft(&draft(r"Call @home +1 \x p:x Due:y every:z -v @ by:fri")),
            r"Call \@home \+1 \\x \p:x \Due:y \every:z -v \@ by:fri"
        );
    }

    #[test]
    fn early_years_have_four_digits() {
        let early = TaskDraft {
            due: Some(d("0005-03-01")),
            ..draft("x")
        };
        assert_eq!(format_draft(&early), "x due:0005-03-01");
    }

    #[test]
    fn format_task_matches_format_draft() {
        let now: Timestamp = "2026-10-09T10:00:00Z".parse().unwrap();
        let expected = full_draft();
        let task = Task {
            id: TaskId::from_parts(now, 1),
            short_id: ShortId::new(12).unwrap(),
            title: expected.title.clone(),
            notes: Some("not in the canonical form".to_string()),
            status: Status::Open,
            priority: expected.priority,
            schedule: Schedule::Recurring {
                due: d("2026-10-16"),
                recurrence: Recurrence {
                    rule: expected.every.unwrap(),
                    anchor: d("2026-10-02"),
                },
            },
            project: Some(ProjectRef {
                id: ProjectId::from_parts(now, 2),
                name: ProjectName::new("work").unwrap(),
            }),
            tags: expected.tags.clone(),
            parent: None,
            created_at: now,
            updated_at: now,
            deleted_at: None,
        };
        assert_eq!(format_task(&task), format_draft(&expected));
        assert_eq!(edit_line(&task), format_task(&task));
    }

    #[test]
    fn edit_line_leaves_out_a_subtasks_project() {
        let now: Timestamp = "2026-10-09T10:00:00Z".parse().unwrap();
        let task = Task {
            id: TaskId::from_parts(now, 3),
            short_id: ShortId::new(4).unwrap(),
            title: Title::new("Book flights").unwrap(),
            notes: None,
            status: Status::Open,
            priority: Some(Priority::Low),
            schedule: Schedule::Unscheduled,
            project: Some(ProjectRef {
                id: ProjectId::from_parts(now, 2),
                name: ProjectName::new("trip").unwrap(),
            }),
            tags: BTreeSet::new(),
            parent: Some(TaskId::from_parts(now, 1)),
            created_at: now,
            updated_at: now,
            deleted_at: None,
        };
        assert_eq!(edit_line(&task), "Book flights p:low");
    }

    // ---- round trip ------------------------------------------------------

    fn title_word() -> impl Strategy<Value = String> {
        prop_oneof![
            3 => "[a-zA-Z0-9]{1,8}",
            1 => prop::sample::select(vec![
                "café", "@x", "+x", r"\x", r"\", r"\\", "p:x", "P:h", "p:high", "due:fri",
                "Due:x", "every:week", "EVERY:", "-x", "@", "+", "by:fri", "foo:bar", "none",
            ])
            .prop_map(str::to_string),
        ]
    }

    fn name() -> impl Strategy<Value = String> {
        "[A-Za-z0-9][A-Za-z0-9_-]{0,9}"
            .prop_filter("none is reserved", |n| !n.eq_ignore_ascii_case("none"))
    }

    fn date(years: std::ops::RangeInclusive<i16>) -> impl Strategy<Value = Date> {
        (years, 1_i8..=12, 1_i8..=28).prop_map(|(y, m, day)| Date::new(y, m, day).unwrap())
    }

    fn rule() -> impl Strategy<Value = RecurRule> {
        let unit = prop::sample::select(vec![Unit::Day, Unit::Week, Unit::Month, Unit::Year]);
        prop_oneof![
            (1_u16..=999, unit).prop_map(|(n, u)| RecurRule::Every(Interval::new(n, u).unwrap())),
            (1_u8..=127).prop_map(|bits| {
                let days = (0..7)
                    .filter(|i| bits & (1 << i) != 0)
                    .map(|i| Weekday::from_monday_zero_offset(i).unwrap());
                RecurRule::On(WeekdaySet::from_days(days).unwrap())
            }),
        ]
    }

    fn any_draft() -> impl Strategy<Value = TaskDraft> {
        (
            prop::collection::vec(title_word(), 1..=6),
            prop::option::of(name()),
            prop::collection::vec(name(), 0..=4),
            prop::sample::select(vec![
                None,
                Some(Priority::Low),
                Some(Priority::Med),
                Some(Priority::High),
            ]),
            prop::option::of(date(1..=9999)),
            prop::option::of(rule()),
        )
            .prop_filter_map(
                "title needs a visible word",
                |(words, project, tags, priority, due, every)| {
                    Some(TaskDraft {
                        title: Title::new(&words.join(" "))?,
                        project: project.map(|p| ProjectName::new(&p).unwrap()),
                        tags: tags.iter().map(|t| TagName::new(t).unwrap()).collect(),
                        priority,
                        due,
                        every: every.filter(|_| due.is_some()),
                    })
                },
            )
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn parse_of_format_is_the_same_draft(draft in any_draft(), today in date(2000..=2099)) {
            let line = format_draft(&draft);
            prop_assert_eq!(parse_quick_add(&line, today).ok(), Some(draft), "{}", line);
        }
    }
}
