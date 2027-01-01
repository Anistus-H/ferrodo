//! The TUI's key bindings in `[keys]` (spec §13.2): the action names, the
//! key syntax, the defaults, and the conflicts that make a binding
//! unusable.

use std::fmt;

/// A key, without its modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyCode {
    /// A character (`space` is `' '`).
    Char(char),
    Enter,
    Esc,
    Tab,
    BackTab,
    Backspace,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
}

/// One key press: a key, with ctrl and alt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyPress {
    pub code: KeyCode,
    pub ctrl: bool,
    pub alt: bool,
}

/// Keys pressed one after the other (`g g`).
pub type Sequence = Vec<KeyPress>;

/// The named keys, as written in the config.
const NAMED: [(&str, KeyCode); 14] = [
    ("enter", KeyCode::Enter),
    ("esc", KeyCode::Esc),
    ("tab", KeyCode::Tab),
    ("backtab", KeyCode::BackTab),
    ("space", KeyCode::Char(' ')),
    ("backspace", KeyCode::Backspace),
    ("up", KeyCode::Up),
    ("down", KeyCode::Down),
    ("left", KeyCode::Left),
    ("right", KeyCode::Right),
    ("home", KeyCode::Home),
    ("end", KeyCode::End),
    ("pageup", KeyCode::PageUp),
    ("pagedown", KeyCode::PageDown),
];

/// A key sequence as written: keys separated by spaces, each a character
/// or a named key, after `ctrl-` or `alt-`.
///
/// # Errors
///
/// The message for an empty sequence or a word that isn't a key.
pub fn parse_sequence(text: &str) -> Result<Sequence, String> {
    let sequence: Sequence = text
        .split_whitespace()
        .map(parse_key)
        .collect::<Result<_, _>>()?;
    if sequence.is_empty() {
        return Err("a key can't be empty".to_string());
    }
    Ok(sequence)
}

fn parse_key(word: &str) -> Result<KeyPress, String> {
    let not_a_key = || {
        // `dd`, as the help writes it, is two keys in the config.
        let chars: Vec<String> = word.chars().map(String::from).collect();
        if chars.len() > 1 && !word.contains('-') {
            let spaced = chars.join(" ");
            format!(
                "{word:?} is not a key (keys pressed in a row are separated by spaces: {spaced:?})"
            )
        } else {
            format!("{word:?} is not a key")
        }
    };
    let (ctrl, alt, rest) = if let Some(rest) = word.strip_prefix("ctrl-") {
        (true, false, rest)
    } else if let Some(rest) = word.strip_prefix("alt-") {
        (false, true, rest)
    } else {
        (false, false, word)
    };
    let mut chars = rest.chars();
    let code = match (chars.next(), chars.next()) {
        (Some(c), None) => KeyCode::Char(c),
        _ => NAMED
            .iter()
            .find(|(name, _)| *name == rest)
            .map(|(_, code)| *code)
            .ok_or_else(not_a_key)?,
    };
    Ok(KeyPress { code, ctrl, alt })
}

impl fmt::Display for KeyPress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.ctrl {
            f.write_str("ctrl-")?;
        } else if self.alt {
            f.write_str("alt-")?;
        }
        match NAMED.iter().find(|(_, code)| *code == self.code) {
            Some((name, _)) => f.write_str(name),
            None => match self.code {
                KeyCode::Char(c) => write!(f, "{c}"),
                _ => unreachable!("every other key is named"),
            },
        }
    }
}

/// A sequence as written in the config: `g g`, `ctrl-d`.
#[must_use]
pub fn sequence_text(sequence: &[KeyPress]) -> String {
    sequence
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Every action, in the help's order, with its default keys.
pub const ACTIONS: [(&str, &[&str]); 38] = [
    ("move_down", &["j", "down"]),
    ("move_up", &["k", "up"]),
    ("top", &["g g", "home"]),
    ("bottom", &["G", "end"]),
    ("half_page_down", &["ctrl-d"]),
    ("half_page_up", &["ctrl-u"]),
    ("focus_left", &["h", "left"]),
    ("focus_right", &["l", "right"]),
    ("focus_next", &["tab"]),
    ("focus_prev", &["backtab"]),
    ("select", &["enter"]),
    ("toggle_done", &["x"]),
    ("add", &["a"]),
    ("add_subtask", &["A"]),
    ("edit", &["e"]),
    ("edit_notes", &["n"]),
    ("delete", &["d d"]),
    ("cycle_priority", &["p"]),
    ("indent", &[">"]),
    ("outdent", &["<"]),
    ("undo", &["u"]),
    ("search", &["/"]),
    ("clear_search", &["esc"]),
    ("view_1", &["1"]),
    ("view_2", &["2"]),
    ("view_3", &["3"]),
    ("view_4", &["4"]),
    ("view_5", &["5"]),
    ("pick_project", &["@"]),
    ("pick_tag", &["+"]),
    ("show_done", &["."]),
    ("group_by_project", &["o"]),
    ("show_tags", &["t"]),
    ("toggle_sidebar", &["["]),
    ("toggle_detail", &["]"]),
    // Twice, so a stray `,` doesn't open the editor.
    ("edit_config", &[", ,"]),
    ("help", &["?"]),
    ("quit", &["q"]),
];

/// Every action's keys, in [`ACTIONS`] order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keys(Vec<(&'static str, Vec<Sequence>)>);

impl Default for Keys {
    fn default() -> Self {
        Self(
            ACTIONS
                .iter()
                .map(|(action, keys)| {
                    let keys = keys
                        .iter()
                        .map(|text| parse_sequence(text).unwrap_or_default())
                        .collect();
                    (*action, keys)
                })
                .collect(),
        )
    }
}

impl Keys {
    /// The keys of `action` (none for an unknown action).
    #[must_use]
    pub fn get(&self, action: &str) -> &[Sequence] {
        self.0
            .iter()
            .find(|(name, _)| *name == action)
            .map_or(&[][..], |(_, keys)| keys)
    }

    /// Binds `action` to `keys` instead of its defaults; an unknown action
    /// is ignored.
    pub fn set(&mut self, action: &str, keys: Vec<Sequence>) {
        if let Some((_, old)) = self.0.iter_mut().find(|(name, _)| *name == action) {
            *old = keys;
        }
    }

    /// The actions and their keys, in [`ACTIONS`] order.
    pub fn iter(&self) -> impl Iterator<Item = (&'static str, &[Sequence])> {
        self.0
            .iter()
            .map(|(action, keys)| (*action, keys.as_slice()))
    }
}

/// Pairs of actions that can't both work, as `(earlier, later, key)` in
/// [`ACTIONS`] order: the same key for both, or one's key the start of the
/// other's sequence (the key is then the shorter one).
#[must_use]
pub fn conflicts(keys: &Keys) -> Vec<(&'static str, &'static str, String)> {
    let mut found = Vec::new();
    let all: Vec<_> = keys.iter().collect();
    for (i, (first, first_keys)) in all.iter().enumerate() {
        for (second, second_keys) in &all[i + 1..] {
            for a in *first_keys {
                for b in *second_keys {
                    let shorter = if a.len() <= b.len() { a } else { b };
                    let longer = if a.len() <= b.len() { b } else { a };
                    if longer.starts_with(shorter) {
                        found.push((*first, *second, sequence_text(shorter)));
                    }
                }
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(code: KeyCode) -> KeyPress {
        KeyPress {
            code,
            ctrl: false,
            alt: false,
        }
    }

    #[test]
    fn sequences_parse() {
        let ch = |c| press(KeyCode::Char(c));
        assert_eq!(parse_sequence("j"), Ok(vec![ch('j')]));
        assert_eq!(parse_sequence("G"), Ok(vec![ch('G')]));
        assert_eq!(parse_sequence("?"), Ok(vec![ch('?')]));
        assert_eq!(parse_sequence(","), Ok(vec![ch(',')]));
        assert_eq!(parse_sequence("-"), Ok(vec![ch('-')]));
        assert_eq!(parse_sequence("space"), Ok(vec![ch(' ')]));
        assert_eq!(parse_sequence("enter"), Ok(vec![press(KeyCode::Enter)]));
        assert_eq!(parse_sequence("pageup"), Ok(vec![press(KeyCode::PageUp)]));
        assert_eq!(parse_sequence("g  g"), Ok(vec![ch('g'), ch('g')]));
        let ctrl_d = KeyPress {
            ctrl: true,
            ..ch('d')
        };
        assert_eq!(parse_sequence("ctrl-d"), Ok(vec![ctrl_d]));
        let alt_x = KeyPress {
            alt: true,
            ..ch('x')
        };
        assert_eq!(parse_sequence("alt-x"), Ok(vec![alt_x]));
        assert_eq!(
            parse_sequence("ctrl-"),
            Err("\"ctrl-\" is not a key".to_string())
        );
        let spaced =
            "\"foo\" is not a key (keys pressed in a row are separated by spaces: \"f o o\")";
        assert_eq!(parse_sequence("foo"), Err(spaced.to_string()));
        assert_eq!(parse_sequence("g foo"), Err(spaced.to_string()));
        assert_eq!(parse_sequence(" "), Err("a key can't be empty".to_string()));
    }

    #[test]
    fn keys_print_as_they_are_written() {
        for text in [
            "j", "G", "space", "enter", "ctrl-d", "alt-x", "g g", "backtab", "esc",
        ] {
            let sequence = parse_sequence(text).unwrap();
            assert_eq!(sequence_text(&sequence), text);
        }
    }

    #[test]
    fn default_keys_have_no_conflicts() {
        assert_eq!(conflicts(&Keys::default()), []);
        let keys = Keys::default();
        assert_eq!(keys.get("edit_config"), [parse_sequence(", ,").unwrap()]);
        assert_eq!(keys.get("clear_search"), [parse_sequence("esc").unwrap()]);
        assert_eq!(
            keys.get("top"),
            [
                parse_sequence("g g").unwrap(),
                parse_sequence("home").unwrap()
            ]
        );
    }

    #[test]
    fn conflicts_are_found() {
        let mut keys = Keys::default();
        keys.set("add", vec![parse_sequence("x").unwrap()]);
        assert_eq!(conflicts(&keys), [("toggle_done", "add", "x".to_string())]);
        keys.set("toggle_done", vec![parse_sequence("a").unwrap()]);
        assert_eq!(conflicts(&keys), []);
        keys.set("add", vec![parse_sequence("g").unwrap()]);
        assert_eq!(conflicts(&keys), [("top", "add", "g".to_string())]);
    }
}
