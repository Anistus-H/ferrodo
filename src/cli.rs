//! The `fdo` command line: finds the database and the clock, then runs one
//! command through the service.

mod args;
mod commands;
mod config_commands;
mod docs;
pub(crate) mod editor;
mod files;
pub(crate) mod format;
pub(crate) mod output;
pub(crate) mod style;
mod table;

use std::ffi::OsString;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};

use clap::Parser;

use crate::clock;
use crate::config;
use crate::error::{Error, Result};
use crate::service::TaskService;
use crate::store::Store;
use crate::tui;
use args::{Cli, ColorChoice, Command};
use commands::Output;

/// Runs `fdo` and prints an error on stderr (its labels colored per
/// `--color`, stderr being a terminal, and `NO_COLOR`), returning the exit
/// code. Argument errors and `--help` / `--version` are handled by clap,
/// which exits by itself.
#[must_use]
pub fn run() -> std::process::ExitCode {
    let cli = Cli::parse();
    let no_color = std::env::var_os("NO_COLOR");
    let color = stream_color(cli.color, io::stderr().is_terminal(), no_color.as_deref());
    match main_with(cli) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            // Not eprintln!: it panics when stderr is closed.
            let report = style::error_report(&err.report(), color);
            let _ = writeln!(io::stderr().lock(), "{report}");
            std::process::ExitCode::from(err.exit_code())
        }
    }
}

/// Runs `fdo` with the process's arguments and environment, leaving the
/// error to the caller. Argument errors and `--help` / `--version` are
/// handled by clap, which exits by itself.
///
/// # Errors
///
/// Any error of the command; the caller prints it and exits with its code.
pub fn main() -> Result<()> {
    main_with(Cli::parse())
}

/// [`main`] for already parsed arguments.
fn main_with(cli: Cli) -> Result<()> {
    let command = match cli.command {
        None | Some(Command::Tui) => return tui(cli),
        Some(command) => command,
    };
    // These two need no database or config, so they work anywhere.
    let docs = match &command {
        Command::Completions { shell } => Some(docs::completions(*shell)),
        Command::Man => Some(docs::man_page()),
        _ => None,
    };
    if let Some(text) = docs {
        // `print` ends the output with a newline of its own.
        let text = text.trim_end_matches('\n').to_string();
        return commands::print(&mut io::stdout().lock(), &[text], "cannot write the output");
    }
    let config_path = config::config_path(
        cli.config,
        std::env::var_os(CONFIG_VAR),
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    );
    if let Command::Config { action } = command {
        let db = db_path(cli.db, std::env::var_os(DB_VAR)).ok();
        return config_commands::run(
            &action,
            &config_path,
            db,
            cli.quiet,
            &mut io::stdout().lock(),
        );
    }
    let config = config::load(&config_path)?;
    let mut service = open_service(cli.db, &config)?;
    let output = output_for(cli.quiet, cli.color, config.date_format.clone());
    commands::execute(
        command,
        &mut service,
        &output,
        &editor::ShellEditor::from_env(config.editor.zip(config_path.path)),
        &mut io::stdout().lock(),
        &mut io::stderr().lock(),
    )
}

/// Opens the TUI (plain `fdo`, or `fdo tui`). It needs a terminal on stdin
/// and stdout; that is checked before anything is read or created.
fn tui(cli: Cli) -> Result<()> {
    if !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
        return Err(Error::NotAllowed {
            reason: "the TUI needs a terminal; see 'fdo --help'".to_string(),
            hint: None,
        });
    }
    let config_path = config::config_path(
        cli.config,
        std::env::var_os(CONFIG_VAR),
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    );
    let config = config::load(&config_path)?;
    let mut service = open_service(cli.db, &config)?;
    let colored = stream_color(cli.color, true, std::env::var_os("NO_COLOR").as_deref());
    let truecolor = tui::theme::truecolor(std::env::var_os("COLORTERM").as_deref());
    let options = tui::Options {
        date_format: config.date_format.clone(),
        tz: jiff::tz::TimeZone::system(),
        theme: tui::theme::pick(colored, truecolor),
    };
    let editor = editor::ShellEditor::from_env(config.editor.zip(config_path.path));
    tui::run(&mut service, options, &editor)
}

/// The service over the database (`--db`, `FERRODO_DB` or the default
/// path) and the clock (`FERRODO_NOW`), warning first when the database is
/// on a Windows drive under WSL.
fn open_service(db: Option<PathBuf>, config: &config::Config) -> Result<TaskService> {
    let path = db_path(db, std::env::var_os(DB_VAR))?;
    let clock = clock::from_env()?;
    if let Ok(osrelease) = std::fs::read_to_string("/proc/sys/kernel/osrelease")
        && let Some(warning) = wsl_warning(&osrelease, &wsl_path(&path))
    {
        eprintln!("{warning}");
    }
    let store = Store::open(&path)?;
    Ok(TaskService::new(store, clock, config.settings()))
}

/// How to print: color per `--color` and `NO_COLOR` (spec §10.1), the
/// terminal's width when stdout is a terminal (80 if it can't be read), and
/// dates in `date_format`.
fn output_for(quiet: bool, color: ColorChoice, date_format: String) -> Output {
    let terminal = io::stdout().is_terminal();
    let color = stream_color(color, terminal, std::env::var_os("NO_COLOR").as_deref());
    let width = terminal.then(|| {
        terminal_size::terminal_size().map_or(80, |(terminal_size::Width(w), _)| usize::from(w))
    });
    Output {
        quiet,
        color,
        width,
        tz: jiff::tz::TimeZone::system(),
        date_format,
    }
}

/// Whether to color a stream: `--color always` / `never` as given; `auto`
/// when the stream is a terminal and `NO_COLOR` is unset or empty.
fn stream_color(
    choice: ColorChoice,
    is_terminal: bool,
    no_color: Option<&std::ffi::OsStr>,
) -> bool {
    match choice {
        ColorChoice::Always => true,
        ColorChoice::Never => false,
        ColorChoice::Auto => is_terminal && no_color.is_none_or(std::ffi::OsStr::is_empty),
    }
}

/// The base directory for user data (XDG Base Directory spec): an absolute
/// `XDG_DATA_HOME`, else `$HOME/.local/share`; `None` without an absolute
/// home. Done by hand instead of with the `directories` crate: ferrodo is
/// Linux-only, and that crate pulls in an MPL-2.0 dependency.
fn data_dir(xdg_data_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let absolute = |value: Option<OsString>| value.map(PathBuf::from).filter(|p| p.is_absolute());
    absolute(xdg_data_home).or_else(|| absolute(home).map(|home| home.join(".local/share")))
}

/// The variable that sets the database path when `--db` is not given.
const DB_VAR: &str = "FERRODO_DB";

/// The variable that sets the config file when `--config` is not given.
/// Read by fdo, not by clap, so an empty value counts as unset.
const CONFIG_VAR: &str = "FERRODO_CONFIG";

/// The database path: `--db`, else `FERRODO_DB` (an empty value counts as
/// unset, like `FERRODO_NOW`), else `<data dir>/ferrodo/ferrodo.db`
/// (`~/.local/share/ferrodo/ferrodo.db`). The variable is read here, not by
/// clap, which treats an empty value as a missing argument.
fn db_path(flag: Option<PathBuf>, env: Option<OsString>) -> Result<PathBuf> {
    if let Some(path) = flag.or_else(|| env.filter(|v| !v.is_empty()).map(PathBuf::from)) {
        return Ok(path);
    }
    let data = data_dir(std::env::var_os("XDG_DATA_HOME"), std::env::var_os("HOME"))
        .ok_or(Error::NoDataDir)?;
    Ok(data.join("ferrodo").join("ferrodo.db"))
}

/// Where `path` really is, for the WSL check: the deepest part of it that
/// exists, resolved (`..` and symlinks, so a data folder linked into
/// `/mnt/c/...` is seen), with the rest that doesn't exist yet appended.
fn wsl_path(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut existing = absolute.as_path();
    let mut rest = Vec::new();
    loop {
        if let Ok(real) = existing.canonicalize() {
            return rest.iter().rev().fold(real, |path, part| path.join(part));
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_os_string());
                existing = parent;
            }
            _ => return absolute,
        }
    }
}

/// Where to report a crash.
const ISSUES: &str = "https://github.com/Anistus-H/ferrodo/issues";

/// The text printed when `fdo` crashes: its version and where to report
/// it, then the panic message and where in the code it happened.
#[must_use]
pub fn crash_report(message: &str, location: Option<(&str, u32)>) -> String {
    let version = env!("CARGO_PKG_VERSION");
    let at = location.map_or_else(String::new, |(file, line)| format!(" (at {file}:{line})"));
    format!("fdo {version} crashed; please report at {ISSUES}\n{message}{at}")
}

/// Replaces Rust's panic output with [`crash_report`] on stderr. A panic
/// is a bug; the exit code stays Rust's 101.
pub fn install_crash_hook() {
    std::panic::set_hook(Box::new(|info| {
        let payload = info.payload();
        let message = payload
            .downcast_ref::<&str>()
            .map(|s| (*s).to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "(no message)".to_string());
        let location = info.location().map(|l| (l.file(), l.line()));
        // Not eprintln!: it panics again when stderr is closed.
        let mut stderr = io::stderr().lock();
        let _ = writeln!(stderr, "{}", crash_report(&message, location));
        // With RUST_BACKTRACE=1, the backtrace too, as Rust would print it.
        let backtrace = std::backtrace::Backtrace::capture();
        if backtrace.status() == std::backtrace::BacktraceStatus::Captured {
            let _ = writeln!(stderr, "{backtrace}");
        }
    }));
}

/// The warning for a database on a Windows drive under WSL (spec §14), given
/// the contents of `/proc/sys/kernel/osrelease` and the absolute path.
fn wsl_warning(osrelease: &str, db: &Path) -> Option<String> {
    let wsl = osrelease.to_lowercase().contains("microsoft");
    (wsl && db.starts_with("/mnt")).then(|| {
        format!(
            "warning: database is on a Windows drive ({}); SQLite locking is unreliable \
             there. Keep it on the Linux filesystem (e.g. ~/.local/share/ferrodo).",
            db.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const WSL: &str = "5.15.167.4-microsoft-standard-WSL2\n";

    #[test]
    fn wsl_path_follows_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("mnt");
        std::fs::create_dir(&real).unwrap();
        let link = dir.path().join("data");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        // The existing part is resolved; the missing tail is kept.
        let db = link.join("ferrodo").join("ferrodo.db");
        let resolved = wsl_path(&db);
        assert_eq!(
            resolved,
            real.canonicalize().unwrap().join("ferrodo/ferrodo.db")
        );
        // Nothing exists below the root: still absolute.
        assert!(wsl_path(Path::new("/nonexistent-fdo/x.db")).is_absolute());
    }

    #[test]
    fn stream_color_follows_choice_terminal_and_no_color() {
        use std::ffi::OsStr;
        assert!(stream_color(
            ColorChoice::Always,
            false,
            Some(OsStr::new("1"))
        ));
        assert!(!stream_color(ColorChoice::Never, true, None));
        assert!(stream_color(ColorChoice::Auto, true, None));
        assert!(!stream_color(
            ColorChoice::Auto,
            true,
            Some(OsStr::new("1"))
        ));
        assert!(stream_color(ColorChoice::Auto, true, Some(OsStr::new(""))));
        assert!(!stream_color(ColorChoice::Auto, false, None));
    }

    #[test]
    fn crash_report_names_where_to_report() {
        let version = env!("CARGO_PKG_VERSION");
        assert_eq!(
            crash_report("boom", Some(("src/x.rs", 7))),
            format!(
                "fdo {version} crashed; please report at \
                 https://github.com/Anistus-H/ferrodo/issues\nboom (at src/x.rs:7)"
            )
        );
        assert_eq!(
            crash_report("boom", None),
            format!(
                "fdo {version} crashed; please report at \
                 https://github.com/Anistus-H/ferrodo/issues\nboom"
            )
        );
    }

    #[test]
    fn wsl_warning_only_for_windows_drives_under_wsl() {
        let on_c = Path::new("/mnt/c/Users/me/ferrodo.db");
        assert_eq!(
            wsl_warning(WSL, on_c).as_deref(),
            Some(
                "warning: database is on a Windows drive (/mnt/c/Users/me/ferrodo.db); \
                 SQLite locking is unreliable there. Keep it on the Linux filesystem \
                 (e.g. ~/.local/share/ferrodo)."
            )
        );
        assert!(wsl_warning("4.4.0-19041-Microsoft", on_c).is_some());
        assert_eq!(wsl_warning("6.18.7-76061807-generic\n", on_c), None);
        assert_eq!(wsl_warning(WSL, Path::new("/home/me/ferrodo.db")), None);
        assert_eq!(wsl_warning(WSL, Path::new("/mnta/ferrodo.db")), None);
    }

    #[test]
    fn data_dir_follows_xdg() {
        let home = || Some(OsString::from("/home/me"));
        assert_eq!(
            data_dir(Some("/data".into()), home()),
            Some(PathBuf::from("/data"))
        );
        // Unset, empty or relative XDG_DATA_HOME falls back to ~/.local/share.
        for xdg in [None, Some("".into()), Some("relative/dir".into())] {
            assert_eq!(
                data_dir(xdg, home()),
                Some(PathBuf::from("/home/me/.local/share"))
            );
        }
        // No usable home: no default (the caller asks for --db).
        for home in [None, Some("".into()), Some("relative".into())] {
            assert_eq!(data_dir(None, home), None);
        }
    }

    #[test]
    fn db_path_prefers_the_flag_then_the_variable() {
        let flag = PathBuf::from("/tmp/flag.db");
        let env = Some(OsString::from("/tmp/env.db"));
        assert_eq!(db_path(Some(flag.clone()), env.clone()).unwrap(), flag);
        assert_eq!(db_path(None, env).unwrap(), PathBuf::from("/tmp/env.db"));
        for unset in [None, Some(OsString::new())] {
            assert!(
                db_path(None, unset)
                    .unwrap()
                    .ends_with("ferrodo/ferrodo.db")
            );
        }
    }
}
