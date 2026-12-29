//! The configuration file, `config.toml`: its settings and how it is checked.
//!
//! The file is parsed into a table that remembers where each key and value
//! is, then checked here, so every message is ferrodo's own and names the
//! line and column. An unknown section or key is an error (it is usually a
//! typo), with a suggestion when a known name is close.

use std::fmt;

use toml::Spanned;
use toml::de::{DeString, DeTable, DeValue};

use crate::service::Settings;

/// The sections, and the settings each one holds, in the order they are
/// suggested in.
const SECTIONS: [(&str, &[&str]); 2] = [
    ("general", &["auto_complete_parent", "editor", "undo_depth"]),
    ("ui", &["date_format", "show_done_subtasks"]),
];

/// The allowed `undo_depth` values.
const UNDO_DEPTH: std::ops::RangeInclusive<usize> = 1..=10_000;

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
}

impl Default for Config {
    fn default() -> Self {
        let settings = Settings::default();
        Self {
            auto_complete_parent: settings.auto_complete_parent,
            editor: None,
            undo_depth: settings.undo_depth,
            date_format: "%b %d".to_string(),
            show_done_subtasks: settings.show_done_subtasks,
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

impl Config {
    /// The settings in `text`, a whole `config.toml`.
    ///
    /// # Errors
    ///
    /// Every problem in the file, in file order. A TOML syntax error is
    /// reported alone, since the rest of the file can't be read reliably.
    pub fn parse(text: &str) -> Result<Config, Vec<Problem>> {
        let table = DeTable::parse(text).map_err(|err| {
            let offset = err.span().map_or(0, |span| span.start);
            vec![problem(text, offset, err.message().trim().to_string())]
        })?;
        let mut checker = Checker {
            config: Config::default(),
            found: Vec::new(),
        };
        for (key, value) in table.get_ref() {
            checker.top(key, value);
        }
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
            } else {
                format!("unknown key {name:?} in [{section}]")
            };
            self.report(at, message);
            return;
        }
        let at = value.span().start;
        let value = value.get_ref();
        match name {
            "auto_complete_parent" | "show_done_subtasks" => match value.as_bool() {
                Some(on) if name == "auto_complete_parent" => {
                    self.config.auto_complete_parent = on;
                }
                Some(on) => self.config.show_done_subtasks = on,
                None => self.report(at, format!("{name} must be true or false")),
            },
            "undo_depth" => {
                let depth = value
                    .as_integer()
                    .and_then(|int| i64::from_str_radix(int.as_str(), int.radix()).ok())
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

/// The first of `names` at most two edits away from `name`, case ignored.
fn closest<'a>(name: &str, names: &[&'a str]) -> Option<&'a str> {
    names
        .iter()
        .map(|candidate| (distance(name, candidate), *candidate))
        .filter(|(edits, _)| *edits <= 2)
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
            problems("[ui]\nsidebr = true\n"),
            ["2:1: unknown key \"sidebr\" in [ui]"]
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
                "1:17: unknown key \"sidebr\" in [ui]"
            ]
        );
    }

    #[test]
    fn crlf_lines() {
        assert_eq!(
            problems("[ui]\r\n\r\nsidebr = true\r\n"),
            ["3:1: unknown key \"sidebr\" in [ui]"]
        );
        assert!(!parsed("[ui]\r\nshow_done_subtasks = false\r\n").show_done_subtasks);
    }

    #[test]
    fn dotted_and_inline_forms() {
        assert_eq!(parsed("general.undo_depth = 5\n").undo_depth, 5);
        assert_eq!(parsed("ui = { date_format = \"%d\" }\n").date_format, "%d");
        assert_eq!(
            problems("ui = { sidebr = true }\n"),
            ["1:8: unknown key \"sidebr\" in [ui]"]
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
}
