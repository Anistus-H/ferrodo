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
/// `out` cannot be written.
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
        Command::Undo => vec![output::undid(service.undo()?.as_deref())],
    };
    if quiet {
        return Ok(());
    }
    for line in lines {
        writeln!(out, "{line}").map_err(|source| Error::Io {
            context: "cannot write the output".to_string(),
            source,
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;
    use crate::cli::args::Cli;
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
}
