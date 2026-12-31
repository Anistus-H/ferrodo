//! Classifying one whitespace-separated word of quick-add or edit input.
//!
//! [`classify`] decides what a single word means: a title word, a project,
//! a tag, or a `p:`/`due:`/`every:` modifier. It checks names and values and
//! reports bad ones with the token and a hint. Whether a token is allowed
//! where it appears (`@none` in quick-add, a title word in `fdo edit`, a
//! second project) is the job of the builders that collect the tokens.

use jiff::civil::Date;

use crate::error::{Error, Result};
use crate::model::{Priority, ProjectName, RecurRule, TagName};

/// Hint for a bad `due:` value.
pub(crate) const DATE_HINT: &str = "try: today, tomorrow, mon..sun, +3d, 2026-10-20";
/// Hint for a bad `due:` value in `fdo edit`, where `none` clears the date.
pub(crate) const DATE_HINT_EDIT: &str = "try: today, tomorrow, mon..sun, +3d, 2026-10-20, or none";
/// Hint for a bad `due:` value in a filter, which also takes `overdue`.
pub(crate) const DATE_HINT_FILTER: &str =
    "try: today, tomorrow, mon..sun, +3d, 2026-10-20, overdue, or none";
/// Hint for a bad `every:` value.
pub(crate) const RULE_HINT: &str = "try: day, week, month, year, 2w, weekday, mon,thu";
/// Hint for a bad `every:` value in `fdo edit`.
pub(crate) const RULE_HINT_EDIT: &str =
    "try: day, week, month, year, 2w, weekday, mon,thu, or none";
/// Hint for a bad `p:` value.
pub(crate) const PRIORITY_HINT: &str = "try: p:high, p:med, p:low (or p:h, p:m, p:l)";
/// Hint for a bad `p:` value in `fdo edit`.
pub(crate) const PRIORITY_HINT_EDIT: &str = "try: p:high, p:med, p:low (or p:h, p:m, p:l), or none";
/// Hint for a bad project or tag name.
pub(crate) const NAME_HINT: &str =
    "use letters, digits, - and _ (up to 50), starting with a letter or digit";
/// Hint for a project named `none`.
pub(crate) const PROJECT_NONE_HINT: &str = "\"none\" is reserved (@none means no project)";
/// Hint for a tag named `none`.
pub(crate) const TAG_NONE_HINT: &str = "\"none\" is reserved; choose another tag name";

/// The hint for an invalid tag name: [`TAG_NONE_HINT`] for `none`.
pub(crate) fn tag_hint(name: &str) -> &'static str {
    if name.eq_ignore_ascii_case("none") {
        TAG_NONE_HINT
    } else {
        NAME_HINT
    }
}

/// Which grammar a word is read in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// `fdo add` and the TUI edit box: `-word` is a title word.
    QuickAdd,
    /// `fdo edit` modifiers: `-name` removes a tag.
    Edit,
    /// Filters (`fdo list`, TUI search): `-name` means "lacks the tag".
    /// Filter-only keys (`by:`, `is:`, `due:overdue`) are read by the
    /// filter parser before it calls [`classify`].
    Filter,
}

/// What one word of input means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Token {
    /// A title word, with a leading `\` escape already removed.
    Word(String),
    /// `@name`
    Project(ProjectName),
    /// `@none`
    NoProject,
    /// `+name`
    Tag(TagName),
    /// `-name` (edit and filter only)
    RemoveTag(TagName),
    /// `p:high`, `p:h`, …
    Priority(Priority),
    /// `p:none`
    NoPriority,
    /// `due:<date>`
    Due(Date),
    /// `due:none`
    NoDue,
    /// `every:<rule>`
    Every(RecurRule),
    /// `every:none`
    NoEvery,
}

/// Reads one word. `today` resolves relative dates such as `due:fri`.
///
/// # Errors
///
/// [`Error::InvalidToken`] for a project or tag name that breaks the naming
/// rules, or a `p:`, `due:` or `every:` value that cannot be read.
pub(crate) fn classify(word: &str, mode: Mode, today: Date) -> Result<Token> {
    let invalid = |what, value: &str, expected| Error::InvalidToken {
        what,
        value: value.to_string(),
        token: word.to_string(),
        expected,
    };
    // Edit and filter input are modifiers: `-name` is a tag and `none` is a
    // value, so their hints mention it.
    let modifiers = mode != Mode::QuickAdd;

    if let Some(literal) = word.strip_prefix('\\') {
        return Ok(Token::Word(literal.to_string()));
    }
    if let Some(name) = after_sigil(word, '@') {
        if is_none(name) {
            return Ok(Token::NoProject);
        }
        return ProjectName::new(name)
            .map(Token::Project)
            .ok_or_else(|| invalid("project name", name, NAME_HINT));
    }
    if let Some(name) = after_sigil(word, '+') {
        return TagName::new(name)
            .map(Token::Tag)
            .ok_or_else(|| invalid("tag name", name, tag_hint(name)));
    }
    if modifiers && let Some(name) = after_sigil(word, '-') {
        return TagName::new(name)
            .map(Token::RemoveTag)
            .ok_or_else(|| invalid("tag name", name, tag_hint(name)));
    }
    if let Some((key, value)) = word.split_once(':') {
        let none = is_none(value);
        if key.eq_ignore_ascii_case("p") {
            if none {
                return Ok(Token::NoPriority);
            }
            let hint = if modifiers {
                PRIORITY_HINT_EDIT
            } else {
                PRIORITY_HINT
            };
            return priority(value)
                .map(Token::Priority)
                .ok_or_else(|| invalid("priority", value, hint));
        }
        if key.eq_ignore_ascii_case("due") {
            if none {
                return Ok(Token::NoDue);
            }
            let hint = match mode {
                Mode::QuickAdd => DATE_HINT,
                Mode::Edit => DATE_HINT_EDIT,
                Mode::Filter => DATE_HINT_FILTER,
            };
            return super::parse_date(value, today)
                .map(Token::Due)
                .ok_or_else(|| invalid("date", value, hint));
        }
        if key.eq_ignore_ascii_case("every") {
            if none {
                return Ok(Token::NoEvery);
            }
            let hint = if modifiers { RULE_HINT_EDIT } else { RULE_HINT };
            return super::parse_rule(value)
                .map(Token::Every)
                .ok_or_else(|| invalid("recurrence", value, hint));
        }
    }
    Ok(Token::Word(word.to_string()))
}

/// The text after a leading sigil, if there is any (a bare `@` is a word).
fn after_sigil(word: &str, sigil: char) -> Option<&str> {
    word.strip_prefix(sigil).filter(|rest| !rest.is_empty())
}

fn is_none(value: &str) -> bool {
    value.eq_ignore_ascii_case("none")
}

fn priority(value: &str) -> Option<Priority> {
    match value.to_ascii_lowercase().as_str() {
        "h" | "high" => Some(Priority::High),
        "m" | "med" => Some(Priority::Med),
        "l" | "low" => Some(Priority::Low),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse_rule;

    fn today() -> Date {
        "2026-10-09".parse().unwrap()
    }

    fn q(word: &str) -> Result<Token> {
        classify(word, Mode::QuickAdd, today())
    }

    fn e(word: &str) -> Result<Token> {
        classify(word, Mode::Edit, today())
    }

    fn word(text: &str) -> Token {
        Token::Word(text.to_string())
    }

    fn project(name: &str) -> Token {
        Token::Project(ProjectName::new(name).unwrap())
    }

    fn tag(name: &str) -> Token {
        Token::Tag(TagName::new(name).unwrap())
    }

    /// Asserts an `InvalidToken` and returns (what, value, token, hint).
    fn invalid(result: Result<Token>) -> (&'static str, String, String, &'static str) {
        match result {
            Err(Error::InvalidToken {
                what,
                value,
                token,
                expected,
            }) => (what, value, token, expected),
            other => panic!("expected InvalidToken, got {other:?}"),
        }
    }

    #[test]
    fn backslash_makes_a_literal_title_word() {
        assert_eq!(q(r"\@home").unwrap(), word("@home"));
        assert_eq!(q(r"\+1").unwrap(), word("+1"));
        assert_eq!(q(r"\p:x").unwrap(), word("p:x"));
        assert_eq!(q(r"\\x").unwrap(), word(r"\x"));
        assert_eq!(q(r"\").unwrap(), word(""));
        assert_eq!(e(r"\-x").unwrap(), word("-x"));
    }

    #[test]
    fn projects() {
        assert_eq!(q("@work").unwrap(), project("work"));
        assert_eq!(q("@Work").unwrap(), project("Work"));
        assert_eq!(q("@none").unwrap(), Token::NoProject);
        assert_eq!(q("@NONE").unwrap(), Token::NoProject);
        for (input, value) in [("@-x", "-x"), ("@café", "café"), ("@a.b", "a.b")] {
            let (what, got, token, hint) = invalid(q(input));
            assert_eq!(
                (what, got.as_str(), token.as_str(), hint),
                ("project name", value, input, NAME_HINT)
            );
        }
    }

    #[test]
    fn tags() {
        assert_eq!(q("+Backend").unwrap(), tag("backend"));
        let (what, value, _, hint) = invalid(q("+café"));
        assert_eq!(
            (what, value.as_str(), hint),
            ("tag name", "café", NAME_HINT)
        );
        assert_eq!(invalid(q("+none")).0, "tag name");
        assert_eq!(
            invalid(q("+None")).3,
            "\"none\" is reserved; choose another tag name"
        );
        assert_eq!(
            invalid(e("-none")).3,
            "\"none\" is reserved; choose another tag name"
        );
    }

    #[test]
    fn minus_removes_a_tag_only_in_edit() {
        assert_eq!(q("-backend").unwrap(), word("-backend"));
        assert_eq!(
            e("-backend").unwrap(),
            Token::RemoveTag(TagName::new("backend").unwrap())
        );
        assert_eq!(invalid(e("-café")).0, "tag name");
        assert_eq!(q("-").unwrap(), word("-"));
        assert_eq!(e("-").unwrap(), word("-"));
    }

    #[test]
    fn bare_sigils_are_title_words() {
        assert_eq!(q("@").unwrap(), word("@"));
        assert_eq!(q("+").unwrap(), word("+"));
    }

    #[test]
    fn priorities() {
        for input in ["p:h", "p:high", "p:HIGH", "P:high"] {
            assert_eq!(
                q(input).unwrap(),
                Token::Priority(Priority::High),
                "{input}"
            );
        }
        for input in ["p:m", "p:med"] {
            assert_eq!(q(input).unwrap(), Token::Priority(Priority::Med), "{input}");
        }
        for input in ["p:l", "p:low"] {
            assert_eq!(q(input).unwrap(), Token::Priority(Priority::Low), "{input}");
        }
        assert_eq!(q("p:none").unwrap(), Token::NoPriority);
        for input in ["p:x", "p:", "p:hä", "p:medium"] {
            let (what, _, token, hint) = invalid(q(input));
            assert_eq!(
                (what, token.as_str(), hint),
                ("priority", input, PRIORITY_HINT)
            );
        }
        assert_eq!(invalid(e("p:x")).3, PRIORITY_HINT_EDIT);
    }

    #[test]
    fn due_dates() {
        let friday: Date = "2026-10-16".parse().unwrap();
        assert_eq!(q("due:fri").unwrap(), Token::Due(friday));
        assert_eq!(q("Due:FRI").unwrap(), Token::Due(friday));
        assert_eq!(q("due:none").unwrap(), Token::NoDue);

        let err = q("due:frday").unwrap_err();
        assert_eq!(err.to_string(), r#"invalid date "frday" in "due:frday""#);
        assert_eq!(err.hint(), Some(DATE_HINT));
        assert_eq!(
            err.hint(),
            Some("try: today, tomorrow, mon..sun, +3d, 2026-10-20")
        );

        assert_eq!(invalid(q("due:")).1, "");
        assert_eq!(invalid(q("due:frü")).0, "date");
        assert_eq!(invalid(e("due:frday")).3, DATE_HINT_EDIT);
    }

    #[test]
    fn recurrence_rules() {
        assert_eq!(
            q("every:2w").unwrap(),
            Token::Every(parse_rule("2w").unwrap())
        );
        assert_eq!(
            q("EVERY:Week").unwrap(),
            Token::Every(parse_rule("1w").unwrap())
        );
        assert_eq!(q("every:none").unwrap(), Token::NoEvery);
        let (what, value, _, hint) = invalid(q("every:x"));
        assert_eq!((what, value.as_str(), hint), ("recurrence", "x", RULE_HINT));
        assert_eq!(invalid(e("every:x")).3, RULE_HINT_EDIT);
    }

    #[test]
    fn other_words_are_title_words() {
        for input in [
            "foo:bar",
            "https://x.y/z",
            "by:fri",
            "p",
            "due",
            "duex:fri",
            "café",
            ":x",
            "x:",
        ] {
            assert_eq!(q(input).unwrap(), word(input), "{input}");
        }
    }

    #[test]
    fn control_characters_in_a_bad_token_are_escaped() {
        let message = q("due:fr\u{7}i").unwrap_err().to_string();
        assert!(message.contains(r"\u{7}"), "{message}");
        let message = q("@a\u{202E}b").unwrap_err().to_string();
        assert!(message.contains(r"\u{202e}"), "{message}");
    }
}
