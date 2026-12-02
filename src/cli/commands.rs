//! Running a parsed command against the service.
//!
//! Handlers write their message lines to a given output, so tests can run
//! them in-process against a temporary database and a fixed clock.

use std::io::Write;

use super::args::Command;
use super::output;
use crate::error::{Error, Result};
use crate::service::{AddOptions, TaskService};

/// Runs `command`, writing its success messages to `out` unless `quiet`.
///
/// # Errors
///
/// Whatever the service returns, and [`Error::Io`](crate::Error::Io) if
/// `out` cannot be written (a closed pipe is not an error).
pub(crate) fn execute(
    command: Command,
    service: &mut TaskService,
    quiet: bool,
    out: &mut impl Write,
) -> Result<()> {
    let lines = match command {
        Command::Add { text, parent, note } => {
            let options = AddOptions {
                notes: note,
                parent,
            };
            vec![output::added(&service.add(&text.join(" "), options)?)]
        }
        Command::Done { ids, force } => output::completed(&service.complete(&ids, force)?, &ids),
        Command::Reopen { ids } => output::reopened(&service.reopen(&ids)?, &ids),
        Command::Delete { ids, force } => output::deleted(&service.delete(&ids, force)?),
        Command::Undo => vec![output::undid(service.undo()?.as_deref())],
    };
    if quiet {
        return Ok(());
    }
    print(out, &lines)
}

/// Writes the message lines of a command whose change is already saved.
///
/// A closed pipe (`fdo done 4 | head -0`) is not a failure: the reader just
/// stopped listening. Any other write error is reported, saying that the
/// change was saved, so nobody retries it and makes a duplicate.
fn print(out: &mut impl Write, lines: &[String]) -> Result<()> {
    let written = lines
        .iter()
        .try_for_each(|line| writeln!(out, "{line}"))
        .and_then(|()| out.flush());
    match written {
        Err(err) if err.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(source) => Err(Error::Io {
            context: "the change was saved, but its output could not be written".to_string(),
            source,
        }),
        Ok(()) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;
    use crate::cli::args::Cli;
    use crate::service::Settings;
    use crate::service::test_support::*;

    /// Parses `args` (after `fdo`) and runs the command.
    fn run(service: &mut TaskService, args: &[&str]) -> (Result<()>, String) {
        let cli = Cli::try_parse_from(std::iter::once("fdo").chain(args.iter().copied()))
            .unwrap_or_else(|err| panic!("{args:?}: {err}"));
        let mut out = Vec::new();
        let result = execute(cli.command.unwrap(), service, cli.quiet, &mut out);
        (result, String::from_utf8(out).unwrap())
    }

    /// Runs a command that must succeed and returns its output.
    fn ok(service: &mut TaskService, args: &[&str]) -> String {
        let (result, out) = run(service, args);
        result.unwrap_or_else(|err| panic!("{args:?}: {err}"));
        out
    }

    fn parses(args: &[&str]) -> bool {
        Cli::try_parse_from(std::iter::once("fdo").chain(args.iter().copied())).is_ok()
    }

    #[test]
    fn add_prints_the_new_task() {
        let (_tmp, mut s) = service();
        assert_eq!(
            ok(&mut s, &["add", "Fix", "login", "bug", "@work"]),
            "added 1: Fix login bug\n"
        );
    }

    #[test]
    fn add_with_parent_and_note() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "Parent"]);
        assert_eq!(
            ok(&mut s, &["add", "child", "--parent", "1", "--note", "n"]),
            "added 2: child\n"
        );
        let child = by_short_id(&mut s, 2).unwrap();
        let parent = by_short_id(&mut s, 1).unwrap();
        assert_eq!(child.parent, Some(parent.id));
        assert_eq!(child.notes.as_deref(), Some("n"));
    }

    #[test]
    fn words_after_double_dash_are_text() {
        let (_tmp, mut s) = service();
        assert_eq!(
            ok(&mut s, &["add", "--", "-x", "milk"]),
            "added 1: -x milk\n"
        );
        assert!(!parses(&["add", "-x", "milk"]));
        assert!(parses(&["add", "Buy", "milk", "--parent", "1"]));
    }

    #[test]
    fn add_without_text() {
        assert!(!parses(&["add"]));
        let (_tmp, mut s) = service();
        let (result, out) = run(&mut s, &["add", "  "]);
        let err = result.unwrap_err();
        assert_eq!(
            (err.to_string().as_str(), err.exit_code()),
            ("title is empty", 2)
        );
        assert_eq!(out, "");
        assert_eq!(by_short_id(&mut s, 1), None);
    }

    #[test]
    fn quiet_prints_nothing() {
        let (_tmp, mut s) = service();
        assert_eq!(ok(&mut s, &["-q", "add", "x"]), "");
        assert_eq!(ok(&mut s, &["add", "y", "--quiet"]), "");
        assert!(by_short_id(&mut s, 2).is_some());
    }

    #[test]
    fn undo_prints_what_it_undid() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "x"]);
        assert_eq!(ok(&mut s, &["undo"]), "undid: add 1\n");
        assert_eq!(ok(&mut s, &["undo"]), "nothing to undo\n");
    }

    // ---- done, reopen, delete --------------------------------------------

    /// Task 1 with subtasks 2 and 3.
    fn family(service: &mut TaskService) {
        ok(service, &["add", "Parent"]);
        ok(service, &["add", "a", "--parent", "1"]);
        ok(service, &["add", "b", "--parent", "1"]);
    }

    #[test]
    fn done_one() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a"]);
        assert_eq!(ok(&mut s, &["done", "1"]), "completed 1\n");
    }

    #[test]
    fn done_several_in_order() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a"]);
        ok(&mut s, &["add", "b"]);
        assert_eq!(
            ok(&mut s, &["done", "2", "1"]),
            "completed 2\ncompleted 1\n"
        );
    }

    #[test]
    fn done_already() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a"]);
        ok(&mut s, &["add", "b"]);
        ok(&mut s, &["done", "1"]);
        assert_eq!(
            ok(&mut s, &["done", "2", "1"]),
            "completed 2\n1 was already done\n"
        );
    }

    #[test]
    fn done_forced() {
        let (_tmp, mut s) = service();
        family(&mut s);
        assert_eq!(
            ok(&mut s, &["done", "1", "--force"]),
            "completed 1 (with subtasks 2 3)\n"
        );
    }

    #[test]
    fn done_refused() {
        let (_tmp, mut s) = service();
        family(&mut s);
        let (result, out) = run(&mut s, &["done", "1"]);
        let err = result.unwrap_err();
        assert_eq!(err.to_string(), "task 1 has 2 open subtasks");
        assert_eq!(err.hint(), Some("use --force to complete them too"));
        assert_eq!(err.exit_code(), 4);
        assert_eq!(out, "");
        assert!(!by_short_id(&mut s, 1).unwrap().status.is_done());
    }

    #[test]
    fn done_recurring() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "Standup", "every:week", "due:today"]);
        assert_eq!(
            ok(&mut s, &["done", "1"]),
            "completed 1; next: 2 due 2026-10-16\n"
        );
    }

    #[test]
    fn done_series_ended() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a", "every:year", "due:9999-06-01"]);
        assert_eq!(
            ok(&mut s, &["done", "1"]),
            "completed 1; no later date in its series\n"
        );
    }

    #[test]
    fn done_auto_parent() {
        let settings = Settings {
            auto_complete_parent: true,
            ..Settings::default()
        };
        let (_tmp, mut s) = service_with(settings);
        ok(&mut s, &["add", "Parent", "every:week", "due:today"]);
        ok(&mut s, &["add", "a", "--parent", "1"]);
        assert_eq!(
            ok(&mut s, &["done", "2"]),
            "completed 2\ncompleted 1 (its last subtask is done); next: 3 due 2026-10-16\n"
        );
    }

    #[test]
    fn reopen_lines() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a"]);
        ok(&mut s, &["done", "1"]);
        assert_eq!(ok(&mut s, &["reopen", "1"]), "reopened 1\n");
        assert_eq!(ok(&mut s, &["reopen", "1"]), "1 was already open\n");

        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "Parent"]);
        ok(&mut s, &["add", "a", "--parent", "1"]);
        ok(&mut s, &["done", "1", "--force"]);
        assert_eq!(
            ok(&mut s, &["reopen", "2"]),
            "reopened 2\nreopened 1 (parent of 2)\n"
        );
    }

    #[test]
    fn delete_lines() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a"]);
        ok(&mut s, &["add", "b"]);
        assert_eq!(ok(&mut s, &["delete", "1"]), "deleted 1\n");
        assert_eq!(ok(&mut s, &["rm", "2"]), "deleted 2\n");

        let (_tmp, mut s) = service();
        family(&mut s);
        assert_eq!(
            ok(&mut s, &["delete", "1", "--force"]),
            "deleted 1 (with subtasks 2 3)\n"
        );
    }

    #[test]
    fn an_unknown_id_changes_nothing() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a"]);
        let (result, out) = run(&mut s, &["done", "1", "99"]);
        let err = result.unwrap_err();
        assert_eq!(
            (err.to_string().as_str(), err.exit_code()),
            ("task 99 not found", 3)
        );
        assert_eq!(out, "");
        assert!(!by_short_id(&mut s, 1).unwrap().status.is_done());
    }

    #[test]
    fn ids_are_required() {
        for command in ["done", "reopen", "delete"] {
            assert!(!parses(&[command]), "{command}");
        }
    }

    // ---- output that cannot be written -------------------------------------

    /// A writer that always fails with `kind`.
    struct Failing(std::io::ErrorKind);

    impl Write for Failing {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(self.0.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Err(self.0.into())
        }
    }

    fn run_into(service: &mut TaskService, args: &[&str], out: &mut impl Write) -> Result<()> {
        let cli = Cli::try_parse_from(std::iter::once("fdo").chain(args.iter().copied())).unwrap();
        execute(cli.command.unwrap(), service, cli.quiet, out)
    }

    #[test]
    fn a_closed_pipe_is_not_an_error() {
        // `fdo add x | head -c0`: the task is added and that is a success.
        let (_tmp, mut s) = service();
        let mut out = Failing(std::io::ErrorKind::BrokenPipe);
        run_into(&mut s, &["add", "x"], &mut out).unwrap();
        assert!(by_short_id(&mut s, 1).is_some());
    }

    #[test]
    fn other_write_errors_say_the_change_was_saved() {
        // `fdo add x > /dev/full`: still an error, but not "nothing happened".
        let (_tmp, mut s) = service();
        let mut out = Failing(std::io::ErrorKind::StorageFull);
        let err = run_into(&mut s, &["add", "x"], &mut out).unwrap_err();
        assert_eq!(err.exit_code(), 1);
        assert!(
            err.report()
                .starts_with("error: the change was saved, but its output could not be written: "),
            "{}",
            err.report()
        );
        assert!(by_short_id(&mut s, 1).is_some());
    }
}
