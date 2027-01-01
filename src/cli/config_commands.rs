//! `fdo config path`, `init`, `check` and `edit`. They run before the config is
//! loaded, so a broken file never stops them.

use std::io::Write;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use super::args::ConfigAction;
use super::commands::print;
use super::editor::ShellEditor;
use super::files::through_links;
use crate::config::{self, ConfigPath, DEFAULT_TEXT};
use crate::error::{Error, Result};

/// Runs `action` for the config file at `config` and the database at `db`
/// (`None` when there is no data directory). `quiet` hides only `init`'s
/// message: the other two print what was asked for.
///
/// # Errors
///
/// `init`: [`Error::NoConfigDir`], [`Error::Refused`] when the file exists
/// and `force` isn't given, [`Error::Io`]. `check`: every problem as one
/// [`Error::Config`], [`Error::ConfigNotFound`], [`Error::Io`].
pub(super) fn run(
    action: &ConfigAction,
    config: &ConfigPath,
    db: Option<PathBuf>,
    quiet: bool,
    out: &mut impl Write,
) -> Result<()> {
    let lines = match action {
        ConfigAction::Path => path(config, db),
        ConfigAction::Init { force } => {
            let file = init(config, *force)?;
            if quiet {
                return Ok(());
            }
            vec![format!("wrote {}", file.display())]
        }
        ConfigAction::Check => vec![check(config)?],
        ConfigAction::Edit => vec![edit(config)?],
    };
    print(out, &lines, "cannot write the output")
}

/// `config: <path>` (` (not found)` when missing) and `database: <path>`.
fn path(config: &ConfigPath, db: Option<PathBuf>) -> Vec<String> {
    let config = match &config.path {
        None => "config: (no config directory)".to_string(),
        Some(file) if file.exists() => format!("config: {}", file.display()),
        Some(file) => format!("config: {} (not found)", file.display()),
    };
    let db = db.map_or_else(
        || "database: (no data directory)".to_string(),
        |db| format!("database: {}", db.display()),
    );
    vec![config, db]
}

/// Writes [`DEFAULT_TEXT`] at the config path, creating its directories
/// (mode 0700, as for the data directory); returns the path. When the path
/// is a symlink (a dotfiles setup), the file it points to is written and the
/// link kept. Written to a temporary file in the same directory and then
/// renamed, so a reader never sees half a file; without `force`, the rename
/// refuses to replace a file, even one created meanwhile.
pub(crate) fn init(config: &ConfigPath, force: bool) -> Result<PathBuf> {
    let file = config.path.clone().ok_or(Error::NoConfigDir)?;
    let target = through_links(&file);
    let dir = target
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let io = |context: String| move |source| Error::Io { context, source };
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(io(format!(
            "cannot create the config directory {}",
            dir.display()
        )))?;
    let cannot_write = || format!("cannot write the config file {}", file.display());
    let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(io(cannot_write()))?;
    temp.write_all(DEFAULT_TEXT.as_bytes())
        .and_then(|()| temp.as_file().sync_all())
        .map_err(io(cannot_write()))?;
    let persisted = if force {
        temp.persist(&target)
    } else {
        temp.persist_noclobber(&target)
    };
    match persisted {
        Ok(_) => Ok(file),
        Err(err) if err.error.kind() == std::io::ErrorKind::AlreadyExists => Err(Error::Refused {
            reason: format!("{} already exists", file.display()),
            hint: "use --force to replace it",
        }),
        Err(err) => Err(Error::Io {
            context: cannot_write(),
            source: err.error,
        }),
    }
}

/// `fdo config edit`: the file in the editor (written from the template
/// first when missing), then [`check`]. The editor comes from the file when
/// it loads, else from the environment (a broken file must still open).
fn edit(config: &ConfigPath) -> Result<String> {
    let file = config.path.clone().ok_or(Error::NoConfigDir)?;
    if !file.exists() {
        init(config, false)?;
    }
    let configured = config::load(config)
        .ok()
        .and_then(|loaded| loaded.editor)
        .map(|editor| (editor, file.clone()));
    // The file itself, so an editor that saves by renaming keeps a link.
    ShellEditor::from_env(configured).edit_file(&through_links(&file))?;
    check(config)
}

/// `config ok: <path>`, or that there is no file and the defaults apply.
fn check(config: &ConfigPath) -> Result<String> {
    let Some(file) = &config.path else {
        return Ok("no config directory; using the defaults".to_string());
    };
    if !config.explicit && !file.exists() {
        return Ok(format!(
            "no config file at {}; using the defaults",
            file.display()
        ));
    }
    match config::load(config) {
        Ok(_) => Ok(format!("config ok: {}", file.display())),
        Err(Error::Config {
            path,
            problems,
            hint,
            ..
        }) => Err(Error::Config {
            path,
            problems,
            every: true,
            hint,
        }),
        Err(err) => Err(err),
    }
}
