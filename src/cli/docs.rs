//! `fdo completions` and `fdo man`: generated from the command-line
//! definitions, so they always match `--help`.

use std::io::{self, Write};

use clap::CommandFactory;
use clap_complete::Shell;
use clap_mangen::Man;
use clap_mangen::roff::{Roff, bold, roman};

use super::args::{Cli, ShellArg};

/// The completion script for `shell`.
pub(super) fn completions(shell: ShellArg) -> String {
    let shell = match shell {
        ShellArg::Bash => Shell::Bash,
        ShellArg::Zsh => Shell::Zsh,
        ShellArg::Fish => Shell::Fish,
        ShellArg::Elvish => Shell::Elvish,
    };
    let mut script = Vec::new();
    clap_complete::generate(shell, &mut Cli::command(), "fdo", &mut script);
    // The generators write the command's names and help texts, which are
    // UTF-8 already.
    String::from_utf8_lossy(&script).into_owned()
}

/// A part of a man page, written by [`Man`].
type Part = fn(&Man, &mut dyn Write) -> io::Result<()>;

/// The `fdo(1)` man page: clap's NAME, SYNOPSIS, DESCRIPTION and OPTIONS
/// (the global options), a COMMANDS section with every subcommand and its
/// options, then QUICK-ADD, FILES, ENVIRONMENT, EXIT STATUS and VERSION.
pub(super) fn man_page() -> String {
    let mut cli = Cli::command();
    // Building fills in each subcommand's full name (`fdo project rename`).
    cli.build();
    let man = Man::new(cli.clone()).title("FDO");
    let mut page = Vec::new();
    let top: [Part; 5] = [
        Man::render_title,
        Man::render_name_section,
        Man::render_synopsis_section,
        Man::render_description_section,
        Man::render_options_section,
    ];
    for part in top {
        // Writing to a Vec can't fail.
        let _ = part(&man, &mut page);
    }
    let mut commands = Roff::default();
    commands.control("SH", ["COMMANDS"]);
    page.extend(commands.to_roff().into_bytes());
    subcommands(&cli, &mut page);
    page.extend(extra_sections().into_bytes());
    let _ = man.render_version_section(&mut page);
    once_preamble(&String::from_utf8_lossy(&page))
}

/// The two lines every rendered part starts with (they define how `'` is
/// printed), kept once, right after the `.TH` line, which must come first;
/// then `.nh` and `.ad l` (no hyphenation, left-aligned), so paths and
/// commands copied from the rendered page work.
fn once_preamble(page: &str) -> String {
    const PREAMBLE: [&str; 2] = [".ie \\n(.g .ds Aq \\(aq", ".el .ds Aq '"];
    let mut lines = page.lines().filter(|line| !PREAMBLE.contains(line));
    let mut text = String::new();
    if let Some(title) = lines.next() {
        text.push_str(title);
        text.push('\n');
    }
    for line in PREAMBLE.into_iter().chain([".nh", ".ad l"]).chain(lines) {
        text.push_str(line);
        text.push('\n');
    }
    text
}

/// A `.SS "fdo <path>"` part for each subcommand of `cmd`, depth first:
/// its synopsis, description and own options (the global options are in
/// OPTIONS already).
fn subcommands(cmd: &clap::Command, page: &mut Vec<u8>) {
    for sub in cmd.get_subcommands().filter(|c| c.get_name() != "help") {
        let name = sub.get_bin_name().unwrap_or_else(|| sub.get_name());
        let mut heading = Roff::default();
        heading.control("SS", [name]);
        page.extend(heading.to_roff().into_bytes());
        let own = sub
            .clone()
            .mut_args(|arg| {
                let inherited = arg.is_global_set() || arg.get_id() == "help";
                arg.hide(inherited)
            })
            .disable_help_subcommand(true);
        let man = Man::new(own);
        let parts: [Part; 3] = [
            Man::render_synopsis_section,
            Man::render_description_section,
            Man::render_options_section,
        ];
        for (n, part) in parts.into_iter().enumerate() {
            let mut text = Vec::new();
            let _ = part(&man, &mut text);
            let text = String::from_utf8_lossy(&text);
            if n > 0 && !text.trim().is_empty() {
                page.extend(b".PP\n");
            }
            // Each part starts with its own .SH heading, which is replaced
            // by the .SS above.
            for line in text.lines().filter(|line| !line.starts_with(".SH")) {
                page.extend(line.as_bytes());
                page.push(b'\n');
            }
        }
        subcommands(sub, page);
    }
}

/// QUICK-ADD, FILES, ENVIRONMENT and EXIT STATUS.
fn extra_sections() -> String {
    let mut roff = Roff::default();
    roff.control("SH", ["QUICK-ADD"]);
    roff.text([roman(
        "fdo add reads a task from plain words. These words have a meaning; every other word \
         is part of the title:",
    )]);
    let quick_add = [
        ("@project", "The task's project (one)."),
        ("+tag", "A tag (any number)."),
        (
            "p:high, p:med, p:low",
            "The priority; p:h, p:m and p:l work too.",
        ),
        (
            "due:DATE",
            "The due date: today, tomorrow, mon to sun (the next one, after today), \
             +3d, +2w, +1m, +1y, or 2026-10-20.",
        ),
        (
            "every:RULE",
            "Repeat once done: day, week, month, year, 2w, weekday, or days like mon,thu. \
             Without due:, the first date is implied.",
        ),
        ("\\word", "The word as it is, in the title (e.g. \\@home)."),
    ];
    for (term, text) in quick_add {
        definition(&mut roff, bold(term), text);
    }
    roff.control("PP", []);
    roff.text([roman(
        "Example: fdo add Fix login bug @work +backend p:h due:fri",
    )]);
    roff.control("PP", []);
    roff.text([roman(
        "fdo edit takes the same words, plus -tag to remove a tag and none to clear: \
         @none, p:none, due:none, every:none. Use --title to change the title.",
    )]);

    roff.control("SH", ["FILES"]);
    let files = [
        (
            "$XDG_DATA_HOME/ferrodo/ferrodo.db",
            "The database (default ~/.local/share/ferrodo/ferrodo.db). Change it with --db \
             or FERRODO_DB.",
        ),
        (
            "ferrodo.db.bak-vN",
            "A copy of the database, made next to it before a schema upgrade from version N.",
        ),
        (
            "$XDG_CONFIG_HOME/ferrodo/config.toml",
            "The config file (default ~/.config/ferrodo/config.toml). Change it with --config \
             or FERRODO_CONFIG; see fdo config init.",
        ),
    ];
    for (term, text) in files {
        definition(&mut roff, bold(term), text);
    }

    roff.control("SH", ["ENVIRONMENT"]);
    let environment = [
        ("FERRODO_DB", "The database file, when --db isn't given."),
        (
            "FERRODO_CONFIG",
            "The config file, when --config isn't given.",
        ),
        (
            "NO_COLOR",
            "When set and not empty, no colors (unless --color always).",
        ),
        (
            "VISUAL, EDITOR",
            "The editor for notes, after general.editor in the config.",
        ),
        (
            "XDG_DATA_HOME",
            "Where the database goes (default ~/.local/share).",
        ),
        (
            "XDG_CONFIG_HOME",
            "Where the config file is (default ~/.config).",
        ),
    ];
    for (term, text) in environment {
        definition(&mut roff, bold(term), text);
    }

    roff.control("SH", ["EXIT STATUS"]);
    let codes = [
        (
            "0",
            "Success, including \"no tasks\" and \"nothing to undo\".",
        ),
        ("1", "A runtime error: I/O, database, config."),
        ("2", "A usage or parse error."),
        ("3", "A task ID was not found."),
        ("4", "Refused: needs --force or --yes."),
    ];
    for (code, text) in codes {
        definition(&mut roff, roman(code), text);
    }
    roff.to_roff()
}

/// A `.TP` paragraph: `term` on its line, `text` indented below.
fn definition(roff: &mut Roff, term: clap_mangen::roff::Inline, text: &str) {
    roff.control("TP", []);
    roff.text([term]);
    roff.text([roman(text)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every subcommand as typed after `fdo`, depth first: `add`, …,
    /// `project`, `project rename`, … (without clap's `help`).
    fn command_paths() -> Vec<String> {
        fn walk(cmd: &clap::Command, prefix: &str, out: &mut Vec<String>) {
            for sub in cmd.get_subcommands().filter(|c| c.get_name() != "help") {
                let path = format!("{prefix}{}", sub.get_name());
                out.push(path.clone());
                walk(sub, &format!("{path} "), out);
            }
        }
        let mut out = Vec::new();
        walk(&Cli::command(), "", &mut out);
        out
    }

    #[test]
    fn man_page_sections() {
        let page = man_page();
        assert!(
            page.starts_with(".TH FDO 1"),
            "{}",
            &page[..80.min(page.len())]
        );
        let mut at = 0;
        for heading in [
            ".SH NAME",
            ".SH SYNOPSIS",
            ".SH DESCRIPTION",
            ".SH OPTIONS",
            ".SH COMMANDS",
            ".SH QUICK-ADD",
            ".SH FILES",
            ".SH ENVIRONMENT",
            ".SH \"EXIT STATUS\"",
            ".SH VERSION",
        ] {
            let found = page[at..]
                .find(heading)
                .unwrap_or_else(|| panic!("{heading} missing or out of order"));
            at += found + heading.len();
        }
    }

    /// Paths and commands must stay whole when the page is rendered, so
    /// nothing copied from it breaks: no hyphenation, left-aligned.
    #[test]
    fn no_hyphenation_or_justification() {
        let page = man_page();
        let mut lines = page.lines();
        assert!(lines.next().unwrap().starts_with(".TH FDO 1"));
        let after: Vec<&str> = lines.take(4).collect();
        assert_eq!(&after[2..], [".nh", ".ad l"], "{after:?}");
    }

    #[test]
    fn quick_add_example_is_its_own_paragraph() {
        assert!(man_page().contains(".PP\nExample: fdo add"));
    }

    #[test]
    fn man_page_documents_every_command() {
        let page = man_page();
        let paths = command_paths();
        assert!(paths.contains(&"project rename".to_string()), "{paths:?}");
        assert!(paths.contains(&"config init".to_string()), "{paths:?}");
        for path in paths {
            assert!(page.contains(&format!(".SS \"fdo {path}\"")), "fdo {path}");
        }
        assert!(!page.contains("fdo help"));
    }

    #[test]
    fn man_page_lists_subcommand_options() {
        let page = man_page();
        for option in ["include\\-deleted", "replace", "force", "edit\\-note"] {
            assert!(page.contains(&format!("\\-\\-{option}")), "--{option}");
        }
        // Every exit code.
        for code in ["0", "1", "2", "3", "4"] {
            assert!(page.contains(&format!("\n.TP\n{code}\n")), "exit {code}");
        }
    }

    #[test]
    fn completions_name_every_command() {
        let names: Vec<String> = Cli::command()
            .get_subcommands()
            .map(|c| c.get_name().to_string())
            .collect();
        assert!(names.contains(&"export".to_string()), "{names:?}");
        for shell in [
            ShellArg::Bash,
            ShellArg::Zsh,
            ShellArg::Fish,
            ShellArg::Elvish,
        ] {
            let script = completions(shell);
            for name in names
                .iter()
                .map(String::as_str)
                .chain(["rename", "path", "init", "check"])
            {
                assert!(script.contains(name), "{shell:?} lacks {name}");
            }
        }
    }
}
