//! `,`: the config file in the user's editor, applied on return (TUI PR 3).
//! The loop steps aside from the terminal while the editor runs; this makes
//! sure there is a file, then reads it back and rebuilds the theme, keys and
//! settings from it. A file with mistakes changes nothing.

use std::io;
use std::path::Path;

use super::notes::editor_failed;
use crate::cli::config_commands;
use crate::cli::files::through_links;
use crate::config::{self, Config, ConfigPath};
use crate::error::{Error, Result};
use crate::service::TaskService;
use crate::tui::action::Action;
use crate::tui::app::{App, Message, Options};
use crate::tui::keymap::Keymap;

/// Opens the config file with `editor` (writing it from the template first
/// when missing) and applies what comes back. Returns the config when it
/// was applied, so the loop can switch to its editor. Every outcome is a
/// message; only a terminal error from `editor` stops the TUI.
///
/// # Errors
///
/// The terminal errors `editor` returns.
pub(crate) fn edit_config(
    app: &mut App,
    service: &mut TaskService,
    keymap: &mut Keymap,
    path: &ConfigPath,
    editor: &mut dyn FnMut(&Path) -> io::Result<Result<()>>,
) -> io::Result<Option<Config>> {
    let Some(file) = path.path.clone() else {
        app.message = Some(Message::error(&Error::NoConfigDir));
        return Ok(None);
    };
    if !file.exists()
        && let Err(err) = config_commands::init(path, false)
    {
        app.message = Some(Message::error(&err));
        return Ok(None);
    }
    // The file itself, so an editor that saves by renaming keeps a link.
    if let Err(err) = editor(&through_links(&file))? {
        app.message = Some(editor_failed(&err));
        return Ok(None);
    }
    // Read back every time: the file may still be broken from last time,
    // or changed outside the TUI.
    match config::load(path) {
        Ok(config) if config == app.options.config => {
            app.message = Some(Message::info("config unchanged"));
            Ok(None)
        }
        Ok(config) => {
            app.message = Some(match apply(app, service, keymap, &config) {
                Ok(()) => Message::info("settings applied"),
                Err(err) => Message::error(&err),
            });
            Ok(Some(config))
        }
        Err(Error::Config { path, problems, .. }) => {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            );
            let first = problems
                .first()
                .map(ToString::to_string)
                .unwrap_or_default();
            let more = match problems.len() {
                0 | 1 => String::new(),
                n => format!(" (+{} more)", n - 1),
            };
            let fix = keymap
                .key_name(Action::EditConfig)
                .map(|key| format!(" · {key} to fix it"))
                .unwrap_or_default();
            app.message = Some(Message {
                text: format!("{name}:{first}{more}{fix}"),
                error: true,
            });
            Ok(None)
        }
        Err(err) => {
            app.message = Some(Message::error(&err));
            Ok(None)
        }
    }
}

/// Rebuilds the options, keys and service settings from `config`. The
/// session's own state (view, selection, search, toggles) stays; `[` and `]`
/// are forgotten only when the setting they override changed.
fn apply(
    app: &mut App,
    service: &mut TaskService,
    keymap: &mut Keymap,
    config: &Config,
) -> Result<()> {
    let old = &app.options;
    if old.sidebar != config.sidebar {
        app.sidebar_override = None;
    }
    if old.detail_pane != config.detail_pane
        || old.auto_detail_min_width != config.auto_detail_min_width
    {
        app.detail_override = None;
    }
    app.options = Options::new(config, old.look, old.tz.clone());
    *keymap = Keymap::new(&config.keys);
    app.help_len = keymap.help_lines().len();
    app.undo_key = keymap.key_name(Action::Undo);
    service.set_settings(config.settings());
    app.layout();
    app.reload(service)
}
