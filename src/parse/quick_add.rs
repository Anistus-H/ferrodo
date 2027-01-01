//! Quick-add: `Fix bug @work +backend p:h due:fri every:week` → a new-task
//! draft. The TUI edit box parses a whole line with the same grammar.

use std::collections::BTreeSet;

use jiff::ToSpan;
use jiff::civil::Date;

use super::token::{Mode, RULE_HINT, Token, classify};
use crate::error::{Error, Result};
use crate::model::{
    MAX_TITLE_CHARS, Priority, ProjectName, RecurRule, TagName, Title, is_forbidden_in_title,
};

/// The fields of a new task, as read from a quick-add line.
///
/// `every` is only ever `Some` together with `due`: when a rule is given
/// without a date, [`parse_quick_add`] fills in the first due date.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskDraft {
    /// The title words, joined with single spaces.
    pub title: Title,
    /// `@name`
    pub project: Option<ProjectName>,
    /// `+name`, any number; duplicates collapse.
    pub tags: BTreeSet<TagName>,
    /// `p:high`, `p:med` or `p:low`
    pub priority: Option<Priority>,
    /// `due:<date>`
    pub due: Option<Date>,
    /// `every:<rule>`; `Some` implies `due` is `Some`.
    pub every: Option<RecurRule>,
}

/// Parses a quick-add line. Words are separated by any whitespace; `today`
/// resolves relative dates.
///
/// # Errors
///
/// - [`Error::InvalidToken`](crate::Error::InvalidToken) for a bad name or
///   value, and for `none` values, which only `fdo edit` accepts;
/// - [`Error::MultipleTokens`](crate::Error::MultipleTokens) for a second
///   project, priority, due date or rule;
/// - [`Error::EmptyTitle`](crate::Error::EmptyTitle) when no title words
///   are left;
/// - [`Error::InvalidTitle`](crate::Error::InvalidTitle) for a title over
///   500 characters or with control or invisible formatting characters.
pub fn parse_quick_add(input: &str, today: Date) -> Result<TaskDraft> {
    parse_line(input, today).map(|(draft, _)| draft)
}

/// [`parse_quick_add`], and whether `due:` was written (rather than implied
/// by `every:`). The TUI edit box needs the difference: leaving out `due:`
/// there means removing the date.
pub(crate) fn parse_line(input: &str, today: Date) -> Result<(TaskDraft, bool)> {
    let mut words = Vec::new();
    let mut project = None;
    let mut tags = BTreeSet::new();
    let mut priority = None;
    let mut due = None;
    let mut every = None;

    for word in input.split_whitespace() {
        match classify(word, Mode::QuickAdd, today)? {
            Token::Word(text) => {
                if !text.is_empty() {
                    words.push(text);
                }
            }
            Token::Project(name) => set_once(&mut project, name, word, "projects")?,
            Token::Tag(name) => {
                tags.insert(name);
            }
            Token::Priority(p) => set_once(&mut priority, p, word, "priorities")?,
            Token::Due(date) => set_once(&mut due, date, word, "due dates")?,
            Token::Every(rule) => set_once(&mut every, rule, word, "recurrence rules")?,
            Token::NoProject => return Err(none_refused("project name", word)),
            Token::NoPriority => return Err(none_refused("priority", word)),
            Token::NoDue => return Err(none_refused("date", word)),
            Token::NoEvery => return Err(none_refused("recurrence", word)),
            Token::RemoveTag(_) => unreachable!("-name is a title word in quick-add"),
        }
    }

    let due_written = due.is_some();
    let due = match (due, every) {
        (Some((date, _)), _) => Some(date),
        (None, Some((rule, word))) => {
            Some(first_due(rule, today).ok_or_else(|| Error::InvalidToken {
                what: "recurrence",
                value: value_of(word).to_string(),
                token: word.to_string(),
                expected: RULE_HINT,
            })?)
        }
        (None, None) => None,
    };

    let draft = TaskDraft {
        title: title(&words.join(" "))?,
        project: project.map(|(name, _)| name),
        tags,
        priority: priority.map(|(p, _)| p),
        due,
        every: every.map(|(rule, _)| rule),
    };
    Ok((draft, due_written))
}

/// Stores the first value of a field (with the word it came from) and
/// refuses a second one.
fn set_once<'a, T>(
    slot: &mut Option<(T, &'a str)>,
    value: T,
    word: &'a str,
    what: &'static str,
) -> Result<()> {
    if let Some((_, first)) = slot {
        return Err(Error::MultipleTokens {
            what,
            first: (*first).to_string(),
            second: word.to_string(),
        });
    }
    *slot = Some((value, word));
    Ok(())
}

fn none_refused(what: &'static str, word: &str) -> Error {
    Error::InvalidToken {
        what,
        value: value_of(word).to_string(),
        token: word.to_string(),
        expected: "none only clears a field in fdo edit",
    }
}

/// The value part of a `key:value` or `@value` word.
fn value_of(word: &str) -> &str {
    word.split_once(':')
        .map_or_else(|| word.trim_start_matches('@'), |(_, value)| value)
}

/// The due date implied by `every:` alone: today for an interval rule, the
/// first day in the set on or after today for a weekday rule. `None` past
/// year 9999.
pub(crate) fn first_due(rule: RecurRule, today: Date) -> Option<Date> {
    match rule {
        RecurRule::Every(_) => Some(today),
        RecurRule::On(days) => (0..7_i64)
            .map_while(|n| today.checked_add(n.days()).ok())
            .find(|date| days.contains(date.weekday())),
    }
}

pub(crate) fn title(text: &str) -> Result<Title> {
    if text.chars().any(is_forbidden_in_title) {
        return Err(Error::InvalidTitle {
            reason: "contains control or invisible formatting characters",
        });
    }
    if text.chars().count() > MAX_TITLE_CHARS {
        return Err(Error::InvalidTitle {
            reason: "longer than 500 characters",
        });
    }
    // What is left to fail is a title with no visible character.
    Title::new(text).ok_or(Error::EmptyTitle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;
    use crate::parse::parse_rule;

    fn d(s: &str) -> Date {
        s.parse().unwrap()
    }

    /// A Friday.
    fn friday() -> Date {
        d("2026-10-09")
    }

    /// A Wednesday.
    fn wednesday() -> Date {
        d("2026-10-07")
    }

    fn parse(input: &str) -> TaskDraft {
        parse_quick_add(input, friday()).unwrap()
    }

    fn fail(input: &str) -> Error {
        parse_quick_add(input, friday()).unwrap_err()
    }

    fn tags(names: &[&str]) -> BTreeSet<TagName> {
        names.iter().map(|n| TagName::new(n).unwrap()).collect()
    }

    #[test]
    fn spec_example() {
        let draft = parse("Fix bug @work +backend p:h");
        assert_eq!(draft.title.as_str(), "Fix bug");
        assert_eq!(draft.project, ProjectName::new("work"));
        assert_eq!(draft.tags, tags(&["backend"]));
        assert_eq!(draft.priority, Some(Priority::High));
        assert_eq!(draft.due, None);
        assert_eq!(draft.every, None);
    }

    #[test]
    fn tokens_can_be_anywhere() {
        let draft = parse("@work Fix +b bug p:l due:tom");
        assert_eq!(draft.title.as_str(), "Fix bug");
        assert_eq!(draft.priority, Some(Priority::Low));
        assert_eq!(draft.due, Some(d("2026-10-10")));
    }

    #[test]
    fn duplicate_tags_collapse() {
        assert_eq!(parse("x +a +A +b +a").tags, tags(&["a", "b"]));
    }

    #[test]
    fn escapes_and_plain_words_go_into_the_title() {
        assert_eq!(
            parse(r"Call \@home \+1 \p:x").title.as_str(),
            "Call @home +1 p:x"
        );
        assert_eq!(
            parse("Read -v https://a.b/c by:fri").title.as_str(),
            "Read -v https://a.b/c by:fri"
        );
        assert_eq!(parse("  Fix\tbug\n @work ").title.as_str(), "Fix bug");
    }

    #[test]
    fn second_field_is_an_error() {
        let cases = [
            ("x @a @b", "multiple projects: @a, @b"),
            ("x p:h p:l", "multiple priorities: p:h, p:l"),
            ("x due:mon due:tue", "multiple due dates: due:mon, due:tue"),
            (
                "x every:day every:week",
                "multiple recurrence rules: every:day, every:week",
            ),
        ];
        for (input, message) in cases {
            let err = fail(input);
            assert_eq!(err.to_string(), message);
            assert_eq!(err.hint(), Some("keep only one"));
        }
    }

    #[test]
    fn none_values_are_for_edit_only() {
        for input in ["x @none", "x p:none", "x due:none", "x every:none"] {
            match fail(input) {
                Error::InvalidToken {
                    value, expected, ..
                } => {
                    assert_eq!(value, "none", "{input}");
                    assert_eq!(expected, "none only clears a field in fdo edit");
                }
                other => panic!("{input}: {other:?}"),
            }
        }
    }

    #[test]
    fn interval_rule_without_a_date_is_due_today() {
        let draft = parse("x every:week");
        assert_eq!(draft.due, Some(friday()));
        assert_eq!(draft.every, parse_rule("1w"));
        assert_eq!(parse("x every:week due:fri").due, Some(d("2026-10-16")));
    }

    #[test]
    fn weekday_rule_without_a_date_is_due_on_the_first_matching_day() {
        let cases = [
            ("x every:mon", "2026-10-12"),
            ("x every:wed", "2026-10-07"),
            ("x every:weekday", "2026-10-07"),
            ("x every:sat,sun", "2026-10-10"),
            ("x every:mon due:wed", "2026-10-14"),
        ];
        for (input, due) in cases {
            let draft = parse_quick_add(input, wednesday()).unwrap();
            assert_eq!(draft.due, Some(d(due)), "{input}");
        }
    }

    #[test]
    fn implied_due_past_year_9999_is_an_error() {
        // 9999-12-31 is a Friday; the next Monday does not exist.
        let err = parse_quick_add("x every:mon", d("9999-12-31")).unwrap_err();
        assert!(
            matches!(
                err,
                Error::InvalidToken {
                    what: "recurrence",
                    ..
                }
            ),
            "{err:?}"
        );
    }

    #[test]
    fn empty_title() {
        for input in ["", "   ", "@work +a p:h", r"\", "\u{200D}"] {
            assert!(matches!(fail(input), Error::EmptyTitle), "{input:?}");
        }
    }

    #[test]
    fn title_length_limit() {
        assert_eq!(parse(&"a".repeat(500)).title.as_str().len(), 500);
        let too_long = ["a".repeat(501), format!("{}ab", "ab ".repeat(167))];
        for input in too_long {
            match fail(&input) {
                Error::InvalidTitle { reason } => {
                    assert_eq!(reason, "longer than 500 characters");
                }
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn control_characters_in_the_title() {
        for input in ["Fix\u{7}bug", "a \u{202E}b"] {
            match fail(input) {
                Error::InvalidTitle { reason } => assert_eq!(
                    reason,
                    "contains control or invisible formatting characters"
                ),
                other => panic!("{input:?}: {other:?}"),
            }
        }
    }

    #[test]
    fn many_tags() {
        let tags: Vec<String> = (0..1000).map(|i| format!("+t{i}")).collect();
        let input = format!("x {}", tags.join(" "));
        assert_eq!(parse(&input).tags.len(), 1000);
    }

    #[test]
    fn bad_token_message_from_the_spec() {
        assert_eq!(
            fail("x due:frday").to_string(),
            r#"invalid date "frday" in "due:frday""#
        );
    }
}
