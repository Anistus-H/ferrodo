//! Running a parsed command against the service.
//!
//! Handlers write their message lines to a given output, so tests can run
//! them in-process against a temporary database and a fixed clock.

use std::io::Write;
use std::path::Path;

use jiff::tz::TimeZone;

use super::args::{Command, NameAction, ViewArg};
use super::editor::{Draft, NoteEditor};
use super::files::through_links;
use super::format;
use super::output::{self, Layout};
use super::style;
use crate::error::{Error, Result};
use crate::exchange::{ProjectJson, TagJson, TaskJson, read_export};
use crate::model::ShortId;
use crate::parse::{Change, parse_edit, parse_quick_add, parse_title};
use crate::service::{AddOptions, EditOptions, ImportMode, TaskService, View};

/// How output is printed: from the flags and the terminal.
#[derive(Debug, Clone)]
pub(crate) struct Output {
    /// `-q`: no success messages.
    pub quiet: bool,
    /// ANSI colors.
    pub color: bool,
    /// The terminal width to fit, or `None` when not printing to a terminal
    /// (nothing is cut then).
    pub width: Option<usize>,
    /// The timezone times are shown in.
    pub tz: TimeZone,
    /// The strftime format dates are shown in (`ui.date_format`).
    pub date_format: String,
}

/// Runs `command`. Listings go to `out`; success messages go to `out`
/// unless `quiet`; `no tasks` and similar notes go to `err` unless `quiet`.
///
/// # Errors
///
/// Whatever the service returns, and [`Error::Io`](crate::Error::Io) if
/// `out` cannot be written (a closed pipe is not an error).
#[expect(
    clippy::too_many_lines,
    reason = "a dispatcher with one arm per command reads best whole"
)]
pub(crate) fn execute(
    command: Command,
    service: &mut TaskService,
    output: &Output,
    editor: &dyn NoteEditor,
    out: &mut impl Write,
    err: &mut impl Write,
) -> Result<()> {
    let lines = match command {
        Command::List { filter, view, json } => {
            return list(service, ("list", view), &filter, json, output, out, err);
        }
        Command::Today { filter, json } => {
            return list(
                service,
                ("today", ViewArg::Today),
                &filter,
                json,
                output,
                out,
                err,
            );
        }
        Command::Upcoming { filter, json } => {
            let which = ("upcoming", ViewArg::Upcoming);
            return list(service, which, &filter, json, output, out, err);
        }
        Command::Inbox { filter, json } => {
            return list(
                service,
                ("inbox", ViewArg::Inbox),
                &filter,
                json,
                output,
                out,
                err,
            );
        }
        Command::Add {
            text,
            parent,
            note,
            edit_note,
        } => {
            let options = AddOptions {
                notes: note,
                parent,
            };
            vec![add(
                service,
                &text.join(" "),
                options,
                edit_note,
                editor,
                err,
            )?]
        }
        Command::Note { id } => vec![edit(service, EditRequest::notes(id), editor, err)?],
        Command::Edit {
            id,
            modifiers,
            title,
            note,
            edit_note,
            parent,
            no_parent,
        } => {
            let request = EditRequest {
                id,
                modifiers,
                title,
                note,
                edit_note,
                parent: parent.map_or_else(
                    || {
                        if no_parent {
                            Change::Clear
                        } else {
                            Change::Keep
                        }
                    },
                    Change::Set,
                ),
            };
            vec![edit(service, request, editor, err)?]
        }
        Command::Done { ids, force } => output::completed(&service.complete(&ids, force)?, &ids),
        Command::Reopen { ids } => output::reopened(&service.reopen(&ids)?, &ids),
        Command::Delete { ids, force } => output::deleted(&service.delete(&ids, force)?),
        Command::Show { id, json } => {
            let detail = service.show(id)?;
            if json {
                return print_json(out, &TaskJson::new(&detail.task, false, &detail.subtasks));
            }
            let lines = output::detail(&detail, service.today(), output);
            return print(out, &lines, "cannot write the output");
        }
        Command::Projects { json } => return projects(service, json, output, out, err),
        Command::Tags { json } => return tags(service, json, output, out, err),
        Command::Project {
            action: NameAction::Rename { old, new },
        } => vec![rename(service, Renamed::Project, &old, &new)?],
        Command::Tag {
            action: NameAction::Rename { old, new },
        } => vec![rename(service, Renamed::Tag, &old, &new)?],
        Command::Undo => vec![output::undid(service.undo()?.as_deref())],
        Command::Export {
            output: file,
            include_deleted,
        } => return export(service, file.as_deref(), include_deleted, output, out),
        Command::Import { file, replace, yes } => {
            return import(service, &file, replace, yes, output, out);
        }
        Command::Config { .. } | Command::Completions { .. } | Command::Man | Command::Tui => {
            unreachable!("handled before commands run")
        }
    };
    if output.quiet {
        return Ok(());
    }
    let lines: Vec<String> = lines
        .iter()
        .map(|line| style::verb(line, output.color))
        .collect();
    print(out, &lines, SAVED)
}

/// What `fdo project rename` / `fdo tag rename` renames.
#[derive(Clone, Copy)]
enum Renamed {
    Project,
    Tag,
}

/// `fdo project rename` and `fdo tag rename`; a leading `@` / `+` is
/// dropped from both names.
fn rename(service: &mut TaskService, kind: Renamed, old: &str, new: &str) -> Result<String> {
    Ok(match kind {
        Renamed::Project => {
            let report = service.rename_project(sigil(old, '@'), sigil(new, '@'))?;
            output::renamed("project", &report)
        }
        Renamed::Tag => {
            let report = service.rename_tag(sigil(old, '+'), sigil(new, '+'))?;
            output::renamed("tag", &report)
        }
    })
}

/// `fdo list` and its shortcuts: a table, or JSON with `json`.
/// `which` is the command typed (`list`, `today`, …) and its view; a
/// `--help` among the filter words shows that command's help.
fn list(
    service: &mut TaskService,
    which: (&'static str, ViewArg),
    filter: &[String],
    json: bool,
    output: &Output,
    out: &mut impl Write,
    err: &mut impl Write,
) -> Result<()> {
    let (command, view) = which;
    if filter.iter().any(|word| word == "--help") {
        return print(out, &[command_help(command)], "cannot write the output");
    }
    let (view, layout) = match view {
        ViewArg::Today => (View::Today, Layout::Due),
        ViewArg::Upcoming => (View::Upcoming, Layout::Upcoming),
        ViewArg::Inbox => (View::Inbox, Layout::Due),
        ViewArg::All => (View::All, Layout::Due),
        ViewArg::Done => (View::Done, Layout::Done),
    };
    let example = match command {
        "today" => "e.g. fdo today --json @work -old",
        "upcoming" => "e.g. fdo upcoming --json @work -old",
        "inbox" => "e.g. fdo inbox --json @work -old",
        _ => "e.g. fdo list --view done @work -old",
    };
    options_first(filter, "options go before the filter words", example)?;
    if json {
        // Scripts get the same data whatever the display settings.
        let rows = service.view_every_subtask(&view, &filter.join(" "))?;
        let tasks: Vec<TaskJson> = rows
            .iter()
            .map(|row| TaskJson::new(&row.task, row.context, &row.subtasks))
            .collect();
        return print_json(out, &tasks);
    }
    let rows = service.view(&view, &filter.join(" "))?;
    let lines = output::listing(&rows, layout, service.today(), output);
    if lines.is_empty() {
        note(err, output, "no tasks");
        return Ok(());
    }
    print(out, &lines, "cannot write the output")
}

/// `name` without one leading `sigil` (`@work` → `work`): people type
/// project and tag names the way they write them in tasks.
fn sigil(name: &str, sigil: char) -> &str {
    name.strip_prefix(sigil).unwrap_or(name)
}

/// The help of `fdo <command>`, exactly as `fdo <command> --help` prints it
/// (clap renders it), for a `--help` clap passed through among filter words
/// or changes.
fn command_help(command: &str) -> String {
    use clap::CommandFactory;
    let help = super::args::Cli::command()
        .try_get_matches_from(["fdo", command, "--help"])
        .map_or_else(|err| err.render().to_string(), |_| String::new());
    help.trim_end().to_string()
}

/// Refuses `words` that look like options (`--title`).
///
/// clap hands every argument after the first free word (filter words, edit
/// modifiers) to those words, so an option written after them arrives here
/// instead of being applied.
fn options_first(words: &[String], reason: &str, example: &'static str) -> Result<()> {
    if words.iter().any(|word| word.starts_with("--")) {
        return Err(Error::NotAllowed {
            reason: reason.to_string(),
            hint: Some(example),
        });
    }
    Ok(())
}

/// `fdo add`, with the notes from the editor when asked (`--edit-note`
/// replaces `options.notes`). A failed editor adds nothing.
fn add(
    service: &mut TaskService,
    text: &str,
    mut options: AddOptions,
    edit_note: bool,
    editor: &dyn NoteEditor,
    err: &mut impl Write,
) -> Result<String> {
    let draft = if edit_note {
        // Fail before the editor opens on what would fail after it: a typo
        // in the task text, or an unknown parent.
        parse_quick_add(text, service.today())?;
        if let Some(parent) = options.parent {
            service.show(parent)?;
        }
        editor.edit("", "new")?
    } else {
        None
    };
    if let Some(draft) = &draft {
        options.notes = Some(draft.text.clone());
    }
    let added = keep_on_error(service.add(text, options), draft, err)?;
    Ok(output::added(&added))
}

/// What `fdo edit` (or `fdo note`) was asked to do.
struct EditRequest {
    id: ShortId,
    modifiers: Vec<String>,
    title: Option<String>,
    note: Option<String>,
    edit_note: bool,
    parent: Change<ShortId>,
}

impl EditRequest {
    /// `fdo note`: only the notes, in the editor.
    fn notes(id: ShortId) -> Self {
        Self {
            id,
            modifiers: Vec::new(),
            title: None,
            note: None,
            edit_note: true,
            parent: Change::Keep,
        }
    }
}

/// `fdo edit` and `fdo note`: one service edit, with the notes from the
/// editor when asked. A failed editor changes nothing.
fn edit(
    service: &mut TaskService,
    request: EditRequest,
    editor: &dyn NoteEditor,
    err: &mut impl Write,
) -> Result<String> {
    let EditRequest {
        id,
        modifiers,
        title,
        note,
        edit_note,
        parent,
    } = request;
    if modifiers.iter().any(|word| word == "--help") {
        return Ok(command_help("edit"));
    }
    options_first(
        &modifiers,
        "options go before the changes",
        "e.g. fdo edit 12 --title \"New name\" -old",
    )?;
    let nothing = modifiers.is_empty()
        && title.is_none()
        && note.is_none()
        && !edit_note
        && parent == Change::Keep;
    if nothing {
        return Err(Error::NotAllowed {
            reason: "nothing to change".to_string(),
            hint: Some("e.g. fdo edit 12 p:h due:fri, or --title, --note, --edit-note"),
        });
    }
    let modifiers = modifiers.join(" ");
    let draft = if edit_note {
        // Fail before the editor opens on what would fail after it: a typo
        // in the changes or the title, an unknown task or parent.
        parse_edit(&modifiers, service.today())?;
        title.as_deref().map(parse_title).transpose()?;
        let current = service.show(id)?.task.notes.unwrap_or_default();
        if let Change::Set(parent) = parent {
            service.show(parent)?;
        }
        editor.edit(&current, &id.to_string())?
    } else {
        None
    };
    let options = EditOptions {
        title,
        notes: draft.as_ref().map(|d| d.text.clone()).or(note),
        parent,
    };
    let report = keep_on_error(service.edit(id, &modifiers, options), draft, err)?;
    Ok(output::edited(&report))
}

/// `result`, but when it failed after the user wrote notes in the editor,
/// keeps the notes file and says where it is (even with `-q`), so the text
/// isn't lost. Otherwise the file is deleted.
fn keep_on_error<T>(result: Result<T>, draft: Option<Draft>, err: &mut impl Write) -> Result<T> {
    if result.is_err()
        && let Some(path) = draft.and_then(Draft::keep)
    {
        let _ = writeln!(err, "your notes are saved in {}", path.display());
    }
    result
}

/// `fdo projects`: names and counts, or JSON with `json`.
fn projects(
    service: &mut TaskService,
    json: bool,
    output: &Output,
    out: &mut impl Write,
    err: &mut impl Write,
) -> Result<()> {
    let projects = service.projects()?;
    if json {
        let projects: Vec<ProjectJson> = projects
            .iter()
            .map(|(project, n)| ProjectJson::new(project, *n))
            .collect();
        return print_json(out, &projects);
    }
    let names = projects
        .iter()
        .map(|(project, n)| (project.name.as_str().to_string(), *n));
    counts(&output::counted(names), "no projects", output, out, err)
}

/// `fdo tags`: `+name` and counts, or JSON with `json`.
fn tags(
    service: &mut TaskService,
    json: bool,
    output: &Output,
    out: &mut impl Write,
    err: &mut impl Write,
) -> Result<()> {
    let tags = service.tags()?;
    if json {
        let tags: Vec<TagJson> = tags.iter().map(|(tag, n)| TagJson::new(tag, *n)).collect();
        return print_json(out, &tags);
    }
    let names = tags
        .iter()
        .map(|(name, n)| (format!("+{}", name.as_str()), *n));
    counts(&output::counted(names), "no tags", output, out, err)
}

/// Prints a name/count listing, or `empty` on `err` when there is none.
fn counts(
    lines: &[String],
    empty: &str,
    output: &Output,
    out: &mut impl Write,
    err: &mut impl Write,
) -> Result<()> {
    if lines.is_empty() {
        note(err, output, empty);
        return Ok(());
    }
    print(out, lines, "cannot write the output")
}

/// A note for the user on `err` (`no tasks`), unless `quiet`. A failure to
/// write it is ignored: there is nowhere left to report it.
fn note(err: &mut impl Write, output: &Output, text: &str) {
    if !output.quiet {
        let _ = writeln!(err, "{text}");
    }
}

/// The error context for output lost after a change was saved.
const SAVED: &str = "the change was saved, but its output could not be written";

/// Writes `lines` to `out`.
///
/// A closed pipe (`fdo list | head -3`) is not a failure: the reader just
/// stopped listening. Any other write error is reported with `context`;
/// after a change, that says the change was saved, so nobody retries it and
/// makes a duplicate.
pub(super) fn print(out: &mut impl Write, lines: &[String], context: &str) -> Result<()> {
    let written = lines
        .iter()
        .try_for_each(|line| writeln!(out, "{line}"))
        .and_then(|()| out.flush());
    match written {
        Err(err) if err.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(source) => Err(Error::Io {
            context: context.to_string(),
            source,
        }),
        Ok(()) => Ok(()),
    }
}

/// `fdo export`: the JSON on `out`, or written to `file` with a message.
fn export(
    service: &mut TaskService,
    file: Option<&Path>,
    include_deleted: bool,
    output: &Output,
    out: &mut impl Write,
) -> Result<()> {
    let export = service.export(include_deleted)?;
    let Some(file) = file else {
        return print_json(out, &export);
    };
    write_file(file, &json_text(&export)?)?;
    if output.quiet {
        return Ok(());
    }
    print(
        out,
        &[output::exported(&export, file)],
        "cannot write the output",
    )
}

/// `fdo import`: reads `file` (`-` for stdin), imports it, prints the counts.
/// `--replace` without `--yes` is refused before anything is read.
fn import(
    service: &mut TaskService,
    file: &str,
    replace: bool,
    yes: bool,
    output: &Output,
    out: &mut impl Write,
) -> Result<()> {
    if replace && !yes {
        return Err(Error::Refused {
            reason: "--replace deletes every task that isn't in the file".to_string(),
            hint: "add --yes to go ahead",
        });
    }
    let (name, bytes) = if file == "-" {
        let mut bytes = Vec::new();
        let read = std::io::Read::read_to_end(&mut std::io::stdin(), &mut bytes);
        ("stdin", read.map(|_| bytes))
    } else {
        (file, std::fs::read(file))
    };
    let bytes = bytes.map_err(|source| Error::Io {
        context: format!("cannot read {name}"),
        source,
    })?;
    let text = String::from_utf8(bytes).map_err(|_| Error::Import {
        file: name.to_string(),
        problems: vec![".: not UTF-8 text".to_string()],
        hint: "nothing was imported",
    })?;
    let export = read_export(&text).map_err(|(problem, hint)| Error::Import {
        file: name.to_string(),
        problems: vec![problem],
        hint,
    })?;
    let mode = if replace {
        ImportMode::Replace
    } else {
        ImportMode::Merge
    };
    let report = service.import(&export, mode, name)?;
    if output.quiet {
        return Ok(());
    }
    print(out, &[output::imported(&report, mode)], SAVED)
}

/// Writes `value` as pretty-printed JSON and a newline, like [`print`].
fn print_json(out: &mut impl Write, value: &impl serde::Serialize) -> Result<()> {
    print(out, &[json_text(value)?], "cannot write the output")
}

/// `value` as pretty-printed JSON.
///
/// Control and invisible formatting characters that serde leaves raw (DEL,
/// C1 controls, bidi overrides, zero-width characters) are written as
/// `\uXXXX`, as `show` escapes them: the JSON still parses back to the exact
/// stored text, but can't move the cursor or reorder a terminal line. They
/// are all in the Basic Multilingual Plane and can only occur inside strings,
/// and serde already escapes newline and tab there, so a raw newline is
/// layout.
fn json_text(value: &impl serde::Serialize) -> Result<String> {
    let text = serde_json::to_string_pretty(value).map_err(|e| Error::Io {
        context: "cannot write the output".to_string(),
        source: std::io::Error::other(e),
    })?;
    Ok(text
        .chars()
        .map(|c| {
            if format::is_hidden(c) {
                format!("\\u{:04x}", u32::from(c))
            } else {
                c.to_string()
            }
        })
        .collect())
}

/// Writes `text` and a newline to `file`, replacing it: through a temporary
/// file (only the user can read it) in the same directory, synced and then
/// renamed, so a crash never leaves half a backup. When `file` is a symlink
/// (a backup kept in a synced folder), the file it points to is written and
/// the link kept.
fn write_file(file: &Path, text: &str) -> Result<()> {
    let target = through_links(file);
    let dir = target
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let io = |source| Error::Io {
        context: format!("cannot write {}", file.display()),
        source,
    };
    let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(io)?;
    writeln!(temp, "{text}")
        .and_then(|()| temp.as_file().sync_all())
        .map_err(io)?;
    temp.persist(&target).map_err(|err| io(err.error))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;
    use crate::cli::args::Cli;
    use crate::cli::editor::{Draft, NoteEditor};
    use crate::cli::format;
    use crate::service::Settings;
    use crate::service::test_support::*;

    /// Parses `args` (after `fdo`) and runs the command, printing as to a
    /// pipe (no width) without color, in UTC. Returns stdout and stderr.
    fn run_full(
        service: &mut TaskService,
        args: &[&str],
        color: bool,
        width: Option<usize>,
    ) -> (Result<()>, String, String) {
        run_with(service, args, color, width, &NoEditor, "%b %d")
    }

    /// [`run_full`] with this editor and date format.
    fn run_with(
        service: &mut TaskService,
        args: &[&str],
        color: bool,
        width: Option<usize>,
        editor: &dyn NoteEditor,
        date_format: &str,
    ) -> (Result<()>, String, String) {
        let cli = Cli::try_parse_from(std::iter::once("fdo").chain(args.iter().copied()))
            .unwrap_or_else(|err| panic!("{args:?}: {err}"));
        let output = Output {
            quiet: cli.quiet,
            color,
            width,
            tz: jiff::tz::TimeZone::UTC,
            date_format: date_format.to_string(),
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let result = execute(
            cli.command.unwrap(),
            service,
            &output,
            editor,
            &mut out,
            &mut err,
        );
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (result, text(out), text(err))
    }

    /// An editor for commands that must not open one.
    struct NoEditor;

    impl NoteEditor for NoEditor {
        fn edit(&self, _: &str, _: &str) -> Result<Option<Draft>> {
            panic!("no editor expected")
        }
    }

    /// What [`FakeEditor`] does.
    #[derive(Clone, Copy)]
    enum Reply {
        Unchanged,
        Text(&'static str),
        Fail,
    }

    /// A test editor: replies as told and records `(initial, name)` per call.
    struct FakeEditor {
        reply: Reply,
        calls: std::cell::RefCell<Vec<(String, String)>>,
    }

    impl FakeEditor {
        fn new(reply: Reply) -> Self {
            Self {
                reply,
                calls: std::cell::RefCell::default(),
            }
        }

        fn calls(&self) -> Vec<(String, String)> {
            self.calls.borrow().clone()
        }
    }

    impl NoteEditor for FakeEditor {
        fn edit(&self, initial: &str, name: &str) -> Result<Option<Draft>> {
            self.calls
                .borrow_mut()
                .push((initial.to_string(), name.to_string()));
            match self.reply {
                Reply::Unchanged => Ok(None),
                Reply::Text(text) => Ok(Some(Draft::new(text))),
                Reply::Fail => Err(Error::Editor {
                    reason: "the editor exited with an error; nothing was changed".to_string(),
                    hint: None,
                }),
            }
        }
    }

    /// Runs `args` with `editor`; returns the result and stdout.
    fn with_editor(
        service: &mut TaskService,
        args: &[&str],
        editor: &FakeEditor,
    ) -> (Result<()>, String) {
        let (result, out, _) = run_with(service, args, false, None, editor, "%b %d");
        (result, out)
    }

    /// [`run_full`] without color or width, stdout only.
    fn run(service: &mut TaskService, args: &[&str]) -> (Result<()>, String) {
        let (result, out, _) = run_full(service, args, false, None);
        (result, out)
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
    fn import_messages() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.json");
        let file = file.to_str().unwrap();
        let (_a, mut a) = service();
        ok(&mut a, &["add", "one", "@work"]);
        ok(&mut a, &["add", "two"]);
        ok(&mut a, &["-q", "export", "-o", file]);
        let (_b, mut b) = service();
        assert_eq!(
            ok(&mut b, &["import", file]),
            "imported: 2 added, 0 updated, 0 unchanged\n"
        );
        ok(&mut b, &["add", "extra"]);
        assert_eq!(
            ok(&mut b, &["import", file, "--replace", "--yes"]),
            "imported: 0 added, 0 updated, 2 unchanged, 1 deleted\n"
        );
        assert_eq!(ok(&mut b, &["-q", "import", file]), "");
    }

    #[test]
    fn replace_needs_yes() {
        let (_tmp, mut s) = service();
        // Refused before the file is even read.
        let (result, out) = run(&mut s, &["import", "/nonexistent/a.json", "--replace"]);
        let err = result.unwrap_err();
        assert_eq!(err.exit_code(), 4);
        assert_eq!(
            err.report(),
            "error: --replace deletes every task that isn't in the file\nhint: add --yes to go ahead"
        );
        assert_eq!(out, "");
        assert!(!parses(&["import", "a.json", "--yes"]));
    }

    #[test]
    fn help_after_filter_words() {
        let (_tmp, mut s) = service();
        for (args, usage) in [
            (&["list", "@work", "--help"][..], "Usage: fdo list"),
            (&["today", "x", "--help"], "Usage: fdo today"),
            (&["inbox", "--json", "x", "--help"], "Usage: fdo inbox"),
            (&["edit", "1", "p:h", "--help"], "Usage: fdo edit"),
        ] {
            let out = ok(&mut s, args);
            assert!(out.contains(usage), "{args:?}: {out}");
        }
    }

    #[test]
    fn help_after_words_matches_plain_help() {
        use clap::CommandFactory;
        for command in ["list", "today", "upcoming", "inbox", "edit"] {
            let plain = Cli::command()
                .try_get_matches_from(["fdo", command, "--help"])
                .unwrap_err()
                .render()
                .to_string();
            assert_eq!(command_help(command), plain.trim_end(), "{command}");
        }
    }

    #[test]
    fn dash_h_after_words_is_a_filter() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a", "+h"]);
        ok(&mut s, &["add", "b"]);
        // After a filter word, -h means "lacks tag h" (first, it's clap's
        // help flag).
        let out = ok(&mut s, &["list", "b", "-h"]);
        assert!(!out.contains("Usage"), "{out}");
        assert!(out.contains(" b"), "{out}");
        assert_eq!(ok(&mut s, &["list", "a", "-h"]), "");
    }

    #[test]
    fn options_first_hint_names_the_command() {
        let (_tmp, mut s) = service();
        for (command, hint) in [
            ("list", "e.g. fdo list --view done @work -old"),
            ("today", "e.g. fdo today --json @work -old"),
            ("upcoming", "e.g. fdo upcoming --json @work -old"),
            ("inbox", "e.g. fdo inbox --json @work -old"),
        ] {
            let (result, _) = run(&mut s, &[command, "@work", "--json"]);
            let err = result.unwrap_err();
            assert_eq!(err.hint(), Some(hint), "{command}");
        }
    }

    #[test]
    fn help_texts_mention_the_config_editor() {
        use clap::CommandFactory;
        let mut cli = Cli::command();
        cli.build();
        for name in ["add", "edit"] {
            let help = cli
                .find_subcommand_mut(name)
                .unwrap()
                .render_long_help()
                .to_string();
            assert!(
                help.contains("(general.editor, $VISUAL or $EDITOR)"),
                "{name}: {help}"
            );
        }
        let root = cli.render_long_help().to_string();
        assert!(
            root.contains("Don't print success messages or notes"),
            "{root}"
        );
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
    fn date_format_applies() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a", "due:2026-10-19"]);
        for args in [&["list"][..], &["upcoming"], &["show", "1"]] {
            let (result, out, _) = run_with(&mut s, args, false, None, &NoEditor, "%d/%m");
            result.unwrap();
            assert!(out.contains("19/10"), "{args:?}: {out}");
            assert!(!out.contains("Oct 19"), "{args:?}: {out}");
        }
        // JSON dates stay ISO.
        let (_, out, _) = run_with(&mut s, &["list", "--json"], false, None, &NoEditor, "%d/%m");
        assert!(out.contains("\"due\": \"2026-10-19\""), "{out}");
    }

    #[test]
    fn weekday_formats_are_not_doubled() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a", "due:2026-10-19"]);
        let (result, out, _) = run_with(&mut s, &["upcoming"], false, None, &NoEditor, "%a %d %b");
        result.unwrap();
        assert!(out.contains("Mon 19 Oct"), "{out}");
        assert!(!out.contains("Mon Mon"), "{out}");
    }

    #[test]
    fn json_lists_done_subtasks_anyway() {
        let settings = Settings {
            show_done_subtasks: false,
            ..Settings::default()
        };
        let (_tmp, mut s) = service_with(settings);
        ok(&mut s, &["add", "parent"]);
        ok(&mut s, &["add", "still open", "--parent", "1"]);
        ok(&mut s, &["add", "finished", "--parent", "1"]);
        ok(&mut s, &["done", "3"]);
        let table = ok(&mut s, &["list"]);
        assert!(table.contains("still open"), "{table}");
        assert!(!table.contains("finished"), "{table}");
        let json = ok(&mut s, &["list", "--json"]);
        assert!(json.contains("\"title\": \"finished\""), "{json}");
        assert!(json.contains("\"title\": \"still open\""), "{json}");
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
        let output = Output {
            quiet: cli.quiet,
            color: false,
            width: None,
            tz: jiff::tz::TimeZone::UTC,
            date_format: "%b %d".to_string(),
        };
        execute(
            cli.command.unwrap(),
            service,
            &output,
            &NoEditor,
            out,
            &mut Vec::new(),
        )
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

    // ---- listings ---------------------------------------------------------

    /// stdout and stderr of a listing, piped (no width), no color.
    fn listed(service: &mut TaskService, args: &[&str]) -> (String, String) {
        let (result, out, err) = run_full(service, args, false, None);
        result.unwrap_or_else(|e| panic!("{args:?}: {e}"));
        (out, err)
    }

    /// The spec's example, more or less: priorities, due words, subtasks.
    fn work_week(s: &mut TaskService) {
        ok(
            s,
            &["add", "Fix login bug @work +backend p:h due:2026-10-04"],
        );
        ok(s, &["add", "Write tests @work due:today"]);
        ok(s, &["add", "unit", "--parent", "2"]);
        ok(s, &["add", "integration due:2026-10-15", "--parent", "2"]);
        ok(s, &["done", "3"]);
        ok(s, &["add", "Buy milk"]);
    }

    #[test]
    fn list_all() {
        let (_tmp, mut s) = service();
        work_week(&mut s);
        let (out, err) = listed(&mut s, &["list"]);
        insta::assert_snapshot!(out);
        assert_eq!(err, "");
    }

    #[test]
    fn list_cuts_titles_to_the_width() {
        let (_tmp, mut s) = service();
        work_week(&mut s);
        ok(
            &mut s,
            &[
                "add",
                "A very long title that will not fit in forty columns",
            ],
        );
        let (result, out, _) = run_full(&mut s, &["list"], false, Some(50));
        result.unwrap();
        assert!(out.lines().all(|l| format::width(l) <= 50), "{out}");
        insta::assert_snapshot!(out);
    }

    #[test]
    fn context_rows() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "Plan trip @home"]);
        ok(
            &mut s,
            &["add", "book flights due:2026-10-20", "--parent", "1"],
        );
        ok(&mut s, &["add", "pack", "--parent", "1"]);
        let (out, _) = listed(&mut s, &["upcoming"]);
        insta::assert_snapshot!(out);
        assert!(out.contains("(Plan trip) (0/2)"), "{out}");
    }

    #[test]
    fn upcoming_groups() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "Call dentist @home p:m due:2026-10-10"]);
        ok(&mut s, &["add", "Weekly report @work due:2026-10-12"]);
        ok(&mut s, &["add", "Gym due:2026-10-12"]);
        ok(&mut s, &["add", "Renew passport due:2027-01-05"]);
        ok(&mut s, &["add", "Today's thing due:today"]);
        let (out, _) = listed(&mut s, &["upcoming"]);
        insta::assert_snapshot!(out);
        assert!(!out.contains("DUE"), "{out}");
        for heading in ["Sat Oct 10 (tomorrow)", "Mon Oct 12", "Tue Jan 05 2027"] {
            assert!(out.lines().any(|l| l == heading), "{heading}: {out}");
        }
    }

    #[test]
    fn done_view() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "Standup"]);
        ok(&mut s, &["add", "Fix login bug p:h"]);
        ok(&mut s, &["done", "1", "2"]);
        let mut older = by_short_id(&mut s, 2).unwrap();
        older.status = crate::model::Status::Done {
            completed_at: ts("2026-10-08T09:00:00Z"),
        };
        save(&mut s, &older);
        let (out, _) = listed(&mut s, &["list", "--view", "done"]);
        insta::assert_snapshot!(out);
        assert!(out.starts_with(" ID  PRI  DONE"), "{out}");
    }

    #[test]
    fn is_all_marks_done_tasks() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a"]);
        ok(&mut s, &["add", "b"]);
        ok(&mut s, &["done", "2"]);
        let (out, _) = listed(&mut s, &["list", "is:all"]);
        assert!(out.contains("[x] b"), "{out}");
        assert!(!out.contains("[x] a"), "{out}");
        let (done, _) = listed(&mut s, &["list", "--view", "done"]);
        assert!(!done.contains("[x]"), "{done}");
    }

    #[test]
    fn empty_columns_are_left_out() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a due:today"]);
        let (out, _) = listed(&mut s, &["list"]);
        assert_eq!(out.lines().next(), Some(" ID  PRI  DUE    TITLE"));
    }

    #[test]
    fn an_empty_view_says_no_tasks() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a due:2026-10-20"]);
        for args in [&["list", "@nope"][..], &["upcoming", "@nope"], &["today"]] {
            assert_eq!(
                listed(&mut s, args),
                (String::new(), "no tasks\n".to_string())
            );
        }
        assert_eq!(
            listed(&mut s, &["-q", "list", "@nope"]),
            (String::new(), String::new())
        );
    }

    /// `work_week` plus a project-less parent whose subtask is due today.
    fn work_week_and_trip(s: &mut TaskService) {
        work_week(s);
        ok(s, &["add", "Plan trip"]);
        ok(s, &["add", "book flights due:today", "--parent", "6"]);
    }

    #[test]
    fn summary_counts_tasks_due_today_and_overdue() {
        // Open: 1 (overdue), 2 (today), 5, 6, and the open subtasks 4 and 7
        // (today); the done subtask 3 is shown but not counted.
        let (_tmp, mut s) = service();
        work_week_and_trip(&mut s);
        let (result, out, _) = run_full(&mut s, &["list"], false, Some(80));
        result.unwrap();
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[lines.len() - 1], "6 tasks · 2 due today · 1 overdue");
        assert_eq!(lines[lines.len() - 2], "");
    }

    #[test]
    fn summary_skips_context_rows() {
        let (_tmp, mut s) = service();
        work_week_and_trip(&mut s);
        let (result, out, _) = run_full(&mut s, &["list", "flights"], false, Some(80));
        result.unwrap();
        assert_eq!(out.lines().last(), Some("1 task · 1 due today"), "{out}");
    }

    #[test]
    fn summary_counts_done_subtasks_a_status_filter_matches() {
        // work_week has the done subtask 3 under the open task 2.
        let (_tmp, mut s) = service();
        work_week(&mut s);
        ok(&mut s, &["done", "5"]);
        let (result, out, _) = run_full(&mut s, &["list", "is:done"], false, Some(80));
        result.unwrap();
        // The context row (Write tests) isn't counted; 3 and 5 are.
        assert_eq!(out.lines().last(), Some("2 tasks"), "{out}");
        let (result, out, _) = run_full(&mut s, &["list", "is:all"], false, Some(80));
        result.unwrap();
        assert_eq!(
            out.lines().last(),
            Some("5 tasks · 1 due today · 1 overdue"),
            "{out}"
        );
    }

    #[test]
    fn done_view_does_not_strike_open_context_rows() {
        let (_tmp, mut s) = service();
        work_week(&mut s);
        let (result, out, _) = run_full(&mut s, &["list", "--view", "done"], true, None);
        result.unwrap();
        assert!(out.contains("\x1b[2m(Write tests) (1/2)\x1b[0m"), "{out}");
        assert!(!out.contains("\x1b[2;9m(Write tests)"), "{out}");
        assert!(out.contains("\x1b[2;9m└ [x] unit\x1b[0m"), "{out}");
    }

    #[test]
    fn summary_in_done_view_is_just_the_count() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "Buy milk due:today"]);
        ok(&mut s, &["add", "Old errand due:2026-10-01"]);
        ok(&mut s, &["done", "1", "2"]);
        let (result, out, _) = run_full(&mut s, &["list", "--view", "done"], false, Some(80));
        result.unwrap();
        assert_eq!(out.lines().last(), Some("2 tasks"), "{out}");
    }

    #[test]
    fn no_summary_when_piped() {
        let (_tmp, mut s) = service();
        work_week_and_trip(&mut s);
        let (result, out, _) = run_full(&mut s, &["list"], false, None);
        result.unwrap();
        assert!(!out.contains(" overdue") && !out.ends_with("\n\n"), "{out}");
        assert!(out.lines().all(|l| !l.is_empty()), "{out}");
    }

    #[test]
    fn no_summary_with_json() {
        let (_tmp, mut s) = service();
        work_week_and_trip(&mut s);
        let (result, out, _) = run_full(&mut s, &["list", "--json"], false, Some(80));
        result.unwrap();
        json(&out);
    }

    #[test]
    fn summary_is_dim_with_color() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "Buy milk"]);
        let (result, out, _) = run_full(&mut s, &["list"], true, Some(80));
        result.unwrap();
        assert_eq!(out.lines().last(), Some("\x1b[2m1 task\x1b[0m"), "{out}");
    }

    #[test]
    fn show_is_colored() {
        let (_tmp, mut s) = service();
        work_week(&mut s);
        let (result, out, _) = run_full(&mut s, &["show", "2"], true, None);
        result.unwrap();
        assert!(out.starts_with("\x1b[1m2  Write tests\x1b[0m\n"), "{out}");
        assert!(out.contains("    \x1b[2mStatus\x1b[0m     open"), "{out}");
        assert!(
            out.contains("\x1b[2mProject\x1b[0m    \x1b[34mwork\x1b[0m"),
            "{out}"
        );
    }

    #[test]
    fn messages_color_their_verb() {
        let (_tmp, mut s) = service();
        let (result, out, _) = run_full(&mut s, &["add", "Buy milk"], true, None);
        result.unwrap();
        assert_eq!(out, "\x1b[32madded\x1b[0m 1: Buy milk\n");
        let (result, out, _) = run_full(&mut s, &["add", "Buy milk"], false, None);
        result.unwrap();
        assert_eq!(out, "added 2: Buy milk\n");
    }

    #[test]
    fn priorities_projects_and_tags_are_colored() {
        let (_tmp, mut s) = service();
        work_week(&mut s);
        ok(&mut s, &["add", "Call mum p:m"]);
        ok(&mut s, &["add", "Water plants p:l"]);
        let (result, out, _) = run_full(&mut s, &["list"], true, None);
        result.unwrap();
        assert!(out.contains("\x1b[31m!!!\x1b[0m"), "{out}");
        assert!(out.contains("\x1b[34mwork\x1b[0m"), "{out}");
        assert!(out.contains("\x1b[35m+backend\x1b[0m"), "{out}");
        assert!(out.contains("\x1b[33m!!\x1b[0m"), "{out}");
        assert!(out.contains("\x1b[2m!\x1b[0m"), "{out}");
    }

    #[test]
    fn only_the_done_view_strikes() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "Buy milk @home"]);
        ok(&mut s, &["done", "1"]);
        let (result, out, _) = run_full(&mut s, &["list", "--view", "done"], true, None);
        result.unwrap();
        assert!(out.contains("\x1b[2;9mBuy milk\x1b[0m"), "{out}");
        assert!(out.contains("\x1b[2m1\x1b[0m"), "{out}");
        assert!(out.contains("\x1b[2mhome\x1b[0m"), "{out}");
        let (result, out, _) = run_full(&mut s, &["list", "is:all"], true, None);
        result.unwrap();
        assert!(!out.contains("9m"), "{out}");
    }

    #[test]
    fn color_on() {
        let (_tmp, mut s) = service();
        work_week(&mut s);
        ok(&mut s, &["add", "Plan trip"]);
        ok(&mut s, &["add", "book flights due:today", "--parent", "6"]);
        let (result, out, _) = run_full(&mut s, &["today"], true, None);
        result.unwrap();
        insta::assert_snapshot!(out);
        assert!(out.contains("\x1b[31mOct 04\x1b[0m"), "{out}");
        assert!(out.contains("\x1b[33mtoday\x1b[0m"), "{out}");
        assert!(out.contains("\x1b[2m(Plan trip) (0/1)\x1b[0m"), "{out}");
    }

    #[test]
    fn done_tasks_are_not_colored() {
        // A done subtask under an open parent, and a done top-level task:
        // neither is overdue, whatever its due date.
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "Report due:today"]);
        ok(&mut s, &["add", "agenda due:2026-10-01", "--parent", "1"]);
        ok(&mut s, &["add", "draft", "--parent", "1"]);
        ok(&mut s, &["add", "Old errand due:2026-10-02"]);
        ok(&mut s, &["done", "2", "4"]);
        let (result, out, _) = run_full(&mut s, &["list", "is:all"], true, None);
        result.unwrap();
        assert!(out.contains("Oct 01"), "{out}");
        assert!(out.contains("Oct 02"), "{out}");
        assert!(!out.contains("\x1b[31m"), "{out}");
        assert!(out.contains("\x1b[33mtoday\x1b[0m"), "{out}");
    }

    #[test]
    fn upcoming_shows_subtask_due_dates() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "Weekly report @work due:2026-10-12"]);
        ok(&mut s, &["add", "draft due:2026-10-10", "--parent", "1"]);
        ok(&mut s, &["add", "send", "--parent", "1"]);
        ok(&mut s, &["add", "Plan trip @home"]);
        ok(
            &mut s,
            &["add", "book flights due:2026-10-20", "--parent", "4"],
        );
        ok(&mut s, &["add", "pack due:2026-10-25", "--parent", "4"]);
        let (out, _) = listed(&mut s, &["upcoming"]);
        insta::assert_snapshot!(out);
        let line = |title: &str| {
            out.lines()
                .find(|l| l.contains(title))
                .unwrap_or_else(|| panic!("{title}: {out}"))
                .to_string()
        };
        assert!(line("draft").contains("tomorrow"), "{out}");
        assert!(line("pack").contains("Oct 25"), "{out}");
        // Top-level rows leave it to their date line.
        assert!(!line("Weekly report").contains("Oct 12"), "{out}");
        assert!(out.starts_with(" ID  PRI  DUE"), "{out}");
    }

    #[test]
    fn a_bad_filter_is_a_usage_error() {
        let (_tmp, mut s) = service();
        let (result, _) = run(&mut s, &["list", "p:x"]);
        assert_eq!(result.unwrap_err().exit_code(), 2);
    }

    #[test]
    fn options_after_filter_words_are_refused() {
        let (_tmp, mut s) = service();
        let (result, _) = run(&mut s, &["list", "-old", "--view", "done"]);
        let err = result.unwrap_err();
        assert_eq!(err.to_string(), "options go before the filter words");
        assert_eq!(err.exit_code(), 2);
    }

    #[test]
    fn shortcuts_match_the_views() {
        let (_tmp, mut s) = service();
        work_week(&mut s);
        ok(&mut s, &["add", "Later due:2026-11-01"]);
        for (short, view) in [
            ("today", "today"),
            ("upcoming", "upcoming"),
            ("inbox", "inbox"),
        ] {
            assert_eq!(
                listed(&mut s, &[short]),
                listed(&mut s, &["list", "--view", view]),
                "{short}"
            );
        }
    }

    #[test]
    fn hyphen_filter_words() {
        let (_tmp, mut s) = service();
        work_week(&mut s);
        let (out, _) = listed(&mut s, &["list", "@work", "-backend"]);
        assert!(!out.contains("Fix login bug"), "{out}");
        assert!(out.contains("Write tests"), "{out}");
    }

    // ---- show -------------------------------------------------------------

    fn shown(service: &mut TaskService, id: &str) -> String {
        listed(service, &["show", id]).0
    }

    #[test]
    fn show_a_task() {
        let (_tmp, mut s) = service();
        ok(
            &mut s,
            &[
                "add",
                "Fix login bug @work +backend p:h due:2026-10-04",
                "--note",
                "Repro on staging.\nSee the ticket.",
            ],
        );
        let out = shown(&mut s, "1");
        insta::assert_snapshot!(out);
        assert!(out.contains("Due        Oct 04 (5 days overdue)"), "{out}");
    }

    #[test]
    fn show_due_words() {
        let (_tmp, mut s) = service();
        for due in ["today", "tomorrow", "2026-10-12", "2026-10-08"] {
            ok(&mut s, &["add", &format!("t due:{due}")]);
        }
        let due_line = |s: &mut TaskService, id: &str| {
            shown(s, id)
                .lines()
                .find(|l| l.trim_start().starts_with("Due"))
                .unwrap()
                .trim()
                .to_string()
        };
        assert_eq!(due_line(&mut s, "1"), "Due        Oct 09 (today)");
        assert_eq!(due_line(&mut s, "2"), "Due        Oct 10 (tomorrow)");
        assert_eq!(due_line(&mut s, "3"), "Due        Oct 12 (in 3 days)");
        assert_eq!(due_line(&mut s, "4"), "Due        Oct 08 (1 day overdue)");
    }

    #[test]
    fn show_a_subtask() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "Write tests @work"]);
        ok(&mut s, &["add", "unit", "--parent", "1"]);
        let out = shown(&mut s, "2");
        assert!(out.contains("    Parent     1 Write tests\n"), "{out}");
        assert!(out.contains("    Project    work\n"), "{out}");
    }

    #[test]
    fn show_a_recurring_parent() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "Standup every:week due:today"]);
        ok(&mut s, &["add", "notes", "--parent", "1"]);
        ok(&mut s, &["add", "agenda due:2026-10-08", "--parent", "1"]);
        ok(&mut s, &["done", "2"]);
        let out = shown(&mut s, "1");
        insta::assert_snapshot!(out);
        assert!(
            out.contains("    Repeats    every week, from Oct 09\n"),
            "{out}"
        );
        assert!(out.contains("    Subtasks   1/2 done\n"), "{out}");
    }

    #[test]
    fn show_repeat_words() {
        let (_tmp, mut s) = service();
        for rule in ["day", "2w", "3m", "year", "weekday", "mon,thu"] {
            ok(&mut s, &["add", &format!("t every:{rule} due:today")]);
        }
        let repeats = |s: &mut TaskService, id: &str| {
            let out = shown(s, id);
            let line = out.lines().find(|l| l.contains("Repeats")).unwrap();
            line.trim().trim_start_matches("Repeats").trim().to_string()
        };
        let expected = [
            "every day, from Oct 09",
            "every 2 weeks, from Oct 09",
            "every 3 months, from Oct 09",
            "every year, from Oct 09",
            "every weekday, from Oct 09",
            "every mon, thu, from Oct 09",
        ];
        for (n, want) in expected.iter().enumerate() {
            assert_eq!(repeats(&mut s, &(n + 1).to_string()), *want);
        }
    }

    #[test]
    fn show_a_done_task() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a due:2026-10-01"]);
        ok(&mut s, &["done", "1"]);
        let out = shown(&mut s, "1");
        assert!(out.contains("    Status     done\n"), "{out}");
        assert!(out.contains("    Completed  Oct 09 10:00\n"), "{out}");
        // A done task's due date carries no "overdue".
        assert!(out.contains("    Due        Oct 01\n"), "{out}");
    }

    #[test]
    fn notes_show_control_characters_escaped() {
        let (_tmp, mut s) = service();
        ok(
            &mut s,
            &["add", "a", "--note", "tab\there\nnext \u{1b}[31mred"],
        );
        let out = shown(&mut s, "1");
        assert!(
            out.ends_with("\ntab\there\nnext \\u{1b}[31mred\n"),
            "{out:?}"
        );
        assert!(!out.contains('\u{1b}'), "{out:?}");
    }

    #[test]
    fn notes_with_windows_line_endings() {
        // Notes written on Windows end each line in CR LF; only a lone CR
        // is shown escaped.
        let (_tmp, mut s) = service();
        ok(
            &mut s,
            &["add", "a", "--note", "first\r\nsecond\r\nover\rwrite"],
        );
        let out = shown(&mut s, "1");
        assert!(
            out.ends_with("\nfirst\nsecond\nover\\u{d}write\n"),
            "{out:?}"
        );
    }

    #[test]
    fn show_an_unknown_task() {
        let (_tmp, mut s) = service();
        let (result, out) = run(&mut s, &["show", "99"]);
        assert_eq!(result.unwrap_err().exit_code(), 3);
        assert_eq!(out, "");
    }

    // ---- projects and tags --------------------------------------------------

    #[test]
    fn projects_list() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a @work"]);
        ok(&mut s, &["add", "b @Work"]);
        ok(&mut s, &["add", "c @home"]);
        for n in 0..10 {
            ok(&mut s, &["add", &format!("t{n} @work")]);
        }
        assert_eq!(
            listed(&mut s, &["projects"]),
            ("home   1\nwork  12\n".to_string(), String::new())
        );
    }

    #[test]
    fn tags_list() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a +backend +ui"]);
        ok(&mut s, &["add", "b +backend"]);
        assert_eq!(
            listed(&mut s, &["tags"]),
            ("+backend  2\n+ui       1\n".to_string(), String::new())
        );
    }

    #[test]
    fn no_projects_or_tags_yet() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a @old +gone"]);
        ok(&mut s, &["done", "1"]);
        assert_eq!(
            listed(&mut s, &["projects"]),
            (String::new(), "no projects\n".to_string())
        );
        assert_eq!(
            listed(&mut s, &["tags"]),
            (String::new(), "no tags\n".to_string())
        );
    }

    // ---- json -------------------------------------------------------------

    /// `out` parsed as JSON.
    fn json(out: &str) -> serde_json::Value {
        serde_json::from_str(out).unwrap_or_else(|e| panic!("{e}: {out}"))
    }

    /// `out` with each quoted ULID replaced by `id-N`, numbered by first
    /// appearance: new IDs have a random part, so snapshots can't hold them,
    /// but which `parent_id` points at which task stays visible.
    fn stable_ids(out: &str) -> String {
        let is_ulid = |text: &str| {
            text.len() == 26
                && text
                    .bytes()
                    .all(|b| b.is_ascii_digit() || b.is_ascii_uppercase())
        };
        let mut seen: Vec<&str> = Vec::new();
        let mut result = String::new();
        let mut rest = out;
        while let Some(quote) = rest.find('"') {
            result.push_str(&rest[..=quote]);
            rest = &rest[quote + 1..];
            if let Some(ulid) = rest
                .get(..26)
                .filter(|t| is_ulid(t) && rest[26..].starts_with('"'))
            {
                let n = seen.iter().position(|s| *s == ulid).unwrap_or_else(|| {
                    seen.push(ulid);
                    seen.len() - 1
                });
                result.push_str("id-");
                result.push_str(&(n + 1).to_string());
                rest = &rest[27..];
                result.push('"');
            }
        }
        result.push_str(rest);
        result
    }

    #[test]
    fn stable_ids_numbers_ulids() {
        let out = "{\"id\": \"01M4G1NXBVD3THJZE78AGK0D8D\", \"title\": \"ABC\", \
                   \"parent_id\": \"01M4G1NXBVJBBK92E1KZ697NCM\", \
                   \"other\": \"01M4G1NXBVD3THJZE78AGK0D8D\"}";
        assert_eq!(
            stable_ids(out),
            "{\"id\": \"id-1\", \"title\": \"ABC\", \"parent_id\": \"id-2\", \"other\": \"id-1\"}"
        );
    }

    #[test]
    fn list_json() {
        let (_tmp, mut s) = service();
        work_week(&mut s);
        let (out, err) = listed(&mut s, &["list", "--json"]);
        insta::assert_snapshot!(stable_ids(&out));
        assert_eq!(err, "");
        let value = json(&out);
        let rows = value.as_array().unwrap();
        assert_eq!(rows.len(), 3, "{out}");
        let parent = rows.iter().find(|r| r["short_id"] == 2).unwrap();
        assert_eq!(parent["subtasks"].as_array().unwrap().len(), 2, "{out}");
        assert!(out.ends_with("]\n"), "{out}");
    }

    #[test]
    fn upcoming_json_with_context() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "Plan trip @home"]);
        ok(
            &mut s,
            &["add", "book flights due:2026-10-20", "--parent", "1"],
        );
        let (out, _) = listed(&mut s, &["upcoming", "--json"]);
        insta::assert_snapshot!(stable_ids(&out));
        let value = json(&out);
        assert_eq!(value.as_array().unwrap().len(), 1, "{out}");
        assert_eq!(value[0]["context"], true, "{out}");
        assert_eq!(value[0]["subtasks"][0]["title"], "book flights", "{out}");
        assert!(!out.contains("Tue Oct 20"), "no date lines: {out}");
    }

    #[test]
    fn show_json() {
        let (_tmp, mut s) = service();
        ok(
            &mut s,
            &[
                "add",
                "Standup every:week due:today",
                "--note",
                "agenda\nfirst",
            ],
        );
        ok(&mut s, &["add", "notes", "--parent", "1"]);
        ok(&mut s, &["add", "agenda due:2026-10-08", "--parent", "1"]);
        ok(&mut s, &["done", "2"]);
        let (out, _) = listed(&mut s, &["show", "--json", "1"]);
        insta::assert_snapshot!(stable_ids(&out));
        let value = json(&out);
        assert!(value.is_object(), "{out}");
        assert_eq!(value["recurrence"]["rule"], "1w", "{out}");
        assert_eq!(value["subtasks"].as_array().unwrap().len(), 2, "{out}");
    }

    #[test]
    fn an_empty_json_listing_is_brackets() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a"]);
        let empty = ("[]\n".to_string(), String::new());
        assert_eq!(listed(&mut s, &["list", "--json", "@nope"]), empty);
        assert_eq!(listed(&mut s, &["-q", "today", "--json"]), empty);
    }

    #[test]
    fn json_keeps_text_exact() {
        let (_tmp, mut s) = service();
        let note = "say \"hi\"\n\ttab \u{1b}[31m 👍";
        ok(&mut s, &["add", "Café \"quoted\" 👍", "--note", note]);
        let (out, _) = listed(&mut s, &["list", "--json"]);
        let value = json(&out);
        assert_eq!(value[0]["notes"], note, "{out}");
        assert_eq!(value[0]["title"], "Café \"quoted\" 👍", "{out}");
        assert!(!out.contains("\\u{1b}"), "{out}");
        assert!(
            !out.contains('\u{1b}'),
            "a raw ESC is escaped by JSON: {out}"
        );
    }

    #[test]
    fn json_escapes_hidden_characters() {
        // C1 controls (U+009B starts an escape sequence in some terminals),
        // bidi overrides, DEL and zero-width characters are written as
        // \uXXXX, like `show` escapes them; the text still parses back exact.
        let (_tmp, mut s) = service();
        let note = "a\u{9b}31mRED\u{202e}abc\u{7f}\u{200b}\u{2028}\u{feff}z";
        ok(&mut s, &["add", "a", "--note", note]);
        for args in [&["list", "--json"][..], &["show", "--json", "1"]] {
            let (out, _) = listed(&mut s, args);
            let value = json(&out);
            let notes = if value.is_array() {
                &value[0]["notes"]
            } else {
                &value["notes"]
            };
            assert_eq!(notes, note, "{out}");
            for hidden in [
                '\u{9b}', '\u{202e}', '\u{7f}', '\u{200b}', '\u{2028}', '\u{feff}',
            ] {
                assert!(!out.contains(hidden), "{hidden:?} raw in {out}");
            }
            assert!(out.contains("\\u009b") && out.contains("\\u202e"), "{out}");
        }
    }

    #[test]
    fn json_after_filter_words_is_refused() {
        let (_tmp, mut s) = service();
        let (result, out) = run(&mut s, &["today", "@work", "--json"]);
        let err = result.unwrap_err();
        assert_eq!(err.to_string(), "options go before the filter words");
        assert_eq!(err.exit_code(), 2);
        assert_eq!(out, "");
    }

    #[test]
    fn a_closed_pipe_is_not_an_error_for_json() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a"]);
        let mut out = Failing(std::io::ErrorKind::BrokenPipe);
        run_into(&mut s, &["list", "--json"], &mut out).unwrap();
    }

    #[test]
    fn show_json_unknown_task() {
        let (_tmp, mut s) = service();
        let (result, out) = run(&mut s, &["show", "--json", "99"]);
        assert_eq!(result.unwrap_err().exit_code(), 3);
        assert_eq!(out, "");
    }

    #[test]
    fn projects_json() {
        let (_tmp, mut s) = service();
        work_week(&mut s);
        ok(&mut s, &["add", "Mow the lawn @home"]);
        let (out, err) = listed(&mut s, &["projects", "--json"]);
        insta::assert_snapshot!(stable_ids(&out));
        assert_eq!(err, "");
        let value = json(&out);
        assert_eq!(value[0]["name"], "home", "{out}");
        assert_eq!(value[0]["open_tasks"], 1, "{out}");
        assert_eq!(value[1]["name"], "work", "{out}");
        let keys: Vec<usize> = ["\"id\"", "\"name\"", "\"open_tasks\""]
            .iter()
            .map(|key| out.find(key).unwrap())
            .collect();
        assert!(keys.is_sorted(), "{out}");
    }

    #[test]
    fn tags_json() {
        let (_tmp, mut s) = service();
        work_week(&mut s);
        let (out, err) = listed(&mut s, &["tags", "--json"]);
        insta::assert_snapshot!(out);
        assert_eq!(err, "");
        assert_eq!(
            json(&out),
            serde_json::json!([{"name": "backend", "open_tasks": 1}])
        );
    }

    #[test]
    fn no_projects_or_tags_json() {
        let (_tmp, mut s) = service();
        let empty = ("[]\n".to_string(), String::new());
        assert_eq!(listed(&mut s, &["projects", "--json"]), empty);
        assert_eq!(listed(&mut s, &["tags", "--json"]), empty);
    }

    // ---- edit -------------------------------------------------------------

    fn tag_names(task: &crate::model::Task) -> Vec<&str> {
        task.tags
            .iter()
            .map(crate::model::TagName::as_str)
            .collect()
    }

    #[test]
    fn edit_modifiers() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a"]);
        assert_eq!(
            ok(&mut s, &["edit", "1", "p:h", "due:fri", "+x", "@work"]),
            "edited 1\n"
        );
        let task = by_short_id(&mut s, 1).unwrap();
        assert_eq!(task.priority, Some(crate::model::Priority::High));
        assert_eq!(task.schedule.due(), Some(d("2026-10-16")));
        assert_eq!(tag_names(&task), ["x"]);
        assert_eq!(task.project.unwrap().name.as_str(), "work");
    }

    #[test]
    fn edit_removes_a_tag_with_a_hyphen() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a +old +keep"]);
        ok(&mut s, &["edit", "1", "-old"]);
        assert_eq!(tag_names(&by_short_id(&mut s, 1).unwrap()), ["keep"]);
    }

    #[test]
    fn edit_title_and_note() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a"]);
        ok(&mut s, &["edit", "1", "--title", "New name", "--note", "n"]);
        let task = by_short_id(&mut s, 1).unwrap();
        assert_eq!(task.title.as_str(), "New name");
        assert_eq!(task.notes.as_deref(), Some("n"));
        ok(&mut s, &["edit", "1", "--note", ""]);
        assert_eq!(by_short_id(&mut s, 1).unwrap().notes, None);
    }

    #[test]
    fn edit_parent() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a"]);
        ok(&mut s, &["add", "b"]);
        ok(&mut s, &["edit", "2", "--parent", "1"]);
        let parent = by_short_id(&mut s, 1).unwrap().id;
        assert_eq!(by_short_id(&mut s, 2).unwrap().parent, Some(parent));
        ok(&mut s, &["edit", "2", "--no-parent"]);
        assert_eq!(by_short_id(&mut s, 2).unwrap().parent, None);
    }

    #[test]
    fn an_unchanged_edit_says_so() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a p:h"]);
        assert_eq!(ok(&mut s, &["edit", "1", "p:h"]), "1 unchanged\n");
    }

    #[test]
    fn edit_moves_subtasks() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "P @a"]);
        ok(&mut s, &["add", "x", "--parent", "1"]);
        ok(&mut s, &["add", "y", "--parent", "1"]);
        assert_eq!(
            ok(&mut s, &["edit", "1", "@b"]),
            "edited 1 (subtasks 2 3 moved with it)\n"
        );
    }

    #[test]
    fn nothing_to_change() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a"]);
        let err = run(&mut s, &["edit", "1"]).0.unwrap_err();
        assert_eq!(err.to_string(), "nothing to change");
        assert_eq!(
            err.hint(),
            Some("e.g. fdo edit 12 p:h due:fri, or --title, --note, --edit-note")
        );
        assert_eq!(err.exit_code(), 2);
    }

    #[test]
    fn options_after_modifiers_are_refused() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a +old"]);
        let before = by_short_id(&mut s, 1).unwrap();
        let err = run(&mut s, &["edit", "1", "-old", "--title", "X"])
            .0
            .unwrap_err();
        assert_eq!(err.to_string(), "options go before the changes");
        assert_eq!(
            err.hint(),
            Some("e.g. fdo edit 12 --title \"New name\" -old")
        );
        assert_eq!(err.exit_code(), 2);
        assert_eq!(by_short_id(&mut s, 1).unwrap(), before);
    }

    #[test]
    fn bare_words_need_title() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a"]);
        let err = run(&mut s, &["edit", "1", "rename"]).0.unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert_eq!(err.hint(), Some("use --title to rename"));
    }

    #[test]
    fn edit_is_one_undo_step() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a"]);
        ok(&mut s, &["edit", "1", "--title", "T", "p:h"]);
        ok(&mut s, &["undo"]);
        let task = by_short_id(&mut s, 1).unwrap();
        assert_eq!(task.priority, None);
        assert_eq!(task.title.as_str(), "a");
    }

    #[test]
    fn quiet_edit() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a"]);
        assert_eq!(ok(&mut s, &["-q", "edit", "1", "p:h"]), "");
    }

    #[test]
    fn conflicting_edit_options() {
        assert!(Cli::try_parse_from(["fdo", "edit", "1", "--note", "x"]).is_ok());
        for args in [
            &["fdo", "edit", "1", "--note", "x", "--edit-note"][..],
            &["fdo", "edit", "1", "--parent", "2", "--no-parent"],
        ] {
            assert!(Cli::try_parse_from(args).is_err(), "{args:?}");
        }
    }

    // ---- the editor -------------------------------------------------------

    #[test]
    fn note_writes_notes() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a", "--note", "old"]);
        let editor = FakeEditor::new(Reply::Text("new\nnotes"));
        let (result, out) = with_editor(&mut s, &["note", "1"], &editor);
        result.unwrap();
        assert_eq!(out, "edited 1\n");
        assert_eq!(
            by_short_id(&mut s, 1).unwrap().notes.as_deref(),
            Some("new\nnotes")
        );
        assert_eq!(editor.calls(), [("old".to_string(), "1".to_string())]);
    }

    #[test]
    fn edit_note_with_modifiers() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a"]);
        let editor = FakeEditor::new(Reply::Text("n"));
        with_editor(&mut s, &["edit", "1", "--edit-note", "p:h"], &editor)
            .0
            .unwrap();
        let task = by_short_id(&mut s, 1).unwrap();
        assert_eq!(task.priority, Some(crate::model::Priority::High));
        assert_eq!(task.notes.as_deref(), Some("n"));
        assert_eq!(editor.calls(), [(String::new(), "1".to_string())]);
        ok(&mut s, &["undo"]);
        let task = by_short_id(&mut s, 1).unwrap();
        assert_eq!((task.priority, task.notes), (None, None));
    }

    #[test]
    fn an_unchanged_file_keeps_the_notes() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a", "--note", "keep"]);
        let editor = FakeEditor::new(Reply::Unchanged);
        let (result, out) = with_editor(&mut s, &["edit", "1", "--edit-note", "p:h"], &editor);
        result.unwrap();
        assert_eq!(out, "edited 1\n");
        let task = by_short_id(&mut s, 1).unwrap();
        assert_eq!(task.priority, Some(crate::model::Priority::High));
        assert_eq!(task.notes.as_deref(), Some("keep"));
        let (result, out) = with_editor(&mut s, &["note", "1"], &editor);
        result.unwrap();
        assert_eq!(out, "1 unchanged\n");
    }

    #[test]
    fn an_empty_file_clears_the_notes() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a", "--note", "old"]);
        let editor = FakeEditor::new(Reply::Text(""));
        with_editor(&mut s, &["note", "1"], &editor).0.unwrap();
        assert_eq!(by_short_id(&mut s, 1).unwrap().notes, None);
    }

    #[test]
    fn editor_failure_changes_nothing() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a"]);
        let before = by_short_id(&mut s, 1).unwrap();
        let editor = FakeEditor::new(Reply::Fail);
        let (result, out) = with_editor(
            &mut s,
            &["edit", "1", "--edit-note", "p:h", "due:fri"],
            &editor,
        );
        let err = result.unwrap_err();
        assert_eq!(
            err.to_string(),
            "the editor exited with an error; nothing was changed"
        );
        assert_eq!(err.exit_code(), 1);
        assert_eq!(out, "");
        assert_eq!(by_short_id(&mut s, 1).unwrap(), before);
        assert_eq!(ok(&mut s, &["undo"]), "undid: add 1\n");
    }

    #[test]
    fn add_with_editor() {
        let (_tmp, mut s) = service();
        let editor = FakeEditor::new(Reply::Text("ask about trip"));
        let (result, out) = with_editor(&mut s, &["add", "--edit-note", "Call mum"], &editor);
        result.unwrap();
        assert_eq!(out, "added 1: Call mum\n");
        assert_eq!(
            by_short_id(&mut s, 1).unwrap().notes.as_deref(),
            Some("ask about trip")
        );
        assert_eq!(editor.calls(), [(String::new(), "new".to_string())]);
    }

    #[test]
    fn add_with_failed_editor_adds_nothing() {
        let (_tmp, mut s) = service();
        let editor = FakeEditor::new(Reply::Fail);
        let (result, _) = with_editor(&mut s, &["add", "--edit-note", "Call mum"], &editor);
        assert_eq!(result.unwrap_err().exit_code(), 1);
        assert_eq!(by_short_id(&mut s, 1), None);
    }

    #[test]
    fn add_with_unchanged_editor_adds_without_notes() {
        let (_tmp, mut s) = service();
        let editor = FakeEditor::new(Reply::Unchanged);
        with_editor(&mut s, &["add", "--edit-note", "Call mum"], &editor)
            .0
            .unwrap();
        assert_eq!(by_short_id(&mut s, 1).unwrap().notes, None);
    }

    #[test]
    fn unknown_task_fails_before_the_editor() {
        let (_tmp, mut s) = service();
        let editor = FakeEditor::new(Reply::Text("lost"));
        let (result, _) = with_editor(&mut s, &["note", "99"], &editor);
        assert_eq!(result.unwrap_err().exit_code(), 3);
        assert_eq!(editor.calls(), Vec::<(String, String)>::new());
    }

    #[test]
    fn bad_modifiers_fail_before_the_editor() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a"]);
        let editor = FakeEditor::new(Reply::Text("lost"));
        for args in [
            &["edit", "1", "--edit-note", "p:x"][..],
            &["edit", "1", "--edit-note", "--title", " "],
        ] {
            let (result, _) = with_editor(&mut s, args, &editor);
            assert_eq!(result.unwrap_err().exit_code(), 2, "{args:?}");
        }
        assert_eq!(editor.calls(), Vec::<(String, String)>::new());
    }

    #[test]
    fn note_and_edit_note_conflict_on_add() {
        assert!(Cli::try_parse_from(["fdo", "add", "a", "--edit-note"]).is_ok());
        assert!(Cli::try_parse_from(["fdo", "add", "a", "--note", "x", "--edit-note"]).is_err());
    }

    #[test]
    fn bad_add_input_fails_before_the_editor() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a"]);
        let editor = FakeEditor::new(Reply::Text("lost"));
        for (args, code) in [
            (&["add", "--edit-note", "Fix bug due:tomorow"][..], 2),
            (&["add", "--edit-note", "--parent", "99", "x"], 3),
            (&["edit", "1", "--edit-note", "--parent", "99"], 3),
        ] {
            let (result, _) = with_editor(&mut s, args, &editor);
            assert_eq!(result.unwrap_err().exit_code(), code, "{args:?}");
        }
        assert_eq!(editor.calls(), Vec::<(String, String)>::new());
        assert_eq!(by_short_id(&mut s, 2), None);
    }

    // ---- rename -----------------------------------------------------------

    #[test]
    fn project_rename_messages() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a @work"]);
        ok(&mut s, &["add", "b @work"]);
        ok(&mut s, &["add", "c @home"]);
        assert_eq!(
            ok(&mut s, &["project", "rename", "work", "job"]),
            "renamed project work to job (2 tasks)\n"
        );
        assert_eq!(
            ok(&mut s, &["project", "rename", "job", "home"]),
            "merged project job into home (2 tasks moved)\n"
        );
        assert_eq!(
            ok(&mut s, &["project", "rename", "home", "home"]),
            "project home unchanged\n"
        );
    }

    #[test]
    fn tag_rename_messages() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a +bug"]);
        assert_eq!(
            ok(&mut s, &["tag", "rename", "bug", "defect"]),
            "renamed tag bug to defect (1 task)\n"
        );
        ok(&mut s, &["add", "b +x"]);
        assert_eq!(
            ok(&mut s, &["tag", "rename", "x", "defect"]),
            "merged tag x into defect (1 task moved)\n"
        );
    }

    #[test]
    fn sigils_are_dropped() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a @work +bug"]);
        ok(&mut s, &["project", "rename", "@work", "@job"]);
        ok(&mut s, &["tag", "rename", "+bug", "+defect"]);
        let task = by_short_id(&mut s, 1).unwrap();
        assert_eq!(tag_names(&task), ["defect"]);
        assert_eq!(task.project.unwrap().name.as_str(), "job");
    }

    #[test]
    fn unknown_name_is_a_usage_error() {
        let (_tmp, mut s) = service();
        let err = run(&mut s, &["project", "rename", "nope", "x"])
            .0
            .unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert_eq!(err.hint(), Some("see fdo projects"));
    }

    #[test]
    fn quiet_rename() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a @work"]);
        assert_eq!(ok(&mut s, &["-q", "project", "rename", "work", "job"]), "");
    }

    #[test]
    fn rename_then_undo() {
        let (_tmp, mut s) = service();
        ok(&mut s, &["add", "a +bug"]);
        ok(&mut s, &["tag", "rename", "bug", "defect"]);
        assert_eq!(ok(&mut s, &["undo"]), "undid: rename tag bug\n");
        assert_eq!(tag_names(&by_short_id(&mut s, 1).unwrap()), ["bug"]);
    }
}
