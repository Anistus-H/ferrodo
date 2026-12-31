//! `fdo completions` and `fdo man`: generated from the command-line
//! definitions, so they always match `--help`.

use clap::CommandFactory;
use clap_complete::Shell;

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

#[cfg(test)]
mod tests {
    use super::*;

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
