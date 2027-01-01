//! The configuration file, `config.toml`: its settings and how it is checked.
//!
//! The file is parsed into a table that remembers where each key and value
//! is, then checked here, so every message is ferrodo's own and names the
//! line and column. An unknown section or key is an error (it is usually a
//! typo), with a suggestion when a known name is close.

use std::ffi::OsString;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use toml::Spanned;
use toml::de::{DeString, DeTable, DeValue};

use crate::error::{Error, Result};
use crate::service::Settings;

mod keys;
mod ui;

pub use keys::{ACTIONS, KeyCode, KeyPress, Keys, Sequence, parse_sequence, sequence_text};
pub use ui::{
    ACCENT_NAMES, Accent, BorderStyle, COLOR_NAMES, ColorKey, ColorValue, ConfirmDelete,
    DetailPane, ThemeName, parse_color,
};
use ui::{ANSI_NAMES, BORDERS, CONFIRM_DELETES, DETAIL_PANES, THEMES, parse_rgb};

/// The sections, and the settings each one holds, in the order they are
/// suggested in.
const SECTIONS: [(&str, &[&str]); 4] = [
    ("general", &["auto_complete_parent", "editor", "undo_depth"]),
    (
        "ui",
        &[
            "date_format",
            "show_done_subtasks",
            "theme",
            "accent",
            "borders",
            "sidebar",
            "detail_pane",
            "auto_detail_min_width",
            "confirm_delete",
        ],
    ),
    ("colors", &COLOR_NAMES),
    // Its keys are the actions (checked apart).
    ("keys", &[]),
];

/// `ui.date_format` when the file doesn't set it: `Oct 04`.
pub const DEFAULT_DATE_FORMAT: &str = "%b %d";

/// What `fdo config init` writes: every setting at its default, commented
/// out, so a user's file holds only what they changed.
pub const DEFAULT_TEXT: &str = r##"# ferrodo configuration. Each setting is shown at its default, commented out:
# remove the "# " in front of a setting to change it.
# 'fdo config check' checks this file.

[general]
# Complete a parent task when its last open subtask is completed.
# auto_complete_parent = false

# The editor for notes, e.g. "nano" or "code --wait". Empty: $VISUAL, then $EDITOR.
# editor = ""

# How many changes 'fdo undo' can go back, from 1 to 10000.
# undo_depth = 100

[ui]
# How due and done dates are shown (strftime, e.g. "%d/%m"). For other years,
# the year is added when the format has none.
# date_format = "%b %d"

# List done subtasks under their parent.
# show_done_subtasks = true

# The TUI's colours: "auto" (ferrodo-dark when the terminal shows 24-bit colour,
# else terminal), "ferrodo-dark", "ferrodo-light", "catppuccin-mocha",
# "tokyo-night" or "terminal" (your terminal's own 16 colours).
# theme = "auto"

# The TUI's accent colour; unset keeps the theme's. One of "steel-blue", "teal",
# "emerald", "violet", "rose", "amber", "ice", "orange", or "#rrggbb". For example:
#   accent = "teal"

# The TUI's box lines; unset keeps the theme's. One of "rounded", "plain",
# "thick", "double", "solid". For example:
#   borders = "thick"

# Start the TUI with the sidebar shown ("[" hides and shows it).
# sidebar = true

# When the TUI shows the detail pane: "auto" (when the screen is at least
# auto_detail_min_width columns), "always" or "never" ("]" hides and shows it).
# detail_pane = "auto"
# auto_detail_min_width = 110

# When deleting in the TUI asks first: "always", "with-subtasks" or "never".
# confirm_delete = "with-subtasks"

[colors]
# Replace single colours of the TUI's theme: a colour name ("red",
# "bright-blue", "gray", ...) or "#rrggbb". The names: background, panel,
# selection, border, text, muted, accent, overdue, today, priority_high,
# priority_med, priority_low, project, tag, success, error. For example:
#   overdue = "#e06c75"
#   project = "bright-cyan"

[keys]
# The TUI's keys, each at its default: remove the "# " in front of an action
# and change its keys. A key is a character ("j", "G", ","), a named key (enter,
# esc, tab, backtab, space, backspace, up, down, left, right, home, end, pageup,
# pagedown), either after "ctrl-" or "alt-", or several keys in a row ("g g").
# [] unbinds an action. ctrl-c always quits.
# move_down = ["j", "down"]
# move_up = ["k", "up"]
# top = ["g g", "home"]
# bottom = ["G", "end"]
# half_page_down = ["ctrl-d"]
# half_page_up = ["ctrl-u"]
# focus_left = ["h", "left"]
# focus_right = ["l", "right"]
# focus_next = ["tab"]
# focus_prev = ["backtab"]
# select = ["enter"]
# toggle_done = ["x"]
# add = ["a"]
# add_subtask = ["A"]
# edit = ["e"]
# edit_notes = ["n"]
# delete = ["d d"]
# cycle_priority = ["p"]
# indent = [">"]
# outdent = ["<"]
# undo = ["u"]
# search = ["/"]
# clear_search = ["esc"]
# view_1 = ["1"]
# view_2 = ["2"]
# view_3 = ["3"]
# view_4 = ["4"]
# view_5 = ["5"]
# pick_project = ["@"]
# pick_tag = ["+"]
# show_done = ["."]
# group_by_project = ["o"]
# show_tags = ["t"]
# toggle_sidebar = ["["]
# toggle_detail = ["]"]
# edit_config = [", ,"]
# help = ["?"]
# quit = ["q"]
"##;

/// The allowed `undo_depth` values.
const UNDO_DEPTH: std::ops::RangeInclusive<usize> = 1..=10_000;

/// The allowed `auto_detail_min_width` values.
const DETAIL_MIN_WIDTH: std::ops::RangeInclusive<u16> = 40..=1000;

/// The settings, with their defaults when the file doesn't set them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// `general.auto_complete_parent`: complete a parent when its last open
    /// subtask is completed.
    pub auto_complete_parent: bool,
    /// `general.editor`: the editor command for notes; `None` when empty or
    /// blank, so `$VISUAL` and `$EDITOR` decide.
    pub editor: Option<String>,
    /// `general.undo_depth`: how many operations `undo` can go back.
    pub undo_depth: usize,
    /// `ui.date_format`: the strftime format due and done dates are shown in.
    pub date_format: String,
    /// `ui.show_done_subtasks`: list done subtasks under their parent.
    pub show_done_subtasks: bool,
    /// `ui.theme`: the TUI's colours.
    pub theme: ThemeName,
    /// `ui.accent`: the TUI's accent; `None` keeps the theme's.
    pub accent: Option<Accent>,
    /// `ui.borders`: the TUI's box lines; `None` keeps the theme's.
    pub borders: Option<BorderStyle>,
    /// `ui.sidebar`: whether the TUI starts with the sidebar shown.
    pub sidebar: bool,
    /// `ui.detail_pane`: when the TUI shows the detail pane.
    pub detail_pane: DetailPane,
    /// `ui.auto_detail_min_width`: with `detail_pane = "auto"`, the
    /// narrowest screen that still shows it.
    pub auto_detail_min_width: u16,
    /// `ui.confirm_delete`: when deleting in the TUI asks first.
    pub confirm_delete: ConfirmDelete,
    /// `[colors]`: colours that replace the theme's, in file order.
    pub colors: Vec<(ColorKey, ColorValue)>,
    /// `[keys]`: every TUI action's keys.
    pub keys: Keys,
}

impl Default for Config {
    fn default() -> Self {
        let settings = Settings::default();
        Self {
            auto_complete_parent: settings.auto_complete_parent,
            editor: None,
            undo_depth: settings.undo_depth,
            date_format: DEFAULT_DATE_FORMAT.to_string(),
            show_done_subtasks: settings.show_done_subtasks,
            theme: ThemeName::Auto,
            accent: None,
            borders: None,
            sidebar: true,
            detail_pane: DetailPane::Auto,
            auto_detail_min_width: 110,
            confirm_delete: ConfirmDelete::WithSubtasks,
            colors: Vec::new(),
            keys: Keys::default(),
        }
    }
}

/// One mistake in the file, at a line and column (both from 1; the column
/// counts characters).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.line, self.column, self.message)
    }
}

/// Where the config file is, and whether the user named it (`--config` or
/// `FERRODO_CONFIG`) rather than it being the default location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigPath {
    /// `None` when there is no default location (no usable home).
    pub path: Option<PathBuf>,
    pub explicit: bool,
}

/// The config file: `flag` (`--config`), else `env` (`FERRODO_CONFIG`; empty
/// counts as unset), else `config.toml` in `ferrodo/` under an absolute
/// `xdg_config_home`, else under `home/.config`.
#[must_use]
pub fn config_path(
    flag: Option<PathBuf>,
    env: Option<OsString>,
    xdg_config_home: Option<OsString>,
    home: Option<OsString>,
) -> ConfigPath {
    if let Some(path) = flag.or_else(|| env.filter(|v| !v.is_empty()).map(PathBuf::from)) {
        return ConfigPath {
            path: Some(path),
            explicit: true,
        };
    }
    let absolute = |value: Option<OsString>| value.map(PathBuf::from).filter(|p| p.is_absolute());
    let dir = absolute(xdg_config_home).or_else(|| absolute(home).map(|home| home.join(".config")));
    ConfigPath {
        path: dir.map(|dir| dir.join("ferrodo").join("config.toml")),
        explicit: false,
    }
}

/// The settings from the file at `path`: the defaults when there is no file
/// at the default location.
///
/// # Errors
///
/// [`Error::ConfigNotFound`] when a file the user named is missing,
/// [`Error::Io`] when it can't be read or isn't UTF-8, and [`Error::Config`]
/// with every problem in it.
pub fn load(path: &ConfigPath) -> Result<Config> {
    let Some(file) = &path.path else {
        return Ok(Config::default());
    };
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound && !path.explicit => {
            return Ok(Config::default());
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            return Err(Error::ConfigNotFound { path: file.clone() });
        }
        Err(source) => {
            return Err(Error::Io {
                context: format!("cannot read the config file {}", file.display()),
                source,
            });
        }
    };
    Config::parse(&text).map_err(|problems| {
        // A file named with --config or FERRODO_CONFIG is named in the hint
        // too, or `fdo config check` would check the default one.
        let check = if path.explicit {
            check_command(file)
        } else {
            "fdo config check".to_string()
        };
        let what = if problems.len() > 1 {
            "see every problem"
        } else {
            "check it"
        };
        Error::Config {
            path: file.clone(),
            problems,
            every: false,
            hint: format!("run '{check}' to {what}"),
        }
    })
}

/// `fdo --config <file> config check`, with the path in double quotes (and
/// `\`, `"`, `$` and `` ` `` escaped) unless it is plain enough to paste
/// into a shell as it is.
fn check_command(file: &Path) -> String {
    let text = file.display().to_string();
    let plain = text
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-+,:@%=".contains(c));
    let shown = if plain {
        text
    } else {
        let mut quoted = String::from("\"");
        for c in text.chars() {
            if matches!(c, '\\' | '"' | '$' | '`') {
                quoted.push('\\');
            }
            quoted.push(c);
        }
        quoted.push('"');
        quoted
    };
    format!("fdo --config {shown} config check")
}

impl Config {
    /// The settings in `text`, a whole `config.toml`.
    ///
    /// # Errors
    ///
    /// Every problem in the file, in file order. A TOML syntax error is
    /// reported alone, since the rest of the file can't be read reliably.
    pub fn parse(text: &str) -> Result<Config, Vec<Problem>> {
        // Some editors start a UTF-8 file with a byte-order mark; skipping
        // it keeps line 1's columns right.
        let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
        let table = DeTable::parse(text).map_err(|err| {
            let offset = err.span().map_or(0, |span| span.start);
            vec![problem(text, offset, syntax_message(err.message()))]
        })?;
        let mut checker = Checker {
            config: Config::default(),
            found: Vec::new(),
            bound: Vec::new(),
        };
        for (key, value) in table.get_ref() {
            checker.top(key, value);
        }
        checker.key_conflicts();
        if checker.found.is_empty() {
            return Ok(checker.config);
        }
        // The table's keys are sorted by name, not by where they are.
        checker.found.sort_by_key(|(offset, _)| *offset);
        Err(checker
            .found
            .into_iter()
            .map(|(offset, message)| problem(text, offset, message))
            .collect())
    }

    /// The settings the service uses.
    #[must_use]
    pub fn settings(&self) -> Settings {
        Settings {
            undo_depth: self.undo_depth,
            auto_complete_parent: self.auto_complete_parent,
            show_done_subtasks: self.show_done_subtasks,
        }
    }
}

/// Walks the parsed table, filling in the settings and noting problems by
/// byte offset.
struct Checker {
    config: Config,
    found: Vec<(usize, String)>,
    /// The actions `[keys]` binds, with where their value is.
    bound: Vec<(&'static str, usize)>,
}

type Key<'i> = Spanned<DeString<'i>>;
type Value<'i> = Spanned<DeValue<'i>>;

impl Checker {
    fn report(&mut self, offset: usize, message: String) {
        self.found.push((offset, message));
    }

    /// A key at the top of the file: a section, or a misplaced setting.
    fn top(&mut self, key: &Key<'_>, value: &Value<'_>) {
        let name = key.get_ref().as_ref();
        let at = key.span().start;
        if let Some((section, _)) = SECTIONS.iter().find(|(section, _)| *section == name) {
            match value.get_ref() {
                DeValue::Table(table) => {
                    for (key, value) in table {
                        self.setting(section, key, value);
                    }
                }
                _ => self.report(at, format!("[{section}] must be a section")),
            }
        } else if let Some(home) = section_of(name) {
            self.report(at, format!("{name:?} belongs in [{home}]"));
        } else if value.get_ref().is_table() {
            let names = SECTIONS.map(|(section, _)| section);
            let message = match closest(name, &names) {
                Some(near) => format!(
                    "unknown section [{}] (did you mean [{near}]?)",
                    name.escape_debug()
                ),
                None => format!("unknown section [{}]", name.escape_debug()),
            };
            self.report(at, message);
        } else {
            self.report(
                at,
                format!("unknown key {name:?} (settings go in [general] or [ui])"),
            );
        }
    }

    /// A key inside `section`.
    fn setting(&mut self, section: &str, key: &Key<'_>, value: &Value<'_>) {
        if section == "keys" {
            self.binding(key, value);
            return;
        }
        let name = key.get_ref().as_ref();
        let own = SECTIONS
            .iter()
            .find(|(s, _)| *s == section)
            .map_or(&[][..], |(_, keys)| keys);
        if !own.contains(&name) {
            let at = key.span().start;
            let message = if let Some(home) = section_of(name) {
                format!("{name:?} belongs in [{home}]")
            } else if let Some(near) = closest(name, own) {
                format!("unknown key {name:?} in [{section}] (did you mean {near:?}?)")
            } else if let Some((near, home)) = closest_elsewhere(name, section) {
                format!("unknown key {name:?} in [{section}] (did you mean {near:?} in [{home}]?)")
            } else {
                format!("unknown key {name:?} in [{section}]")
            };
            self.report(at, message);
            return;
        }
        let at = value.span().start;
        let value = value.get_ref();
        if section == "colors" {
            self.color(at, name, value);
            return;
        }
        match name {
            "auto_complete_parent" | "show_done_subtasks" | "sidebar" => match value.as_bool() {
                Some(on) if name == "auto_complete_parent" => {
                    self.config.auto_complete_parent = on;
                }
                Some(on) if name == "sidebar" => self.config.sidebar = on,
                Some(on) => self.config.show_done_subtasks = on,
                None => self.report(at, format!("{name} must be true or false")),
            },
            "theme"
            | "accent"
            | "borders"
            | "detail_pane"
            | "auto_detail_min_width"
            | "confirm_delete" => self.tui_setting(at, name, value),
            "undo_depth" => {
                let depth = whole(value)
                    .and_then(|int| usize::try_from(int).ok())
                    .filter(|depth| UNDO_DEPTH.contains(depth));
                match depth {
                    Some(depth) => self.config.undo_depth = depth,
                    None => self.report(
                        at,
                        format!(
                            "undo_depth must be a whole number from {} to {}",
                            UNDO_DEPTH.start(),
                            UNDO_DEPTH.end()
                        ),
                    ),
                }
            }
            "editor" => match value.as_str() {
                Some(editor) => {
                    self.config.editor = (!editor.trim().is_empty()).then(|| editor.to_string());
                }
                None => self.report(
                    at,
                    "editor must be a string, e.g. \"nano\" or \"code --wait\"".to_string(),
                ),
            },
            "date_format" => match value.as_str() {
                Some(format) => match date_format_problem(format) {
                    None => self.config.date_format = format.to_string(),
                    Some(message) => self.report(at, message),
                },
                None => self.report(
                    at,
                    "date_format must be a string, e.g. \"%b %d\"".to_string(),
                ),
            },
            _ => unreachable!("every known setting is handled"),
        }
    }

    /// The TUI's look and layout settings in `[ui]` (the name is known).
    fn tui_setting(&mut self, at: usize, name: &str, value: &DeValue<'_>) {
        match name {
            "theme" => {
                if let Some(theme) = self.choice(at, name, value, &THEMES) {
                    self.config.theme = theme;
                }
            }
            "borders" => {
                if let Some(borders) = self.choice(at, name, value, &BORDERS) {
                    self.config.borders = Some(borders);
                }
            }
            "detail_pane" => {
                if let Some(pane) = self.choice(at, name, value, &DETAIL_PANES) {
                    self.config.detail_pane = pane;
                }
            }
            "confirm_delete" => {
                if let Some(confirm) = self.choice(at, name, value, &CONFIRM_DELETES) {
                    self.config.confirm_delete = confirm;
                }
            }
            "accent" => self.accent(at, value),
            "auto_detail_min_width" => {
                let width = whole(value)
                    .and_then(|int| u16::try_from(int).ok())
                    .filter(|width| DETAIL_MIN_WIDTH.contains(width));
                match width {
                    Some(width) => self.config.auto_detail_min_width = width,
                    None => self.report(
                        at,
                        format!(
                            "auto_detail_min_width must be a whole number from {} to {}",
                            DETAIL_MIN_WIDTH.start(),
                            DETAIL_MIN_WIDTH.end()
                        ),
                    ),
                }
            }
            _ => unreachable!("every TUI setting is handled"),
        }
    }

    /// An action's keys in `[keys]`: a key sequence or a list of them.
    fn binding(&mut self, key: &Key<'_>, value: &Value<'_>) {
        let name = key.get_ref().as_ref();
        let Some(&(action, _)) = ACTIONS.iter().find(|(action, _)| *action == name) else {
            let names: Vec<&str> = ACTIONS.iter().map(|(action, _)| *action).collect();
            let near = closest(name, &names)
                .map(|near| format!(" (did you mean {near:?}?)"))
                .unwrap_or_default();
            self.report(
                key.span().start,
                format!("unknown action {name:?} in [keys]{near}"),
            );
            return;
        };
        let at = value.span().start;
        let wrong = format!("{action} must be a key or a list of keys, e.g. [\"q\"]");
        let texts: Vec<(usize, &str)> = match value.get_ref() {
            DeValue::String(_) => value
                .get_ref()
                .as_str()
                .map(|t| (at, t))
                .into_iter()
                .collect(),
            DeValue::Array(items) => {
                let texts: Option<Vec<_>> = items
                    .iter()
                    .map(|item| item.get_ref().as_str().map(|t| (item.span().start, t)))
                    .collect();
                let Some(texts) = texts else {
                    self.report(at, wrong);
                    return;
                };
                texts
            }
            _ => {
                self.report(at, wrong);
                return;
            }
        };
        let ctrl_c = KeyPress {
            code: KeyCode::Char('c'),
            ctrl: true,
            alt: false,
        };
        let mut sequences: Vec<Sequence> = Vec::new();
        for (offset, text) in texts {
            match parse_sequence(text) {
                Ok(sequence) if sequence.contains(&ctrl_c) => {
                    self.report(offset, "ctrl-c always quits and can't be bound".to_string());
                }
                // The TUI waits for one more key after the first, no more.
                Ok(sequence) if sequence.len() > 2 => {
                    let count = sequence.len();
                    self.report(
                        offset,
                        format!("{text:?} has {count} keys; a sequence can have at most two"),
                    );
                }
                Ok(sequence) if !sequences.contains(&sequence) => sequences.push(sequence),
                Ok(_) => {}
                Err(message) => self.report(offset, message),
            }
        }
        self.config.keys.set(action, sequences);
        self.bound.push((action, at));
    }

    /// Bindings that can't all work: reported at the action set later in
    /// the file.
    fn key_conflicts(&mut self) {
        let at = |bound: &[(&str, usize)], action: &str| {
            bound.iter().find(|(a, _)| *a == action).map(|(_, at)| *at)
        };
        for (first, second, key) in keys::conflicts(&self.config.keys) {
            let (here, other, offset) = match (at(&self.bound, first), at(&self.bound, second)) {
                (Some(f), Some(s)) if f > s => (first, second, f),
                (_, Some(s)) => (second, first, s),
                (Some(f), None) => (first, second, f),
                (None, None) => continue,
            };
            let short = parse_sequence(&key).unwrap_or_default();
            let owns = |action: &str| self.config.keys.get(action).contains(&short);
            let message = if owns(here) && owns(other) {
                format!("{key:?} is bound to both {here} and {other}")
            } else {
                let (owner, longer_action) = if owns(here) {
                    (here, other)
                } else {
                    (other, here)
                };
                let longer = self
                    .config
                    .keys
                    .get(longer_action)
                    .iter()
                    .find(|seq| seq.len() > short.len() && seq.starts_with(&short))
                    .map(|seq| sequence_text(seq))
                    .unwrap_or_default();
                format!("{key:?} ({owner}) is the start of {longer:?} ({longer_action})")
            };
            self.report(offset, message);
        }
    }

    /// A value that must be one of `options`' names.
    fn choice<T: Copy>(
        &mut self,
        at: usize,
        name: &str,
        value: &DeValue<'_>,
        options: &[(&'static str, T)],
    ) -> Option<T> {
        let names: Vec<&str> = options.iter().map(|(option, _)| *option).collect();
        let list = names.join(", ");
        let Some(text) = value.as_str() else {
            self.report(at, format!("{name} must be a string, one of {list}"));
            return None;
        };
        if let Some((_, found)) = options.iter().find(|(option, _)| *option == text) {
            return Some(*found);
        }
        let near = closest(text, &names)
            .map(|near| format!(" (did you mean {near:?}?)"))
            .unwrap_or_default();
        self.report(at, format!("{name} {text:?} is not one of {list}{near}"));
        None
    }

    /// `ui.accent`: a named accent or `#rrggbb`.
    fn accent(&mut self, at: usize, value: &DeValue<'_>) {
        let list = format!("{}, or a colour like \"#6c9fd8\"", ACCENT_NAMES.join(", "));
        let Some(text) = value.as_str() else {
            self.report(at, format!("accent must be a string, one of {list}"));
            return;
        };
        let accent = ACCENT_NAMES
            .iter()
            .find(|name| **name == text)
            .map(|name| Accent::Named(name))
            .or_else(|| parse_rgb(text).map(|(r, g, b)| Accent::Rgb(r, g, b)));
        match accent {
            Some(accent) => self.config.accent = Some(accent),
            None => self.report(at, format!("accent {text:?} is not one of {list}")),
        }
    }

    /// A `[colors]` setting (its name is known).
    fn color(&mut self, at: usize, name: &str, value: &DeValue<'_>) {
        let names: Vec<&str> = ANSI_NAMES.iter().map(|(color, _)| *color).collect();
        let list = format!("{}, or \"#rrggbb\"", names.join(", "));
        let key = COLOR_NAMES
            .iter()
            .position(|known| *known == name)
            .map(|i| ColorKey::ALL[i]);
        match (key, value.as_str().map(|text| (text, parse_color(text)))) {
            (Some(key), Some((_, Some(color)))) => self.config.colors.push((key, color)),
            (_, Some((text, None))) => {
                self.report(at, format!("{name} {text:?} is not a colour: use {list}"));
            }
            _ => self.report(at, format!("{name} must be a string: {list}")),
        }
    }
}

/// A TOML integer as an `i64`, if it is one.
fn whole(value: &DeValue<'_>) -> Option<i64> {
    value
        .as_integer()
        .and_then(|int| i64::from_str_radix(int.as_str(), int.radix()).ok())
}

/// A setting of another section close to `name`, with its section.
fn closest_elsewhere(name: &str, section: &str) -> Option<(&'static str, &'static str)> {
    SECTIONS
        .iter()
        .filter(|(other, _)| *other != section)
        .find_map(|(other, keys)| closest(name, keys).map(|near| (near, *other)))
}

/// The toml crate's syntax message without its `, expected nothing` tail,
/// which says nothing to a reader.
fn syntax_message(message: &str) -> String {
    let message = message.trim();
    message
        .strip_suffix(", expected nothing")
        .unwrap_or(message)
        .to_string()
}

/// The section a setting belongs in, if `name` is a setting.
fn section_of(name: &str) -> Option<&'static str> {
    SECTIONS
        .iter()
        .find(|(_, keys)| keys.contains(&name))
        .map(|(section, _)| *section)
}

/// What's wrong with a `date_format`, judged by formatting a sample date.
fn date_format_problem(format: &str) -> Option<String> {
    let shown = format.escape_debug();
    match jiff::fmt::strtime::format(format, jiff::civil::date(2026, 10, 4)) {
        Err(_) => Some(format!(
            "date_format \"{shown}\" is not a date format (see strftime; dates have no time of day)"
        )),
        Ok(text) if text.is_empty() => Some(format!("date_format \"{shown}\" prints nothing")),
        Ok(text) if text.chars().any(char::is_control) => {
            Some(format!("date_format \"{shown}\" prints control characters"))
        }
        Ok(_) => None,
    }
}

/// The first of `names` nearest to `name`, case ignored: at most one edit
/// per three letters of the candidate, from one to two (so a short name like
/// `tag` isn't suggested for any three letters).
fn closest<'a>(name: &str, names: &[&'a str]) -> Option<&'a str> {
    names
        .iter()
        .map(|candidate| (distance(name, candidate), *candidate))
        .filter(|(edits, candidate)| *edits <= (candidate.chars().count() / 3).clamp(1, 2))
        .min_by_key(|(edits, _)| *edits)
        .map(|(_, candidate)| candidate)
}

/// The Levenshtein distance between `a` and `b`, case ignored.
fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.to_lowercase().chars().collect();
    let b: Vec<char> = b.to_lowercase().chars().collect();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut current = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let replace = previous[j] + usize::from(ca != cb);
            current.push(replace.min(previous[j + 1] + 1).min(current[j] + 1));
        }
        previous = current;
    }
    previous[b.len()]
}

/// A problem at byte `offset` of `text`.
fn problem(text: &str, offset: usize, message: String) -> Problem {
    let before = text.get(..offset).unwrap_or(text);
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    Problem {
        line: before.matches('\n').count() + 1,
        column: before[line_start..].chars().count() + 1,
        message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each problem of `text` as printed, or nothing when it's fine.
    fn problems(text: &str) -> Vec<String> {
        match Config::parse(text) {
            Ok(_) => Vec::new(),
            Err(problems) => problems.iter().map(ToString::to_string).collect(),
        }
    }

    fn parsed(text: &str) -> Config {
        Config::parse(text).unwrap()
    }

    fn path_of(
        flag: Option<&str>,
        env: Option<&str>,
        xdg: Option<&str>,
        home: Option<&str>,
    ) -> ConfigPath {
        config_path(
            flag.map(PathBuf::from),
            env.map(OsString::from),
            xdg.map(OsString::from),
            home.map(OsString::from),
        )
    }

    #[test]
    fn config_path_order() {
        let found = |path: &str, explicit| ConfigPath {
            path: Some(PathBuf::from(path)),
            explicit,
        };
        let all = path_of(
            Some("/f.toml"),
            Some("/e.toml"),
            Some("/xdg"),
            Some("/home/me"),
        );
        assert_eq!(all, found("/f.toml", true));
        assert_eq!(
            path_of(None, Some("/e.toml"), Some("/xdg"), Some("/home/me")),
            found("/e.toml", true)
        );
        // An empty variable counts as unset.
        assert_eq!(
            path_of(None, Some(""), Some("/xdg"), Some("/home/me")),
            found("/xdg/ferrodo/config.toml", false)
        );
        // A relative or empty XDG_CONFIG_HOME falls back to ~/.config.
        for xdg in [None, Some(""), Some("relative")] {
            assert_eq!(
                path_of(None, None, xdg, Some("/home/me")),
                found("/home/me/.config/ferrodo/config.toml", false)
            );
        }
        for home in [None, Some(""), Some("relative")] {
            assert_eq!(
                path_of(None, None, None, home),
                ConfigPath {
                    path: None,
                    explicit: false
                }
            );
        }
    }

    #[test]
    fn load_missing_files() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("config.toml");
        let default = ConfigPath {
            path: Some(missing.clone()),
            explicit: false,
        };
        assert_eq!(load(&default).unwrap(), Config::default());
        let none = ConfigPath {
            path: None,
            explicit: false,
        };
        assert_eq!(load(&none).unwrap(), Config::default());
        let explicit = ConfigPath {
            path: Some(missing.clone()),
            explicit: true,
        };
        let err = load(&explicit).unwrap_err();
        assert!(matches!(err, Error::ConfigNotFound { .. }), "{err:?}");
        assert_eq!(err.exit_code(), 1);
        assert_eq!(
            err.report(),
            format!(
                "error: config file {} not found\n\
                 hint: check --config and FERRODO_CONFIG, or create it with 'fdo config init'",
                missing.display()
            )
        );
    }

    #[test]
    fn load_reads_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        std::fs::write(&file, "[general]\nundo_depth = 3\n").unwrap();
        let path = ConfigPath {
            path: Some(file),
            explicit: false,
        };
        assert_eq!(load(&path).unwrap().undo_depth, 3);
    }

    #[test]
    fn load_reports_problems() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        std::fs::write(&file, "[ui]\nsidebr = 1\nzz = 2\n").unwrap();
        let path = ConfigPath {
            path: Some(file.clone()),
            explicit: false,
        };
        let err = load(&path).unwrap_err();
        assert_eq!(err.exit_code(), 1);
        let shown = file.display();
        assert_eq!(
            err.report(),
            format!(
                "error: {shown}:2:1: unknown key \"sidebr\" in [ui] (did you mean \"sidebar\"?)\n\
                 hint: run 'fdo config check' to see every problem"
            )
        );
        let Error::Config {
            path: file_path,
            problems,
            hint,
            ..
        } = err
        else {
            panic!("not a config error");
        };
        let every = Error::Config {
            path: file_path,
            problems,
            every: true,
            hint,
        };
        assert_eq!(
            every.report(),
            format!(
                "error: {shown}:2:1: unknown key \"sidebr\" in [ui] (did you mean \"sidebar\"?)\n\
                 error: {shown}:3:1: unknown key \"zz\" in [ui]"
            )
        );
        // One problem: the hint says so.
        std::fs::write(&file, "[ui]\nsidebr = 1\n").unwrap();
        assert_eq!(
            load(&path).unwrap_err().hint(),
            Some("run 'fdo config check' to check it")
        );
    }

    #[test]
    fn named_file_hint_names_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("my config.toml");
        std::fs::write(&file, "[ui]\nsidebr = 1\n").unwrap();
        let path = ConfigPath {
            path: Some(file.clone()),
            explicit: true,
        };
        let hint = load(&path).unwrap_err().hint().map(str::to_string);
        assert_eq!(
            hint.as_deref(),
            Some(
                format!(
                    "run 'fdo --config \"{}\" config check' to check it",
                    file.display()
                )
                .as_str()
            )
        );
        assert_eq!(
            check_command(Path::new("/a/c.toml")),
            "fdo --config /a/c.toml config check"
        );
        assert_eq!(
            check_command(Path::new("/a/$x\"y.toml")),
            "fdo --config \"/a/\\$x\\\"y.toml\" config check"
        );
    }

    #[test]
    fn unreadable_file_is_an_io_error() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        std::fs::write(&file, b"[ui]\ndate_format = \"\xff\"\n").unwrap();
        let path = ConfigPath {
            path: Some(file.clone()),
            explicit: false,
        };
        let err = load(&path).unwrap_err();
        assert!(matches!(err, Error::Io { .. }), "{err:?}");
        assert!(
            err.report().starts_with(&format!(
                "error: cannot read the config file {}: ",
                file.display()
            )),
            "{}",
            err.report()
        );
    }

    #[test]
    fn default_text_is_the_defaults() {
        assert_eq!(parsed(DEFAULT_TEXT), Config::default());
        // Uncommenting every setting changes nothing either.
        let mut uncommented = String::new();
        for line in DEFAULT_TEXT.lines() {
            let setting = line
                .strip_prefix("# ")
                .filter(|rest| rest.contains(" = ") && rest.starts_with(char::is_lowercase));
            uncommented.push_str(setting.unwrap_or(line));
            uncommented.push('\n');
        }
        let settings = uncommented
            .lines()
            .filter(|line| !line.starts_with('#') && line.contains(" = "))
            .count();
        assert_eq!(settings, 48, "{uncommented}");
        assert_eq!(parsed(&uncommented), Config::default());
    }

    #[test]
    fn template_lists_every_key_at_its_default() {
        let keys = DEFAULT_TEXT
            .split_once("\n[keys]\n")
            .map(|(_, keys)| keys)
            .unwrap();
        let listed: Vec<&str> = keys
            .lines()
            .filter_map(|line| line.strip_prefix("# "))
            .filter(|line| line.contains(" = ["))
            .collect();
        let names: Vec<&str> = listed
            .iter()
            .filter_map(|line| line.split_once(" = ").map(|(name, _)| name))
            .collect();
        let actions: Vec<&str> = ACTIONS.iter().map(|(action, _)| *action).collect();
        assert_eq!(names, actions);
        for (line, (action, defaults)) in listed.iter().zip(ACTIONS) {
            let quoted: Vec<String> = defaults.iter().map(|key| format!("{key:?}")).collect();
            assert_eq!(*line, format!("{action} = [{}]", quoted.join(", ")));
        }
    }

    #[test]
    fn empty_text_gives_defaults() {
        assert_eq!(parsed(""), Config::default());
        assert_eq!(parsed("# only a comment\n\n"), Config::default());
        let defaults = Config::default();
        assert!(!defaults.auto_complete_parent);
        assert_eq!(defaults.editor, None);
        assert_eq!(defaults.undo_depth, 100);
        assert_eq!(defaults.date_format, "%b %d");
        assert!(defaults.show_done_subtasks);
    }

    #[test]
    fn every_setting_is_read() {
        let config = parsed(
            "[general]\nauto_complete_parent = true\neditor = \"code --wait\"\nundo_depth = 7\n\
             [ui]\ndate_format = \"%d/%m\"\nshow_done_subtasks = false\n",
        );
        assert_eq!(
            config,
            Config {
                auto_complete_parent: true,
                editor: Some("code --wait".to_string()),
                undo_depth: 7,
                date_format: "%d/%m".to_string(),
                show_done_subtasks: false,
                ..Config::default()
            }
        );
        assert_eq!(
            config.settings(),
            Settings {
                undo_depth: 7,
                auto_complete_parent: true,
                show_done_subtasks: false,
            }
        );
        assert_eq!(parsed("[general]\neditor = \"  \"\n").editor, None);
        assert_eq!(parsed("[general]\neditor = \"\"\n").editor, None);
    }

    #[test]
    fn syntax_error_has_a_position() {
        let found = problems("[general]\nundo_depth = \n");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with("2:"), "{found:?}");
        assert!(!found[0].contains('\n'), "{found:?}");
    }

    #[test]
    fn unknown_section_and_keys() {
        assert_eq!(
            problems("[uii]\n"),
            ["1:2: unknown section [uii] (did you mean [ui]?)"]
        );
        assert_eq!(
            problems("[ui]\nwallpaper = true\n"),
            ["2:1: unknown key \"wallpaper\" in [ui]"]
        );
        assert_eq!(
            problems("[ui]\ndate_fromat = \"%d\"\n"),
            ["2:1: unknown key \"date_fromat\" in [ui] (did you mean \"date_format\"?)"]
        );
        assert_eq!(
            problems("[ui]\neditor = \"vi\"\n"),
            ["2:1: \"editor\" belongs in [general]"]
        );
        assert_eq!(
            problems("x = 1\n"),
            ["1:1: unknown key \"x\" (settings go in [general] or [ui])"]
        );
        assert_eq!(
            problems("editor = \"vi\"\n"),
            ["1:1: \"editor\" belongs in [general]"]
        );
        assert_eq!(
            problems("[General]\n"),
            ["1:2: unknown section [General] (did you mean [general]?)"]
        );
    }

    #[test]
    fn wrong_values() {
        assert_eq!(
            problems("[general]\nauto_complete_parent = \"yes\"\n"),
            ["2:24: auto_complete_parent must be true or false"]
        );
        assert_eq!(
            problems("[ui]\nshow_done_subtasks = 1\n"),
            ["2:22: show_done_subtasks must be true or false"]
        );
        assert_eq!(
            problems("[general]\neditor = 3\n"),
            ["2:10: editor must be a string, e.g. \"nano\" or \"code --wait\""]
        );
        assert_eq!(
            problems("[ui]\ndate_format = 1\n"),
            ["2:15: date_format must be a string, e.g. \"%b %d\""]
        );
    }

    #[test]
    fn date_formats() {
        assert_eq!(
            parsed("[ui]\ndate_format = \"%d/%m\"\n").date_format,
            "%d/%m"
        );
        for format in ["%Q", "%H:%M", "%"] {
            assert_eq!(
                problems(&format!("[ui]\ndate_format = \"{format}\"\n")),
                [format!(
                    "2:15: date_format \"{format}\" is not a date format \
                     (see strftime; dates have no time of day)"
                )],
            );
        }
        assert_eq!(
            problems("[ui]\ndate_format = \"\"\n"),
            ["2:15: date_format \"\" prints nothing"]
        );
        assert_eq!(
            problems("[ui]\ndate_format = \"%d\\n\"\n"),
            ["2:15: date_format \"%d\\n\" prints control characters"]
        );
    }

    #[test]
    fn several_problems_in_file_order() {
        // Sorted by key the order would be "aaa", "show_done_subtasks", "zzz".
        let text = "[ui]\nzzz = 1\nshow_done_subtasks = true\naaa = 2\n\
                    [general]\nundo_depth = 5\nauto_complete_parent = 0\n";
        assert_eq!(
            problems(text),
            [
                "2:1: unknown key \"zzz\" in [ui]",
                "4:1: unknown key \"aaa\" in [ui]",
                "7:24: auto_complete_parent must be true or false",
            ]
        );
    }

    #[test]
    fn columns_count_characters() {
        assert_eq!(
            problems("[general]\neditor = \"é\" ; x\n"),
            problems("[general]\neditor = \"e\" ; x\n"),
        );
        // "ü" is two bytes: counting bytes would put "sidebr" at 18.
        assert_eq!(
            problems("ui = { \"ü\" = 1, sidebr = 2 }\n"),
            [
                "1:8: unknown key \"ü\" in [ui]",
                "1:17: unknown key \"sidebr\" in [ui] (did you mean \"sidebar\"?)"
            ]
        );
    }

    #[test]
    fn byte_order_mark() {
        assert_eq!(
            problems("\u{FEFF}[uii]\n"),
            ["1:2: unknown section [uii] (did you mean [ui]?)"]
        );
        assert_eq!(parsed("\u{FEFF}[general]\nundo_depth = 3\n").undo_depth, 3);
    }

    #[test]
    fn syntax_messages_are_trimmed() {
        let found = problems("[general]\nundo_depth = 01\n");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(!found[0].ends_with(", expected nothing"), "{found:?}");
        assert!(found[0].starts_with("2:"), "{found:?}");
    }

    #[test]
    fn suggestions_cross_sections() {
        assert_eq!(
            problems("[ui]\neditr = \"vi\"\n"),
            ["2:1: unknown key \"editr\" in [ui] (did you mean \"editor\" in [general]?)"]
        );
        assert_eq!(
            problems("[general]\ndate_fromat = \"%d\"\n"),
            [
                "2:1: unknown key \"date_fromat\" in [general] (did you mean \"date_format\" in [ui]?)"
            ]
        );
        // A suggestion from the same section keeps its wording.
        assert_eq!(
            problems("[ui]\ndate_fromat = \"%d\"\n"),
            ["2:1: unknown key \"date_fromat\" in [ui] (did you mean \"date_format\"?)"]
        );
    }

    #[test]
    fn crlf_lines() {
        assert_eq!(
            problems("[ui]\r\n\r\nsidebr = true\r\n"),
            ["3:1: unknown key \"sidebr\" in [ui] (did you mean \"sidebar\"?)"]
        );
        assert!(!parsed("[ui]\r\nshow_done_subtasks = false\r\n").show_done_subtasks);
    }

    #[test]
    fn dotted_and_inline_forms() {
        assert_eq!(parsed("general.undo_depth = 5\n").undo_depth, 5);
        assert_eq!(parsed("ui = { date_format = \"%d\" }\n").date_format, "%d");
        assert_eq!(
            problems("ui = { sidebr = true }\n"),
            ["1:8: unknown key \"sidebr\" in [ui] (did you mean \"sidebar\"?)"]
        );
    }

    #[test]
    fn undo_depth_edges() {
        let depth = |value: &str| Config::parse(&format!("[general]\nundo_depth = {value}\n"));
        assert_eq!(depth("1").unwrap().undo_depth, 1);
        assert_eq!(depth("10000").unwrap().undo_depth, 10000);
        assert_eq!(depth("0x10").unwrap().undo_depth, 16);
        assert_eq!(depth("1_000").unwrap().undo_depth, 1000);
        for bad in [
            "0",
            "10001",
            "-1",
            "\"100\"",
            "1e3",
            "99999999999999999999",
            "true",
        ] {
            let found = problems(&format!("[general]\nundo_depth = {bad}\n"));
            assert_eq!(
                found,
                ["2:14: undo_depth must be a whole number from 1 to 10000"],
                "{bad}"
            );
        }
    }

    #[test]
    fn sections_must_be_tables() {
        assert_eq!(
            problems("general = 1\n"),
            ["1:1: [general] must be a section"]
        );
        assert_eq!(
            problems("[[general]]\nundo_depth = 5\n"),
            ["1:3: [general] must be a section"]
        );
    }

    // ---- [ui] look and layout, [colors] (TUI PR 3) ------------------------

    #[test]
    fn ui_settings_parse() {
        let themes = [
            ("auto", ThemeName::Auto),
            ("ferrodo-dark", ThemeName::FerrodoDark),
            ("ferrodo-light", ThemeName::FerrodoLight),
            ("catppuccin-mocha", ThemeName::CatppuccinMocha),
            ("tokyo-night", ThemeName::TokyoNight),
            ("terminal", ThemeName::Terminal),
        ];
        for (name, theme) in themes {
            assert_eq!(parsed(&format!("[ui]\ntheme = \"{name}\"")).theme, theme);
        }
        for name in ACCENT_NAMES {
            let config = parsed(&format!("[ui]\naccent = \"{name}\""));
            assert_eq!(config.accent, Some(Accent::Named(name)));
        }
        let config = parsed("[ui]\naccent = \"#6C9fd8\"");
        assert_eq!(config.accent, Some(Accent::Rgb(0x6c, 0x9f, 0xd8)));
        let borders = [
            ("rounded", BorderStyle::Rounded),
            ("plain", BorderStyle::Plain),
            ("thick", BorderStyle::Thick),
            ("double", BorderStyle::Double),
            ("solid", BorderStyle::Solid),
        ];
        for (name, style) in borders {
            let config = parsed(&format!("[ui]\nborders = \"{name}\""));
            assert_eq!(config.borders, Some(style));
        }
        let config = parsed(
            "[ui]\nsidebar = false\ndetail_pane = \"never\"\nauto_detail_min_width = 80\n\
             confirm_delete = \"always\"",
        );
        assert!(!config.sidebar);
        assert_eq!(config.detail_pane, DetailPane::Never);
        assert_eq!(config.auto_detail_min_width, 80);
        assert_eq!(config.confirm_delete, ConfirmDelete::Always);
        assert_eq!(
            parsed("[ui]\ndetail_pane = \"always\"").detail_pane,
            DetailPane::Always
        );
        assert_eq!(
            parsed("[ui]\nconfirm_delete = \"never\"").confirm_delete,
            ConfirmDelete::Never
        );
    }

    #[test]
    fn ui_values_are_checked() {
        let themes = "auto, ferrodo-dark, ferrodo-light, catppuccin-mocha, tokyo-night, terminal";
        assert_eq!(
            problems("[ui]\ntheme = \"drak\""),
            [format!("2:9: theme \"drak\" is not one of {themes}")]
        );
        assert_eq!(
            problems("[ui]\ntheme = \"terminl\""),
            [format!(
                "2:9: theme \"terminl\" is not one of {themes} (did you mean \"terminal\"?)"
            )]
        );
        assert_eq!(
            problems("[ui]\ntheme = 1"),
            [format!("2:9: theme must be a string, one of {themes}")]
        );
        assert_eq!(
            problems("[ui]\naccent = \"#12345\""),
            [
                "2:10: accent \"#12345\" is not one of steel-blue, teal, emerald, violet, rose, \
              amber, ice, orange, or a colour like \"#6c9fd8\""
            ]
        );
        assert_eq!(
            problems("[ui]\nborders = 3"),
            ["2:11: borders must be a string, one of rounded, plain, thick, double, solid"]
        );
        assert_eq!(
            problems("[ui]\nsidebar = \"no\""),
            ["2:11: sidebar must be true or false"]
        );
        assert_eq!(
            problems("[ui]\nauto_detail_min_width = 20"),
            ["2:25: auto_detail_min_width must be a whole number from 40 to 1000"]
        );
        assert_eq!(
            problems("[ui]\nconfirm_delete = \"sometimes\""),
            ["2:18: confirm_delete \"sometimes\" is not one of always, with-subtasks, never"]
        );
        assert_eq!(
            problems("[ui]\ndetail_pane = \"popup\""),
            ["2:15: detail_pane \"popup\" is not one of auto, always, never"]
        );
    }

    #[test]
    fn colors_parse_and_check() {
        let config = parsed("[colors]\noverdue = \"bright-red\"\nproject = \"#5cc489\"");
        assert_eq!(
            config.colors,
            [
                (ColorKey::Overdue, ColorValue::Ansi(9)),
                (ColorKey::Project, ColorValue::Rgb(0x5c, 0xc4, 0x89)),
            ]
        );
        for key in ColorKey::ALL {
            let config = parsed(&format!("[colors]\n{} = \"gray\"", key.name()));
            assert_eq!(config.colors, [(key, ColorValue::Ansi(8))]);
        }
        assert_eq!(
            problems("[colors]\noverdue = \"reddish\""),
            [
                "2:11: overdue \"reddish\" is not a colour: use black, red, green, yellow, blue, \
              magenta, cyan, white, gray, bright-black, bright-red, bright-green, \
              bright-yellow, bright-blue, bright-magenta, bright-cyan, bright-white, or \
              \"#rrggbb\""
            ]
        );
        assert_eq!(
            problems("[colors]\nunkown = \"red\""),
            ["2:1: unknown key \"unkown\" in [colors]"]
        );
        assert_eq!(
            problems("[colors]\nprojct = \"red\""),
            ["2:1: unknown key \"projct\" in [colors] (did you mean \"project\"?)"]
        );
    }

    #[test]
    fn a_v01_config_still_loads() {
        let config = parsed(
            "[general]\nauto_complete_parent = true\neditor = \"vim\"\nundo_depth = 7\n\
             [ui]\ndate_format = \"%d/%m\"\nshow_done_subtasks = false\n",
        );
        let want = Config {
            auto_complete_parent: true,
            editor: Some("vim".to_string()),
            undo_depth: 7,
            date_format: "%d/%m".to_string(),
            show_done_subtasks: false,
            ..Config::default()
        };
        assert_eq!(config, want);
        let defaults = Config::default();
        assert_eq!(defaults.theme, ThemeName::Auto);
        assert_eq!(defaults.accent, None);
        assert_eq!(defaults.borders, None);
        assert!(defaults.sidebar);
        assert_eq!(defaults.detail_pane, DetailPane::Auto);
        assert_eq!(defaults.auto_detail_min_width, 110);
        assert_eq!(defaults.confirm_delete, ConfirmDelete::WithSubtasks);
        assert_eq!(defaults.colors, []);
    }

    // ---- [keys] (TUI PR 3) -----------------------------------------------

    fn keys_of(text: &str) -> Keys {
        parsed(&format!("[keys]\n{text}")).keys
    }

    fn seq(text: &str) -> Sequence {
        parse_sequence(text).unwrap()
    }

    #[test]
    fn keys_section_rebinds_only_what_it_lists() {
        let keys = keys_of("quit = \"Q\"\ndelete = [\"d d\", \"ctrl-x\"]");
        assert_eq!(keys.get("quit"), [seq("Q")]);
        assert_eq!(keys.get("delete"), [seq("d d"), seq("ctrl-x")]);
        let mut want = Keys::default();
        want.set("quit", vec![seq("Q")]);
        want.set("delete", vec![seq("d d"), seq("ctrl-x")]);
        assert_eq!(keys, want);
    }

    #[test]
    fn empty_list_unbinds() {
        assert_eq!(keys_of("help = []").get("help"), Vec::<Sequence>::new());
    }

    #[test]
    fn conflicts_name_both_actions() {
        assert_eq!(
            problems("[keys]\nadd = [\"x\"]"),
            ["2:7: \"x\" is bound to both add and toggle_done"]
        );
        let keys = keys_of("add = [\"x\"]\ntoggle_done = [\"a\"]");
        assert_eq!(keys.get("add"), [seq("x")]);
        assert_eq!(keys.get("toggle_done"), [seq("a")]);
        assert_eq!(
            problems("[keys]\nadd = \"g\""),
            ["2:7: \"g\" (add) is the start of \"g g\" (top)"]
        );
        // Reported at the action set later in the file.
        assert_eq!(
            problems("[keys]\nadd = \"z\"\nquit = \"z\""),
            ["3:8: \"z\" is bound to both quit and add"]
        );
    }

    #[test]
    fn key_values_are_checked() {
        assert_eq!(
            problems("[keys]\nmove_dwn = \"j\""),
            ["2:1: unknown action \"move_dwn\" in [keys] (did you mean \"move_down\"?)"]
        );
        assert_eq!(
            problems("[keys]\nquit = [\"q\", \"ctrl-foo\"]"),
            ["2:14: \"ctrl-foo\" is not a key"]
        );
        assert_eq!(
            problems("[keys]\nquit = 1"),
            ["2:8: quit must be a key or a list of keys, e.g. [\"q\"]"]
        );
        assert_eq!(
            problems("[keys]\nquit = [\"ctrl-c\"]"),
            ["2:9: ctrl-c always quits and can't be bound"]
        );
        // Part of a sequence, it would quit before the rest is pressed.
        assert_eq!(
            problems("[keys]\nquit = [\"ctrl-c x\"]"),
            ["2:9: ctrl-c always quits and can't be bound"]
        );
    }

    #[test]
    fn sequences_have_at_most_two_keys() {
        assert_eq!(
            problems("[keys]\nquit = \"z z z\""),
            ["2:8: \"z z z\" has 3 keys; a sequence can have at most two"]
        );
    }

    #[test]
    fn keys_written_together_get_a_hint() {
        assert_eq!(
            problems("[keys]\ndelete = [\"dd\"]"),
            ["2:11: \"dd\" is not a key (keys pressed in a row are separated by spaces: \"d d\")"]
        );
        assert_eq!(
            problems("[keys]\nquit = \"foo\""),
            [
                "2:8: \"foo\" is not a key (keys pressed in a row are separated by spaces: \"f o o\")"
            ]
        );
    }
}
