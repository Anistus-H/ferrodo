//! The crate-wide error type and its mapping to process exit codes.
//!
//! Every fallible function in ferrodo returns [`Result`]. Each [`Error`]
//! variant knows which exit code the `fdo` binary should end with, and may
//! carry a hint telling the user what to do next.
//!
//! Message style: the message says what went wrong (lowercase, no trailing
//! period); the hint, if any, says what to do about it.

use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};

use crate::config::Problem;
use crate::model::is_forbidden_in_title;

/// Result type used throughout ferrodo; the error defaults to [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Every way a ferrodo operation can fail.
///
/// Variants are grouped by the exit code they map to (see [`Error::exit_code`]).
/// New variants are added alongside the code that needs them.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    // ---- runtime errors: exit code 1 -------------------------------------
    /// An I/O operation failed. `context` says what was being done
    /// (for example `"cannot create data directory /home/me/.local/share/ferrodo"`).
    #[error("{context}")]
    Io {
        /// What ferrodo was trying to do when the I/O error happened.
        context: String,
        /// The underlying operating-system error.
        #[source]
        source: io::Error,
    },

    /// An environment variable that ferrodo reads has a value it cannot use,
    /// for example `FERRODO_NOW=yesterday`.
    #[error("invalid value \"{}\" for {var}", shown(.value))]
    InvalidEnv {
        /// The variable's name, e.g. `"FERRODO_NOW"`.
        var: &'static str,
        /// The value as found; non-UTF-8 bytes are replaced with `�`.
        value: String,
        /// What a valid value looks like, shown as the hint.
        expected: &'static str,
    },

    /// A database operation failed. `context` says what was being done
    /// (for example `"cannot open database /home/me/.local/share/ferrodo/ferrodo.db"`).
    #[error("{context}")]
    Database {
        /// What ferrodo was trying to do when the database error happened.
        context: String,
        /// The underlying SQLite error.
        #[source]
        source: rusqlite::Error,
    },

    /// The database was written by a newer `fdo` with a schema this binary
    /// doesn't know. The file is left untouched.
    #[error("database schema v{found} is newer than this fdo (supports v{supported})")]
    SchemaTooNew {
        /// The schema version found in the file.
        found: u32,
        /// The newest schema version this binary supports.
        supported: u32,
    },

    /// The file is an SQLite database that belongs to another program. It is
    /// left untouched.
    #[error("{path} is not a ferrodo database")]
    NotFerrodoDatabase {
        /// The database path, as shown to the user.
        path: String,
    },

    /// Another process held the database lock for longer than the busy
    /// timeout.
    #[error("the database is busy")]
    DatabaseBusy,

    /// No `--db` or `FERRODO_DB` was given and there is no home directory to
    /// put the database in.
    #[error("cannot find a data directory for the database")]
    NoDataDir,

    /// The config file has mistakes. The message is the first one as
    /// `<path>:<line>:<col>: <problem>`, or all of them with `every`.
    #[error("{}", config_problems(path, problems, *every))]
    Config {
        /// The config file.
        path: PathBuf,
        /// Every problem, in file order (at least one).
        problems: Vec<Problem>,
        /// Show every problem (`fdo config check`) instead of the first.
        every: bool,
        /// What to run to check the file (shown unless `every`), e.g.
        /// `run 'fdo config check' to check it`.
        hint: String,
    },

    /// An export file can't be imported: its problems (`tasks[3].due: …`),
    /// or the rules the merged list would break. Nothing was written.
    #[error("{}", import_problems(file, problems))]
    Import {
        /// The file as named (`backup.json`, or `stdin`).
        file: String,
        /// Every problem, in file order (at least one).
        problems: Vec<String>,
        /// What to do: `nothing was imported`, or `upgrade fdo`.
        hint: &'static str,
    },

    /// `fdo config init` has nowhere to write: no `--config`, no
    /// `FERRODO_CONFIG` and no home directory.
    #[error("no config directory (HOME is not set)")]
    NoConfigDir,

    /// The config file named by `--config` or `FERRODO_CONFIG` doesn't exist.
    #[error("config file {} not found", path.display())]
    ConfigNotFound {
        /// The missing file.
        path: PathBuf,
    },

    /// The notes editor could not be found, could not be started, failed,
    /// or saved something that is not text. Nothing was changed.
    #[error("{reason}")]
    Editor {
        /// What went wrong.
        reason: String,
        /// What to do about it, if there is something.
        hint: Option<String>,
    },

    /// A stored value cannot be read, for example a due date that is not a
    /// date. Only possible if the file was edited by another tool.
    #[error("invalid {column} in {table} row {}", shown(.key))]
    BadRow {
        /// The table, e.g. `"tasks"`.
        table: &'static str,
        /// The row's primary key.
        key: String,
        /// The column holding the bad value, e.g. `"due_date"`.
        column: &'static str,
    },

    // ---- usage and parse errors: exit code 2 -----------------------------
    /// A token in quick-add, edit-modifier or filter input is malformed,
    /// for example the date in `due:frday`.
    #[error("invalid {what} \"{}\" in \"{}\"", shown(.value), shown(.token))]
    InvalidToken {
        /// What kind of value was expected, e.g. `"date"` or `"priority"`.
        what: &'static str,
        /// The part of the token that is wrong, e.g. `"frday"`.
        value: String,
        /// The whole token as the user typed it, e.g. `"due:frday"`.
        token: String,
        /// Examples of valid values, shown as the hint.
        expected: &'static str,
    },

    /// The task title is empty after removing projects, tags and modifiers.
    #[error("title is empty")]
    EmptyTitle,

    /// The title has text but cannot be stored, for example because it is
    /// too long.
    #[error("invalid title: {reason}")]
    InvalidTitle {
        /// Why, e.g. `"longer than 500 characters"`.
        reason: &'static str,
    },

    /// A field was given twice where only one is allowed, for example two
    /// projects in `fdo add Fix @a @b`.
    #[error("multiple {what}: {}, {}", shown(.first), shown(.second))]
    MultipleTokens {
        /// The field in the plural, e.g. `"projects"` or `"due dates"`.
        what: &'static str,
        /// The first token as typed, e.g. `"@a"`.
        first: String,
        /// The second token as typed, e.g. `"@b"`.
        second: String,
    },

    /// The operation breaks a rule about tasks, for example adding a subtask
    /// to a parent that is done.
    #[error("{}", shown(.reason))]
    NotAllowed {
        /// What is wrong, e.g. `"parent 4 is done"`.
        reason: String,
        /// What to do instead, e.g. `"reopen it first"`.
        hint: Option<&'static str>,
    },

    /// A plain word where only modifiers are accepted (`fdo edit 12 foo`).
    #[error("unexpected word \"{}\"", shown(.word))]
    UnexpectedWord {
        /// The word as typed.
        word: String,
    },

    // ---- not found: exit code 3 ------------------------------------------
    /// No live task has this short ID.
    #[error("task {id} not found")]
    TaskNotFound {
        /// The short ID the user asked for.
        id: u64,
    },

    // ---- refused: exit code 4 --------------------------------------------
    /// The operation is allowed, but only when confirmed with a flag such as
    /// `--force` or `--yes`.
    #[error("{reason}")]
    Refused {
        /// Why it was refused, e.g. `"task 4 has 2 open subtasks"`.
        reason: String,
        /// How to go ahead anyway, e.g. `"use --force to complete them too"`.
        hint: &'static str,
    },
}

impl Error {
    /// The process exit code the `fdo` binary ends with for this error.
    ///
    /// | Code | Meaning |
    /// |------|---------|
    /// | 1 | runtime error (I/O, database, config) |
    /// | 2 | usage or parse error |
    /// | 3 | task ID not found |
    /// | 4 | refused; needs `--force` or `--yes` |
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Io { .. }
            | Self::InvalidEnv { .. }
            | Self::Database { .. }
            | Self::SchemaTooNew { .. }
            | Self::NotFerrodoDatabase { .. }
            | Self::DatabaseBusy
            | Self::NoDataDir
            | Self::Config { .. }
            | Self::ConfigNotFound { .. }
            | Self::NoConfigDir
            | Self::Import { .. }
            | Self::Editor { .. }
            | Self::BadRow { .. } => 1,
            Self::InvalidToken { .. }
            | Self::EmptyTitle
            | Self::InvalidTitle { .. }
            | Self::MultipleTokens { .. }
            | Self::UnexpectedWord { .. }
            | Self::NotAllowed { .. } => 2,
            Self::TaskNotFound { .. } => 3,
            Self::Refused { .. } => 4,
        }
    }

    /// A suggestion for what the user can do next, if there is one.
    #[must_use]
    pub fn hint(&self) -> Option<&str> {
        match self {
            Self::InvalidEnv { expected, .. } | Self::InvalidToken { expected, .. } => {
                Some(expected)
            }
            Self::Refused { hint, .. } | Self::Import { hint, .. } => Some(hint),
            Self::NotAllowed { hint, .. } => *hint,
            Self::Editor { hint, .. } => hint.as_deref(),
            Self::MultipleTokens { .. } => Some("keep only one"),
            Self::DatabaseBusy => Some("another fdo is writing; try again"),
            Self::NoDataDir => Some("use --db or set FERRODO_DB"),
            Self::Config {
                every: false, hint, ..
            } => Some(hint),
            Self::NoConfigDir => Some("use --config PATH"),
            Self::ConfigNotFound { .. } => {
                Some("check --config and FERRODO_CONFIG, or create it with 'fdo config init'")
            }
            Self::BadRow { .. } => Some("the database was changed outside fdo"),
            Self::UnexpectedWord { .. } => Some("use --title to rename"),
            Self::SchemaTooNew { .. } => Some("upgrade fdo"),
            Self::NotFerrodoDatabase { .. } => {
                Some("it belongs to another program; use a different database path")
            }
            Self::Io { .. }
            | Self::Config { every: true, .. }
            | Self::Database { .. }
            | Self::EmptyTitle
            | Self::InvalidTitle { .. }
            | Self::TaskNotFound { .. } => None,
        }
    }

    /// The full text to print on stderr: `error: <message>`, the chain of
    /// underlying causes joined with `": "`, and an optional `hint:` line.
    #[must_use]
    pub fn report(&self) -> String {
        let mut text = format!("error: {self}");

        // Walk the chain of causes, e.g. the io::Error behind an Io variant.
        let mut cause = std::error::Error::source(self);
        while let Some(err) = cause {
            text.push_str(": ");
            // An SQLite failure is printed as its message plus its extended
            // code, and ends the chain: rusqlite's own cause only repeats the
            // message ("Error code 26: file is not a database").
            if let Some(rusqlite::Error::SqliteFailure(sqlite, Some(message))) =
                err.downcast_ref::<rusqlite::Error>()
            {
                // Writing to a String cannot fail.
                let _ = write!(text, "{message} (sqlite code {})", sqlite.extended_code);
                break;
            }
            text.push_str(&err.to_string());
            cause = err.source();
        }

        if let Some(hint) = self.hint() {
            text.push_str("\nhint: ");
            text.push_str(hint);
        }
        text
    }
}

/// Import problems as `<file>: <problem>`, each after the first on its own
/// `error:` line; at most 20, then how many more there are.
fn import_problems(file: &str, problems: &[String]) -> String {
    const SHOWN: usize = 20;
    let mut lines: Vec<String> = problems
        .iter()
        .take(SHOWN)
        .map(|problem| format!("{file}: {problem}"))
        .collect();
    if problems.len() > SHOWN {
        lines.push(format!("{file}: … and {} more", problems.len() - SHOWN));
    }
    lines.join("\nerror: ")
}

/// Config problems as `<path>:<line>:<col>: <problem>`: the first one, or
/// with `every` all of them, each after the first on its own `error:` line.
fn config_problems(path: &Path, problems: &[Problem], every: bool) -> String {
    let count = if every { problems.len() } else { 1 };
    problems
        .iter()
        .take(count)
        .map(|problem| format!("{}:{problem}", path.display()))
        .collect::<Vec<_>>()
        .join("\nerror: ")
}

/// A user-supplied value made safe to print inside a message: control
/// characters and invisible formatting characters (bidi overrides,
/// zero-width spaces) are written as `\u{…}`, so a newline or a direction
/// override in the input cannot break or disguise the error line. Everything
/// else, including `\`, is printed as typed.
fn shown(value: &str) -> String {
    let mut text = String::with_capacity(value.len());
    for c in value.chars() {
        if c.is_control() || is_forbidden_in_title(c) {
            text.extend(c.escape_unicode());
        } else {
            text.push(c);
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn io_error() -> Error {
        Error::Io {
            context: "cannot open database /tmp/x.db".to_string(),
            source: io::Error::new(io::ErrorKind::PermissionDenied, "permission denied"),
        }
    }

    fn invalid_env() -> Error {
        Error::InvalidEnv {
            var: "FERRODO_NOW",
            value: "yesterday".to_string(),
            expected: "use an RFC 3339 timestamp, e.g. 2026-10-09T10:00:00Z",
        }
    }

    fn database_error() -> Error {
        const SQLITE_NOTADB: std::ffi::c_int = 26;
        Error::Database {
            context: "cannot open database /tmp/x.db".to_string(),
            source: rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(SQLITE_NOTADB),
                Some("file is not a database".to_string()),
            ),
        }
    }

    fn schema_too_new() -> Error {
        Error::SchemaTooNew {
            found: 2,
            supported: 1,
        }
    }

    #[test]
    fn not_ferrodo_database_names_the_file_and_suggests_another_path() {
        let err = Error::NotFerrodoDatabase {
            path: "/home/me/bookmarks.db".to_string(),
        };
        assert_eq!(err.exit_code(), 1);
        assert_eq!(
            err.report(),
            "error: /home/me/bookmarks.db is not a ferrodo database\n\
             hint: it belongs to another program; use a different database path"
        );
    }

    fn invalid_date() -> Error {
        Error::InvalidToken {
            what: "date",
            value: "frday".to_string(),
            token: "due:frday".to_string(),
            expected: "try: today, tomorrow, mon..sun, +3d, 2026-10-20",
        }
    }

    fn refused() -> Error {
        Error::Refused {
            reason: "task 4 has 2 open subtasks".to_string(),
            hint: "use --force to complete them too",
        }
    }

    fn multiple_tokens() -> Error {
        Error::MultipleTokens {
            what: "projects",
            first: "@a".to_string(),
            second: "@b".to_string(),
        }
    }

    fn unexpected_word(word: &str) -> Error {
        Error::UnexpectedWord {
            word: word.to_string(),
        }
    }

    fn invalid_title() -> Error {
        Error::InvalidTitle {
            reason: "longer than 500 characters",
        }
    }

    #[test]
    fn new_parse_errors_follow_the_table() {
        assert_eq!(multiple_tokens().exit_code(), 2);
        assert_eq!(unexpected_word("foo").exit_code(), 2);
        assert_eq!(invalid_title().exit_code(), 2);

        assert_eq!(multiple_tokens().to_string(), "multiple projects: @a, @b");
        assert_eq!(
            unexpected_word("foo").to_string(),
            r#"unexpected word "foo""#
        );
        assert_eq!(
            invalid_title().to_string(),
            "invalid title: longer than 500 characters"
        );

        assert_eq!(multiple_tokens().hint(), Some("keep only one"));
        assert_eq!(unexpected_word("foo").hint(), Some("use --title to rename"));
        assert_eq!(invalid_title().hint(), None);
    }

    #[test]
    fn not_allowed_says_why_and_what_to_do() {
        let err = Error::NotAllowed {
            reason: "parent 4 is done".to_string(),
            hint: Some("reopen it first"),
        };
        assert_eq!(err.exit_code(), 2);
        assert_eq!(err.to_string(), "parent 4 is done");
        assert_eq!(err.hint(), Some("reopen it first"));
        let bare = Error::NotAllowed {
            reason: "x".to_string(),
            hint: None,
        };
        assert_eq!(bare.hint(), None);
    }

    #[test]
    fn database_errors_follow_the_table() {
        let busy = Error::DatabaseBusy;
        assert_eq!(busy.exit_code(), 1);
        assert_eq!(busy.to_string(), "the database is busy");
        assert_eq!(busy.hint(), Some("another fdo is writing; try again"));

        let bad = Error::BadRow {
            table: "tasks",
            key: "01ARZ3NDEKTSV4RRFFQ69G5FAV".to_string(),
            column: "due_date",
        };
        assert_eq!(bad.exit_code(), 1);
        assert_eq!(
            bad.to_string(),
            "invalid due_date in tasks row 01ARZ3NDEKTSV4RRFFQ69G5FAV"
        );
        assert_eq!(bad.hint(), Some("the database was changed outside fdo"));
    }

    #[test]
    fn control_characters_are_escaped_in_messages() {
        let token = Error::InvalidToken {
            what: "date",
            value: "fr\u{7}i".to_string(),
            token: "due:fr\u{7}i".to_string(),
            expected: "try: today",
        };
        assert_eq!(
            token.to_string(),
            r#"invalid date "fr\u{7}i" in "due:fr\u{7}i""#
        );

        let env = Error::InvalidEnv {
            var: "FERRODO_NOW",
            value: "a\nb".to_string(),
            expected: "x",
        };
        assert!(env.to_string().contains(r"a\u{a}b"));
        assert!(!env.to_string().contains('\n'));

        assert_eq!(
            unexpected_word("a\u{202E}b").to_string(),
            r#"unexpected word "a\u{202e}b""#
        );
        let multiple = Error::MultipleTokens {
            what: "projects",
            first: "@a\u{1b}".to_string(),
            second: "@b\u{200B}".to_string(),
        };
        assert_eq!(
            multiple.to_string(),
            r"multiple projects: @a\u{1b}, @b\u{200b}"
        );
    }

    #[test]
    fn backslashes_and_unicode_print_as_typed() {
        assert_eq!(
            unexpected_word(r"\@home").to_string(),
            r#"unexpected word "\@home""#
        );
        assert_eq!(
            unexpected_word("café").to_string(),
            r#"unexpected word "café""#
        );
    }

    #[test]
    fn exit_codes_match_the_documented_table() {
        assert_eq!(io_error().exit_code(), 1);
        assert_eq!(invalid_env().exit_code(), 1);
        assert_eq!(database_error().exit_code(), 1);
        assert_eq!(schema_too_new().exit_code(), 1);
        assert_eq!(invalid_date().exit_code(), 2);
        assert_eq!(Error::EmptyTitle.exit_code(), 2);
        assert_eq!(Error::TaskNotFound { id: 12 }.exit_code(), 3);
        assert_eq!(refused().exit_code(), 4);
    }

    #[test]
    fn messages_say_what_went_wrong() {
        assert_eq!(
            schema_too_new().to_string(),
            "database schema v2 is newer than this fdo (supports v1)"
        );
        assert_eq!(
            database_error().to_string(),
            "cannot open database /tmp/x.db"
        );
        assert_eq!(
            invalid_env().to_string(),
            r#"invalid value "yesterday" for FERRODO_NOW"#
        );
        assert_eq!(
            invalid_date().to_string(),
            r#"invalid date "frday" in "due:frday""#
        );
        assert_eq!(Error::EmptyTitle.to_string(), "title is empty");
        assert_eq!(
            Error::TaskNotFound { id: 12 }.to_string(),
            "task 12 not found"
        );
        assert_eq!(refused().to_string(), "task 4 has 2 open subtasks");
    }

    #[test]
    fn io_message_excludes_the_cause_so_it_is_not_printed_twice() {
        // The cause is reachable through source(); report() appends it once.
        let err = io_error();
        assert_eq!(err.to_string(), "cannot open database /tmp/x.db");
        assert!(std::error::Error::source(&err).is_some());
    }

    #[test]
    fn hints_are_present_only_where_there_is_something_to_suggest() {
        assert_eq!(
            invalid_date().hint(),
            Some("try: today, tomorrow, mon..sun, +3d, 2026-10-20")
        );
        assert_eq!(refused().hint(), Some("use --force to complete them too"));
        assert_eq!(
            invalid_env().hint(),
            Some("use an RFC 3339 timestamp, e.g. 2026-10-09T10:00:00Z")
        );
        assert_eq!(schema_too_new().hint(), Some("upgrade fdo"));
        assert_eq!(io_error().hint(), None);
        assert_eq!(database_error().hint(), None);
        assert_eq!(Error::EmptyTitle.hint(), None);
        assert_eq!(Error::TaskNotFound { id: 1 }.hint(), None);
    }

    #[test]
    fn import_errors_list_problems() {
        let import = |n: usize| Error::Import {
            file: "b.json".to_string(),
            problems: (1..=n).map(|i| format!("tasks[{i}].due: bad")).collect(),
            hint: "nothing was imported",
        };
        assert_eq!(import(1).exit_code(), 1);
        assert_eq!(
            import(3).report(),
            "error: b.json: tasks[1].due: bad\n\
             error: b.json: tasks[2].due: bad\n\
             error: b.json: tasks[3].due: bad\n\
             hint: nothing was imported"
        );
        let many = import(25).report();
        assert_eq!(many.matches("error: ").count(), 21, "{many}");
        assert!(
            many.contains("error: b.json: tasks[20].due: bad\n"),
            "{many}"
        );
        assert!(!many.contains("tasks[21]"), "{many}");
        assert!(
            many.ends_with("error: b.json: … and 5 more\nhint: nothing was imported"),
            "{many}"
        );
    }

    #[test]
    fn report_appends_the_cause_chain() {
        assert_eq!(
            io_error().report(),
            "error: cannot open database /tmp/x.db: permission denied"
        );
    }

    #[test]
    fn database_report_shows_the_sqlite_message_and_code_once() {
        // rusqlite's error shows SQLite's message, and its own cause repeats
        // it as "Error code 26: file is not a database". Print the message
        // once, with the (extended) code that tells similar errors apart.
        assert_eq!(
            database_error().report(),
            "error: cannot open database /tmp/x.db: file is not a database (sqlite code 26)"
        );
    }

    #[test]
    fn report_keeps_causes_that_merely_end_alike() {
        // Only rusqlite's duplicate is collapsed; other chains are printed in
        // full even if one message ends with the previous one.
        #[derive(Debug, thiserror::Error)]
        #[error("connection timed out")]
        struct Inner;

        #[derive(Debug, thiserror::Error)]
        #[error("timed out")]
        struct Outer(#[source] Inner);

        let err = Error::Io {
            context: "cannot sync".to_string(),
            source: io::Error::other(Outer(Inner)),
        };
        assert_eq!(
            err.report(),
            "error: cannot sync: timed out: connection timed out"
        );
    }

    #[test]
    fn schema_too_new_report_says_to_upgrade() {
        assert_eq!(
            schema_too_new().report(),
            "error: database schema v2 is newer than this fdo (supports v1)\nhint: upgrade fdo"
        );
    }

    #[test]
    fn report_walks_every_level_of_a_deep_cause_chain() {
        #[derive(Debug, thiserror::Error)]
        #[error("disk quota exceeded")]
        struct Inner;

        #[derive(Debug, thiserror::Error)]
        #[error("write failed")]
        struct Middle(#[source] Inner);

        // io::Error shows Middle's message and returns Middle's source (Inner),
        // giving the chain: Io -> "write failed" -> "disk quota exceeded".
        let err = Error::Io {
            context: "cannot save task".to_string(),
            source: io::Error::other(Middle(Inner)),
        };
        assert_eq!(
            err.report(),
            "error: cannot save task: write failed: disk quota exceeded"
        );
    }

    #[test]
    fn report_adds_a_hint_line() {
        assert_eq!(
            refused().report(),
            "error: task 4 has 2 open subtasks\nhint: use --force to complete them too"
        );
    }

    #[test]
    fn report_without_cause_or_hint_is_a_single_line() {
        assert_eq!(
            Error::TaskNotFound { id: 7 }.report(),
            "error: task 7 not found"
        );
    }

    #[test]
    fn no_data_dir_says_how_to_choose_a_path() {
        assert_eq!(Error::NoDataDir.exit_code(), 1);
        assert_eq!(
            Error::NoDataDir.report(),
            "error: cannot find a data directory for the database\nhint: use --db or set FERRODO_DB"
        );
    }
}
