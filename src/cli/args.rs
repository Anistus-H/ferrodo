//! The command line: flags, subcommands and their arguments (clap derive).

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};

use crate::model::ShortId;

/// fdo: a fast, local-first todo manager for the terminal.
#[derive(Debug, Parser)]
#[command(name = "fdo", version, about)]
pub(crate) struct Cli {
    // Help text as a string, not a doc comment, so `--help` shows no Markdown.
    #[arg(
        long,
        global = true,
        value_name = "PATH",
        help = "The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]"
    )]
    pub db: Option<PathBuf>,

    #[arg(
        long,
        global = true,
        value_name = "PATH",
        help = "The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]"
    )]
    pub config: Option<PathBuf>,

    /// Don't print success messages or notes (errors and warnings still print)
    #[arg(short, long, global = true)]
    pub quiet: bool,

    #[arg(
        long,
        global = true,
        value_enum,
        default_value_t = ColorChoice::Auto,
        value_name = "WHEN",
        help = "Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never"
    )]
    pub color: ColorChoice,

    #[command(subcommand)]
    pub command: Option<Command>,
}

/// `--color`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum ColorChoice {
    Auto,
    Always,
    Never,
}

/// The shells `fdo completions` writes a script for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum ShellArg {
    Bash,
    Zsh,
    Fish,
    Elvish,
}

/// `--view` of `fdo list`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum ViewArg {
    Today,
    Upcoming,
    Inbox,
    All,
    Done,
}

/// The subcommands.
#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Add a task, e.g. fdo add Fix login bug @work +backend p:h due:fri
    Add {
        #[arg(
            required = true,
            value_name = "TEXT",
            help = "The task in quick-add form; put -- before a word that starts with -"
        )]
        text: Vec<String>,

        /// Make it a subtask of this task
        #[arg(long, value_name = "ID", value_parser = parse_id)]
        parent: Option<ShortId>,

        /// The task's notes
        #[arg(long, value_name = "TEXT", conflicts_with = "edit_note")]
        note: Option<String>,

        /// Write the notes in your editor (general.editor, $VISUAL or $EDITOR)
        #[arg(long)]
        edit_note: bool,
    },

    /// Write a task's notes in your editor (edit --edit-note)
    Note {
        /// The task ID, e.g. 12
        #[arg(value_name = "ID", value_parser = parse_id)]
        id: ShortId,
    },

    /// Change a task, e.g. fdo edit 12 p:h due:fri +urgent -old @work
    Edit {
        /// The task ID, e.g. 12
        #[arg(value_name = "ID", value_parser = parse_id)]
        id: ShortId,

        #[arg(
            value_name = "MODIFIER",
            allow_hyphen_values = true,
            help = "Changes, e.g. p:h due:fri +urgent -old @work (options go first)"
        )]
        modifiers: Vec<String>,

        /// A new title
        #[arg(long, value_name = "TITLE")]
        title: Option<String>,

        /// New notes (empty clears them)
        #[arg(long, value_name = "TEXT", conflicts_with = "edit_note")]
        note: Option<String>,

        /// Write the notes in your editor (general.editor, $VISUAL or $EDITOR)
        #[arg(long)]
        edit_note: bool,

        /// Make it a subtask of this task
        #[arg(long, value_name = "ID", value_parser = parse_id, conflicts_with = "no_parent")]
        parent: Option<ShortId>,

        /// Make a subtask a top-level task
        #[arg(long)]
        no_parent: bool,
    },

    /// Mark tasks as done
    Done {
        /// The task IDs, e.g. 12 13
        #[arg(required = true, value_name = "ID", value_parser = parse_id)]
        ids: Vec<ShortId>,

        /// Also complete the tasks' open subtasks
        #[arg(long)]
        force: bool,
    },

    /// Mark done tasks as open again
    Reopen {
        /// The task IDs, e.g. 12 13
        #[arg(required = true, value_name = "ID", value_parser = parse_id)]
        ids: Vec<ShortId>,
    },

    /// Delete tasks
    #[command(visible_alias = "rm")]
    Delete {
        /// The task IDs, e.g. 12 13
        #[arg(required = true, value_name = "ID", value_parser = parse_id)]
        ids: Vec<ShortId>,

        /// Also delete the tasks' subtasks
        #[arg(long)]
        force: bool,
    },

    /// List tasks
    #[command(visible_alias = "ls")]
    List {
        #[arg(
            value_name = "FILTER",
            allow_hyphen_values = true,
            help = "Filter words, e.g. @work +urgent -old p:h by:fri is:done text (options go first)"
        )]
        filter: Vec<String>,

        /// Which view to list
        #[arg(long, value_enum, default_value_t = ViewArg::All)]
        view: ViewArg,
        /// Print JSON instead of a table
        #[arg(long)]
        json: bool,
    },

    /// List open tasks due today or earlier (list --view today)
    Today {
        #[arg(
            value_name = "FILTER",
            allow_hyphen_values = true,
            help = "Filter words, e.g. @work +urgent -old p:h by:fri is:done text (options go first)"
        )]
        filter: Vec<String>,
        /// Print JSON instead of a table
        #[arg(long)]
        json: bool,
    },

    /// List open tasks due after today, by date (list --view upcoming)
    Upcoming {
        #[arg(
            value_name = "FILTER",
            allow_hyphen_values = true,
            help = "Filter words, e.g. @work +urgent -old p:h by:fri is:done text (options go first)"
        )]
        filter: Vec<String>,
        /// Print JSON instead of a table
        #[arg(long)]
        json: bool,
    },

    /// List open top-level tasks with no project (list --view inbox)
    Inbox {
        #[arg(
            value_name = "FILTER",
            allow_hyphen_values = true,
            help = "Filter words, e.g. @work +urgent -old p:h by:fri is:done text (options go first)"
        )]
        filter: Vec<String>,
        /// Print JSON instead of a table
        #[arg(long)]
        json: bool,
    },

    /// Show one task in full: fields, subtasks and notes
    Show {
        /// The task ID, e.g. 12
        #[arg(value_name = "ID", value_parser = parse_id)]
        id: ShortId,
        /// Print JSON
        #[arg(long)]
        json: bool,
    },

    /// List projects with open tasks, and how many
    Projects {
        /// Print JSON
        #[arg(long)]
        json: bool,
    },

    /// List tags with open tasks, and how many
    Tags {
        /// Print JSON
        #[arg(long)]
        json: bool,
    },

    /// Rename projects
    Project {
        #[command(subcommand)]
        action: NameAction,
    },

    /// Rename tags
    Tag {
        #[command(subcommand)]
        action: NameAction,
    },

    /// Undo the last change
    Undo,

    /// Write every task and project as JSON, e.g. for a backup
    Export {
        /// Write to this file instead of stdout (replacing it)
        #[arg(short, long, value_name = "FILE")]
        output: Option<PathBuf>,

        /// Include deleted tasks and projects
        #[arg(long)]
        include_deleted: bool,
    },

    /// Read an export file into the list (newer edits win), or replace the
    /// list with it (--replace --yes)
    Import {
        /// The export file; - reads stdin
        #[arg(value_name = "FILE")]
        file: String,

        /// Make the list exactly the file: everything else is deleted
        #[arg(long)]
        replace: bool,

        /// Confirm --replace
        #[arg(long, requires = "replace")]
        yes: bool,
    },

    /// Print a shell completion script, e.g. fdo completions bash >
    /// ~/.local/share/bash-completion/completions/fdo
    Completions {
        #[arg(value_enum, value_name = "SHELL")]
        shell: ShellArg,
    },

    /// Print the man page (roff), e.g. fdo man > ~/.local/share/man/man1/fdo.1
    Man,

    /// Open the full-screen TUI (also plain fdo)
    Tui,

    /// Show, create, edit or check the config file
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
}

/// What `fdo config` does.
#[derive(Debug, Subcommand)]
pub(crate) enum ConfigAction {
    /// Show where the config file and the database are
    Path,

    /// Write a commented config file with the defaults
    Init {
        /// Replace the file if it exists
        #[arg(long)]
        force: bool,
    },

    /// Check the config file and list every problem
    Check,

    /// Open the config file in your editor (writing it first if missing),
    /// then check it
    Edit,
}

/// What `fdo project` and `fdo tag` do.
#[derive(Debug, Subcommand)]
pub(crate) enum NameAction {
    /// Rename it; if NEW already exists, the two are merged (undoable)
    Rename {
        /// The current name
        #[arg(value_name = "OLD")]
        old: String,

        /// The new name
        #[arg(value_name = "NEW")]
        new: String,
    },
}

/// Reads a task ID written as a bare number (`12`).
pub(crate) fn parse_id(text: &str) -> Result<ShortId, String> {
    Some(text)
        .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|t| t.parse().ok())
        .and_then(ShortId::new)
        .ok_or_else(|| "task IDs are numbers like 12".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_bare_numbers() {
        assert_eq!(parse_id("12"), Ok(ShortId::new(12).unwrap()));
        for bad in ["#12", "0", "-1", "abc", "1.5", "", "+3", " 4"] {
            assert_eq!(
                parse_id(bad),
                Err("task IDs are numbers like 12".to_string()),
                "{bad:?}"
            );
        }
    }

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("fdo").chain(args.iter().copied()))
    }

    #[test]
    fn filter_words_may_start_with_a_hyphen() {
        let filter = |args: &[&str]| match parse(args).unwrap().command {
            Some(Command::List { filter, .. } | Command::Today { filter, .. }) => filter,
            other => panic!("{args:?}: {other:?}"),
        };
        assert_eq!(filter(&["list", "@work", "-old"]), ["@work", "-old"]);
        assert_eq!(filter(&["list", "--view", "done", "-old"]), ["-old"]);
        assert_eq!(filter(&["today", "-old", "@work"]), ["-old", "@work"]);
        // Once the words start, everything after them is a word: options go
        // first (`list` refuses words that look like options).
        assert_eq!(
            filter(&["list", "-old", "--view", "done"]),
            ["-old", "--view", "done"]
        );
    }

    #[test]
    fn the_definition_is_valid() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }
}
