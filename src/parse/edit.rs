//! Edit modifiers for `fdo edit`: `@work +urgent -old p:h due:fri every:none`.
//!
//! Each modifier changes one field; fields not mentioned stay as they are.
//! Plain words are refused: the title is changed with `--title`.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;

use super::token::{Mode, Token, classify};
use crate::error::{Error, Result};
use crate::model::{Priority, ProjectName, RecurRule, TagName};

/// What an edit does to one field.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Change<T> {
    /// Leave the field as it is.
    #[default]
    Keep,
    /// Set the field to this value.
    Set(T),
    /// Clear the field (`@none`, `p:none`, `due:none`, `every:none`).
    Clear,
}

/// The changes requested by a list of edit modifiers.
///
/// Whether a change is allowed for a particular task (for example
/// `due:none` on a recurring task) is decided by the service, which knows
/// the task.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EditChanges {
    /// `@name` / `@none`
    pub project: Change<ProjectName>,
    /// `+name`
    pub add_tags: BTreeSet<TagName>,
    /// `-name`
    pub remove_tags: BTreeSet<TagName>,
    /// `p:high` … / `p:none`
    pub priority: Change<Priority>,
    /// `due:<date>` / `due:none`
    pub due: Change<Date>,
    /// `every:<rule>` / `every:none`. Unlike quick-add, a rule without
    /// `due:` implies no date here: the task may already have one.
    pub every: Change<RecurRule>,
}

/// Parses edit modifiers separated by whitespace; `today` resolves relative
/// dates. Empty input gives no changes.
///
/// # Errors
///
/// - [`Error::InvalidToken`](crate::Error::InvalidToken) for a bad name or
///   value;
/// - [`Error::MultipleTokens`](crate::Error::MultipleTokens) for a field
///   given twice, or a tag both added and removed;
/// - [`Error::UnexpectedWord`](crate::Error::UnexpectedWord) for a plain
///   word (including an escaped one such as `\@home`).
pub fn parse_edit(input: &str, today: Date) -> Result<EditChanges> {
    let mut changes = EditChanges::default();
    // The word that set each field, to name both words in an error.
    let mut seen = Seen::default();
    let mut tag_words: BTreeMap<TagName, &str> = BTreeMap::new();

    for word in input.split_whitespace() {
        match classify(word, Mode::Edit, today)? {
            Token::Word(_) => {
                return Err(Error::UnexpectedWord {
                    word: word.to_string(),
                });
            }
            Token::Project(name) => {
                set(
                    &mut changes.project,
                    &mut seen.project,
                    Change::Set(name),
                    word,
                    "projects",
                )?;
            }
            Token::NoProject => {
                set(
                    &mut changes.project,
                    &mut seen.project,
                    Change::Clear,
                    word,
                    "projects",
                )?;
            }
            Token::Priority(p) => {
                set(
                    &mut changes.priority,
                    &mut seen.priority,
                    Change::Set(p),
                    word,
                    "priorities",
                )?;
            }
            Token::NoPriority => {
                set(
                    &mut changes.priority,
                    &mut seen.priority,
                    Change::Clear,
                    word,
                    "priorities",
                )?;
            }
            Token::Due(date) => {
                set(
                    &mut changes.due,
                    &mut seen.due,
                    Change::Set(date),
                    word,
                    "due dates",
                )?;
            }
            Token::NoDue => {
                set(
                    &mut changes.due,
                    &mut seen.due,
                    Change::Clear,
                    word,
                    "due dates",
                )?;
            }
            Token::Every(rule) => {
                let what = "recurrence rules";
                set(
                    &mut changes.every,
                    &mut seen.every,
                    Change::Set(rule),
                    word,
                    what,
                )?;
            }
            Token::NoEvery => {
                let what = "recurrence rules";
                set(
                    &mut changes.every,
                    &mut seen.every,
                    Change::Clear,
                    word,
                    what,
                )?;
            }
            Token::Tag(name) => {
                refuse_conflict(&changes.remove_tags, &tag_words, &name, word)?;
                tag_words.entry(name.clone()).or_insert(word);
                changes.add_tags.insert(name);
            }
            Token::RemoveTag(name) => {
                refuse_conflict(&changes.add_tags, &tag_words, &name, word)?;
                tag_words.entry(name.clone()).or_insert(word);
                changes.remove_tags.insert(name);
            }
        }
    }
    Ok(changes)
}

/// The word that last set each single-value field.
#[derive(Default)]
struct Seen<'a> {
    project: Option<&'a str>,
    priority: Option<&'a str>,
    due: Option<&'a str>,
    every: Option<&'a str>,
}

/// Applies a change to a field that may be given only once.
fn set<'a, T>(
    field: &mut Change<T>,
    seen: &mut Option<&'a str>,
    change: Change<T>,
    word: &'a str,
    what: &'static str,
) -> Result<()> {
    if let Some(first) = seen {
        return Err(Error::MultipleTokens {
            what,
            first: (*first).to_string(),
            second: word.to_string(),
        });
    }
    *seen = Some(word);
    *field = change;
    Ok(())
}

/// Refuses a tag that the other list (added or removed) already has.
fn refuse_conflict(
    other: &BTreeSet<TagName>,
    tag_words: &BTreeMap<TagName, &str>,
    name: &TagName,
    word: &str,
) -> Result<()> {
    if other.contains(name) {
        return Err(Error::MultipleTokens {
            what: "tag changes",
            first: tag_words.get(name).copied().unwrap_or_default().to_string(),
            second: word.to_string(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;
    use crate::parse::parse_rule;

    fn d(s: &str) -> Date {
        s.parse().unwrap()
    }

    fn parse(input: &str) -> EditChanges {
        parse_edit(input, d("2026-10-09")).unwrap()
    }

    fn fail(input: &str) -> Error {
        parse_edit(input, d("2026-10-09")).unwrap_err()
    }

    fn tags(names: &[&str]) -> BTreeSet<TagName> {
        names.iter().map(|n| TagName::new(n).unwrap()).collect()
    }

    #[test]
    fn empty_input_changes_nothing() {
        assert_eq!(parse(""), EditChanges::default());
        assert_eq!(parse("  "), EditChanges::default());
    }

    #[test]
    fn modifiers_set_fields() {
        let changes = parse("@work +a -b p:h due:fri every:2w");
        assert_eq!(
            changes,
            EditChanges {
                project: Change::Set(ProjectName::new("work").unwrap()),
                add_tags: tags(&["a"]),
                remove_tags: tags(&["b"]),
                priority: Change::Set(Priority::High),
                due: Change::Set(d("2026-10-16")),
                every: Change::Set(parse_rule("2w").unwrap()),
            }
        );
    }

    #[test]
    fn none_clears_fields() {
        let changes = parse("@none p:none due:none every:none");
        assert_eq!(
            changes,
            EditChanges {
                project: Change::Clear,
                priority: Change::Clear,
                due: Change::Clear,
                every: Change::Clear,
                ..EditChanges::default()
            }
        );
    }

    #[test]
    fn a_rule_alone_does_not_touch_the_due_date() {
        let changes = parse("every:week");
        assert_eq!(changes.every, Change::Set(parse_rule("1w").unwrap()));
        assert_eq!(changes.due, Change::Keep);
    }

    #[test]
    fn duplicate_tags_collapse() {
        let changes = parse("+a +A -b -b");
        assert_eq!(changes.add_tags, tags(&["a"]));
        assert_eq!(changes.remove_tags, tags(&["b"]));
    }

    #[test]
    fn adding_and_removing_the_same_tag_is_an_error() {
        assert_eq!(fail("+x -x").to_string(), "multiple tag changes: +x, -x");
        assert_eq!(fail("-X +x").to_string(), "multiple tag changes: -X, +x");
    }

    #[test]
    fn a_field_given_twice_is_an_error() {
        let cases = [
            ("@a @none", "multiple projects: @a, @none"),
            ("p:h p:none", "multiple priorities: p:h, p:none"),
            ("due:fri due:none", "multiple due dates: due:fri, due:none"),
            (
                "every:day every:none",
                "multiple recurrence rules: every:day, every:none",
            ),
        ];
        for (input, message) in cases {
            let err = fail(input);
            assert_eq!(err.to_string(), message);
            assert_eq!(err.hint(), Some("keep only one"));
        }
    }

    #[test]
    fn plain_words_are_refused() {
        let err = fail("rename");
        assert_eq!(err.to_string(), r#"unexpected word "rename""#);
        assert_eq!(err.hint(), Some("use --title to rename"));
        for input in [r"\@home", "-", "@", "p:h foo"] {
            let word = input.split(' ').next_back().unwrap();
            match fail(input) {
                Error::UnexpectedWord { word: got } => assert_eq!(got, word, "{input}"),
                other => panic!("{input}: {other:?}"),
            }
        }
    }

    #[test]
    fn hints_mention_none() {
        assert_eq!(
            fail("due:frday").hint(),
            Some("try: today, tomorrow, mon..sun, +3d, 2026-10-20, or none")
        );
    }
}
