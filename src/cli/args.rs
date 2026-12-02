//! The command line: flags, subcommands and their arguments (clap derive).

use std::path::PathBuf;

use clap::{Parser, Subcommand};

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

    /// Don't print success messages (errors and warnings still print)
    #[arg(short, long, global = true)]
    pub quiet: bool,

    #[command(subcommand)]
    pub command: Option<Command>,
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
        #[arg(long, value_name = "TEXT")]
        note: Option<String>,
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

    /// Undo the last change
    Undo,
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

    #[test]
    fn the_definition_is_valid() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }
}
