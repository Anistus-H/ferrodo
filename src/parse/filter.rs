//! Filters for `fdo list` and the TUI's `/` search:
//! `@work -old p:h by:fri is:done login`.
//!
//! Words are combined with AND. Relative dates are resolved when the filter
//! is parsed, so checking a task needs no clock.

use std::collections::{BTreeMap, BTreeSet};

use jiff::ToSpan;
use jiff::civil::Date;

use super::parse_date;
use super::token::{Mode, Token, classify};
use crate::error::{Error, Result};
use crate::model::{Priority, ProjectName, TagName, Task};

/// Hint for a bad `by:` value.
const BY_HINT: &str = "try: today, fri, +3d, 2026-10-20, week";
/// Hint for a bad `is:` value.
const STATUS_HINT: &str = "try: is:open, is:done, is:all";

/// Which tasks a filter selects by status (`is:`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusMatch {
    /// `is:open`: tasks not done.
    Open,
    /// `is:done`
    Done,
    /// `is:all`: both.
    All,
}

/// A condition on a field that a task may or may not have.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum FieldMatch<T> {
    /// No condition.
    #[default]
    Any,
    /// The field has this value (`@work`, `p:high`).
    Is(T),
    /// The field is empty (`@none`, `p:none`).
    Missing,
}

/// A condition on the due date.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DueMatch {
    /// No condition.
    #[default]
    Any,
    /// `due:<date>`: due exactly that day.
    On(Date),
    /// `by:<date>`, `by:week`: due on or before that day, overdue included.
    OnOrBefore(Date),
    /// `due:overdue`: due before this day (today when parsed).
    Before(Date),
    /// `due:none`: no due date.
    Missing,
}

/// A parsed filter. The default (empty input) matches every live task of
/// the status the caller's view asks for.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Filter {
    /// `is:`; `None` when not given, so the view decides.
    pub status: Option<StatusMatch>,
    /// `@name` / `@none`
    pub project: FieldMatch<ProjectName>,
    /// `+name`: the task has all of these.
    pub has_tags: BTreeSet<TagName>,
    /// `-name`: the task has none of these.
    pub lacks_tags: BTreeSet<TagName>,
    /// `p:high` … / `p:none`
    pub priority: FieldMatch<Priority>,
    /// `due:`, `by:`
    pub due: DueMatch,
    /// Other words, lowercased (Unicode-aware, see `fold`): each must appear
    /// in the title or the notes. Matching is done in memory; SQLite's
    /// `lower()` folds only ASCII and would disagree.
    pub words: Vec<String>,
}

/// Parses a filter; `today` resolves relative dates. Empty input gives
/// [`Filter::default`].
///
/// # Errors
///
/// - [`Error::InvalidToken`](crate::Error::InvalidToken) for a bad name or
///   value;
/// - [`Error::MultipleTokens`](crate::Error::MultipleTokens) for a second
///   project, priority, status or date filter, or a tag both required and
///   excluded.
pub fn parse_filter(input: &str, today: Date) -> Result<Filter> {
    let mut filter = Filter::default();
    // The word that set each single-value filter, to name both in an error.
    let mut status_word = None;
    let mut project_word = None;
    let mut priority_word = None;
    let mut date_word = None;
    let mut tag_words: BTreeMap<TagName, &str> = BTreeMap::new();

    for word in input.split_whitespace() {
        let invalid = |what, value: &str, expected| Error::InvalidToken {
            what,
            value: value.to_string(),
            token: word.to_string(),
            expected,
        };

        // Filter-only keys first.
        if let Some((key, value)) = word.split_once(':') {
            if key.eq_ignore_ascii_case("by") {
                let date = if value.eq_ignore_ascii_case("week") {
                    today.checked_add(7.days()).ok()
                } else {
                    parse_date(value, today)
                };
                let date = date.ok_or_else(|| invalid("date", value, BY_HINT))?;
                once(&mut date_word, word, "date filters")?;
                filter.due = DueMatch::OnOrBefore(date);
                continue;
            }
            if key.eq_ignore_ascii_case("due") && value.eq_ignore_ascii_case("overdue") {
                once(&mut date_word, word, "date filters")?;
                filter.due = DueMatch::Before(today);
                continue;
            }
            if key.eq_ignore_ascii_case("is") {
                let status = match value.to_ascii_lowercase().as_str() {
                    "open" => StatusMatch::Open,
                    "done" => StatusMatch::Done,
                    "all" => StatusMatch::All,
                    _ => return Err(invalid("status", value, STATUS_HINT)),
                };
                once(&mut status_word, word, "statuses")?;
                filter.status = Some(status);
                continue;
            }
            if key.eq_ignore_ascii_case("every") {
                // Not a filter key: plain text, like any other word.
                filter.words.push(fold(word));
                continue;
            }
        }

        match classify(word, Mode::Filter, today)? {
            Token::Word(text) => {
                if !text.is_empty() {
                    filter.words.push(fold(&text));
                }
            }
            // `every:` was taken above; treat these as text to be safe.
            Token::Every(_) | Token::NoEvery => filter.words.push(fold(word)),
            Token::Project(name) => {
                once(&mut project_word, word, "projects")?;
                filter.project = FieldMatch::Is(name);
            }
            Token::NoProject => {
                once(&mut project_word, word, "projects")?;
                filter.project = FieldMatch::Missing;
            }
            Token::Priority(p) => {
                once(&mut priority_word, word, "priorities")?;
                filter.priority = FieldMatch::Is(p);
            }
            Token::NoPriority => {
                once(&mut priority_word, word, "priorities")?;
                filter.priority = FieldMatch::Missing;
            }
            Token::Due(date) => {
                once(&mut date_word, word, "date filters")?;
                filter.due = DueMatch::On(date);
            }
            Token::NoDue => {
                once(&mut date_word, word, "date filters")?;
                filter.due = DueMatch::Missing;
            }
            Token::Tag(name) => {
                refuse_conflict(&filter.lacks_tags, &tag_words, &name, word)?;
                tag_words.entry(name.clone()).or_insert(word);
                filter.has_tags.insert(name);
            }
            Token::RemoveTag(name) => {
                refuse_conflict(&filter.has_tags, &tag_words, &name, word)?;
                tag_words.entry(name.clone()).or_insert(word);
                filter.lacks_tags.insert(name);
            }
        }
    }
    Ok(filter)
}

/// Lowercases text for case-insensitive search. The query and the task
/// text both go through this, so they always agree. Two letters need care:
/// `İ` would become `i` plus a combining dot (so `istanbul` would miss it),
/// and a final `Σ` would become `ς` (so a half-typed `ΚΑΣ` would stop
/// matching `ΚΑΣΑ`). Lowercasing one character at a time skips the
/// final-sigma rule, and both are mapped to their plain forms.
fn fold(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            'İ' => folded.push('i'),
            'ς' => folded.push('σ'),
            _ => folded.extend(c.to_lowercase()),
        }
    }
    folded
}

/// Records the word that sets a single-value filter, refusing a second one.
fn once<'a>(seen: &mut Option<&'a str>, word: &'a str, what: &'static str) -> Result<()> {
    if let Some(first) = seen {
        return Err(Error::MultipleTokens {
            what,
            first: (*first).to_string(),
            second: word.to_string(),
        });
    }
    *seen = Some(word);
    Ok(())
}

/// Refuses a tag that is already in the other set (required vs excluded).
fn refuse_conflict(
    other: &BTreeSet<TagName>,
    tag_words: &BTreeMap<TagName, &str>,
    name: &TagName,
    word: &str,
) -> Result<()> {
    if other.contains(name) {
        return Err(Error::MultipleTokens {
            what: "tag filters",
            first: tag_words.get(name).copied().unwrap_or_default().to_string(),
            second: word.to_string(),
        });
    }
    Ok(())
}

impl Filter {
    /// Whether `task` passes every part of the filter. `default_status` is
    /// used when the filter has no `is:`: the open views pass
    /// [`StatusMatch::Open`], the Done view [`StatusMatch::Done`].
    ///
    /// Deleted tasks never match. Subtasks are checked on their own; showing
    /// a parent as context is the view's job.
    #[must_use]
    pub fn matches(&self, task: &Task, default_status: StatusMatch) -> bool {
        if task.is_deleted() {
            return false;
        }
        let status_ok = match self.status.unwrap_or(default_status) {
            StatusMatch::Open => !task.status.is_done(),
            StatusMatch::Done => task.status.is_done(),
            StatusMatch::All => true,
        };
        // Project names are unique regardless of case, so `@Work` finds `work`.
        let project_ok = match &self.project {
            FieldMatch::Any => true,
            FieldMatch::Is(name) => task
                .project
                .as_ref()
                .is_some_and(|p| p.name.as_str().eq_ignore_ascii_case(name.as_str())),
            FieldMatch::Missing => task.project.is_none(),
        };
        let tags_ok =
            self.has_tags.is_subset(&task.tags) && self.lacks_tags.is_disjoint(&task.tags);
        let priority_ok = match &self.priority {
            FieldMatch::Any => true,
            FieldMatch::Is(p) => task.priority == Some(*p),
            FieldMatch::Missing => task.priority.is_none(),
        };
        let due = task.schedule.due();
        let due_ok = match self.due {
            DueMatch::Any => true,
            DueMatch::On(date) => due == Some(date),
            DueMatch::OnOrBefore(date) => due.is_some_and(|d| d <= date),
            DueMatch::Before(date) => due.is_some_and(|d| d < date),
            DueMatch::Missing => due.is_none(),
        };
        status_ok && project_ok && tags_ok && priority_ok && due_ok && self.text_matches(task)
    }

    /// Every word appears in the title or the notes, ignoring case.
    fn text_matches(&self, task: &Task) -> bool {
        if self.words.is_empty() {
            return true;
        }
        let title = fold(task.title.as_str());
        let notes = fold(task.notes.as_deref().unwrap_or_default());
        self.words
            .iter()
            .all(|word| title.contains(word.as_str()) || notes.contains(word.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;
    use crate::model::{ProjectId, ProjectRef, Schedule, ShortId, Status, TaskId, Title};
    use crate::parse::token::DATE_HINT_FILTER;
    use jiff::Timestamp;

    fn d(s: &str) -> Date {
        s.parse().unwrap()
    }

    /// A Friday.
    fn today() -> Date {
        d("2026-10-09")
    }

    fn f(input: &str) -> Filter {
        parse_filter(input, today()).unwrap()
    }

    fn fail(input: &str) -> Error {
        parse_filter(input, today()).unwrap_err()
    }

    fn tags(names: &[&str]) -> BTreeSet<TagName> {
        names.iter().map(|n| TagName::new(n).unwrap()).collect()
    }

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn empty_input_is_the_default() {
        assert_eq!(f(""), Filter::default());
        assert_eq!(f("   "), Filter::default());
        assert_eq!(f("").status, None);
    }

    #[test]
    fn every_field() {
        assert_eq!(
            f("@work +a -b p:h is:done login"),
            Filter {
                status: Some(StatusMatch::Done),
                project: FieldMatch::Is(ProjectName::new("work").unwrap()),
                has_tags: tags(&["a"]),
                lacks_tags: tags(&["b"]),
                priority: FieldMatch::Is(Priority::High),
                due: DueMatch::Any,
                words: words(&["login"]),
            }
        );
    }

    #[test]
    fn none_values() {
        let filter = f("@none p:none due:none");
        assert_eq!(filter.project, FieldMatch::Missing);
        assert_eq!(filter.priority, FieldMatch::Missing);
        assert_eq!(filter.due, DueMatch::Missing);
    }

    #[test]
    fn date_filters() {
        assert_eq!(f("due:fri").due, DueMatch::On(d("2026-10-16")));
        assert_eq!(f("by:fri").due, DueMatch::OnOrBefore(d("2026-10-16")));
        assert_eq!(f("By:WEEK").due, DueMatch::OnOrBefore(d("2026-10-16")));
        assert_eq!(f("by:today").due, DueMatch::OnOrBefore(today()));
        assert_eq!(f("due:overdue").due, DueMatch::Before(today()));
        assert_eq!(f("DUE:Overdue").due, DueMatch::Before(today()));
    }

    #[test]
    fn statuses() {
        assert_eq!(f("is:open").status, Some(StatusMatch::Open));
        assert_eq!(f("IS:Done").status, Some(StatusMatch::Done));
        assert_eq!(f("is:ALL").status, Some(StatusMatch::All));
    }

    #[test]
    fn other_words_are_lowercased_text() {
        assert_eq!(
            f(r"Fix \@home every:week foo:bar LOGIN").words,
            words(&["fix", "@home", "every:week", "foo:bar", "login"])
        );
    }

    #[test]
    fn half_typed_words_are_text() {
        assert_eq!(f("@").words, words(&["@"]));
        assert_eq!(f("+").words, words(&["+"]));
        assert_eq!(f("-").words, words(&["-"]));
        assert_eq!(f(r"\").words, words(&[]));
    }

    #[test]
    fn repeated_tags_collapse() {
        let filter = f("+a +A -b -b");
        assert_eq!(filter.has_tags, tags(&["a"]));
        assert_eq!(filter.lacks_tags, tags(&["b"]));
    }

    #[test]
    fn bad_values() {
        let err = fail("by:frday");
        assert_eq!(err.to_string(), r#"invalid date "frday" in "by:frday""#);
        assert_eq!(err.hint(), Some(BY_HINT));
        for input in ["by:none", "by:overdue", "by:"] {
            assert!(
                matches!(fail(input), Error::InvalidToken { what: "date", .. }),
                "{input}"
            );
        }
        assert_eq!(fail("due:frday").hint(), Some(DATE_HINT_FILTER));

        let err = fail("is:closed");
        assert_eq!(err.to_string(), r#"invalid status "closed" in "is:closed""#);
        assert_eq!(err.hint(), Some(STATUS_HINT));
        assert!(matches!(
            fail("is:"),
            Error::InvalidToken { what: "status", .. }
        ));
    }

    #[test]
    fn single_value_filters_given_twice() {
        let cases = [
            ("@a @b", "multiple projects: @a, @b"),
            ("p:h p:none", "multiple priorities: p:h, p:none"),
            ("is:done is:all", "multiple statuses: is:done, is:all"),
            ("due:fri by:mon", "multiple date filters: due:fri, by:mon"),
            (
                "due:overdue due:none",
                "multiple date filters: due:overdue, due:none",
            ),
            ("+x -X", "multiple tag filters: +x, -X"),
        ];
        for (input, message) in cases {
            let err = fail(input);
            assert_eq!(err.to_string(), message);
            assert_eq!(err.hint(), Some("keep only one"));
        }
    }

    #[test]
    fn dates_past_year_9999_are_errors() {
        for input in ["by:week", "by:+1d"] {
            let err = parse_filter(input, d("9999-12-31")).unwrap_err();
            assert!(
                matches!(err, Error::InvalidToken { what: "date", .. }),
                "{input}"
            );
        }
    }

    // ---- matching --------------------------------------------------------

    fn now() -> Timestamp {
        "2026-10-09T10:00:00Z".parse().unwrap()
    }

    /// An open task with only a title.
    fn task(title: &str) -> Task {
        Task {
            id: TaskId::from_parts(now(), 1),
            short_id: ShortId::new(1).unwrap(),
            title: Title::new(title).unwrap(),
            notes: None,
            status: Status::Open,
            priority: None,
            schedule: Schedule::Unscheduled,
            project: None,
            tags: BTreeSet::new(),
            parent: None,
            created_at: now(),
            updated_at: now(),
            deleted_at: None,
        }
    }

    fn done(mut task: Task) -> Task {
        task.status = Status::Done {
            completed_at: now(),
        };
        task
    }

    fn in_project(mut task: Task, name: &str) -> Task {
        task.project = Some(ProjectRef {
            id: ProjectId::from_parts(now(), 2),
            name: ProjectName::new(name).unwrap(),
        });
        task
    }

    fn due(mut task: Task, date: &str) -> Task {
        task.schedule = Schedule::Due(d(date));
        task
    }

    /// Matches with the default of the open views.
    fn m(filter: &str, task: &Task) -> bool {
        f(filter).matches(task, StatusMatch::Open)
    }

    #[test]
    fn status_comes_from_the_view_unless_given() {
        let open = task("x");
        let finished = done(task("x"));
        assert!(m("", &open));
        assert!(!m("", &finished));
        assert!(f("").matches(&finished, StatusMatch::Done));
        assert!(!f("").matches(&open, StatusMatch::Done));
        assert!(m("is:all", &open) && m("is:all", &finished));
        assert!(f("is:open").matches(&open, StatusMatch::Done));
        assert!(!f("is:open").matches(&finished, StatusMatch::Done));
    }

    #[test]
    fn deleted_tasks_never_match() {
        let mut deleted = task("x");
        deleted.deleted_at = Some(now());
        assert!(!m("", &deleted));
        assert!(!m("is:all", &deleted));
    }

    #[test]
    fn projects() {
        let work = in_project(task("x"), "work");
        let loose = task("x");
        assert!(m("@work", &work));
        assert!(m("@WORK", &work));
        assert!(!m("@home", &work));
        assert!(!m("@none", &work));
        assert!(m("@none", &loose));
        assert!(!m("@work", &loose));
    }

    #[test]
    fn required_and_excluded_tags() {
        let mut tagged = task("x");
        tagged.tags = tags(&["a", "b"]);
        for (filter, expected) in [
            ("+a", true),
            ("+a +b", true),
            ("+a +c", false),
            ("-c", true),
            ("-a", false),
            ("+a -c", true),
        ] {
            assert_eq!(m(filter, &tagged), expected, "{filter}");
        }
    }

    #[test]
    fn priorities() {
        let mut high = task("x");
        high.priority = Some(Priority::High);
        assert!(m("p:h", &high));
        assert!(!m("p:l", &high));
        assert!(!m("p:none", &high));
        assert!(m("p:none", &task("x")));
    }

    #[test]
    fn due_dates() {
        let tasks = [
            due(task("x"), "2026-10-08"), // yesterday (overdue)
            due(task("x"), "2026-10-09"), // today
            due(task("x"), "2026-10-16"), // Friday
            task("x"),                    // no due date
        ];
        let table = [
            ("due:fri", [false, false, true, false]),
            ("by:fri", [true, true, true, false]),
            ("by:today", [true, true, false, false]), // the Today view
            ("due:overdue", [true, false, false, false]),
            ("due:none", [false, false, false, true]),
        ];
        for (filter, expected) in table {
            let got = tasks.each_ref().map(|t| m(filter, t));
            assert_eq!(got, expected, "{filter}");
        }
    }

    #[test]
    fn text_in_title_or_notes() {
        let login = task("Fix LOGIN bug");
        assert!(m("login", &login));
        assert!(m("fix bug", &login));
        assert!(!m("logout", &login));
        assert!(!m("fix logout", &login));

        let mut no_notes = task("x");
        no_notes.notes = None;
        let mut empty_notes = task("x");
        empty_notes.notes = Some(String::new());
        let mut notes = task("x");
        notes.notes = Some("call Été".to_string());
        for filter in ["été", "ÉTÉ"] {
            assert!(!m(filter, &no_notes), "{filter}");
            assert!(!m(filter, &empty_notes), "{filter}");
            assert!(m(filter, &notes), "{filter}");
        }

        // Lowercasing that changes the length must not panic.
        let _ = m("STRASSE", &task("straße"));
    }

    #[test]
    fn letters_whose_lowercase_is_special_still_match() {
        // `İ` lowercases to `i` plus a combining dot in Rust; searching
        // `istanbul` must still find it, in either direction.
        let istanbul = task("İstanbul trip");
        assert!(m("istanbul", &istanbul));
        assert!(m("İSTANBUL", &istanbul));
        assert!(m("İstanbul", &task("istanbul trip")));
        // A final `Σ` in the query lowercases to `ς`; a word being typed
        // must keep matching the `σ` inside the title, and the other way.
        assert!(m("ΚΑΣ", &task("ΚΑΣΑ")));
        assert!(m("κασ", &task("ΚΑΣΑ")));
        assert!(m("ΚΑΣ", &task("κας")));
    }

    #[test]
    fn all_parts_must_match() {
        let mut full = due(in_project(task("Fix login"), "work"), "2026-10-16");
        full.tags = [TagName::new("a").unwrap()].into();
        full.priority = Some(Priority::High);
        assert!(m("@work +a p:h by:fri login", &full));
        for filter in [
            "@home +a p:h by:fri login",
            "@work +b p:h by:fri login",
            "@work +a p:l by:fri login",
            "@work +a p:h by:thu login",
            "@work +a p:h by:fri logout",
        ] {
            assert!(!m(filter, &full), "{filter}");
        }
    }
}
