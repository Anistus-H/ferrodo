//! The key table (spec §13.2): which keys do what in each mode. Fixed in
//! this version; a later one reads changes from `[keys]`.

use std::time::{Duration, Instant};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::tui::action::Action;
use crate::tui::app::Mode;

/// How long the second key of a sequence (`g g`) may take.
const SEQUENCE_WAIT: Duration = Duration::from_secs(1);

/// A key as the table compares it: shift is part of the character itself
/// (`G`) and of `BackTab`, so it is dropped for those.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Key(KeyCode, KeyModifiers);

impl Key {
    fn of(event: KeyEvent) -> Self {
        let mods = match event.code {
            // Shift is part of the key itself: `G`, and BackTab (shift-tab).
            KeyCode::Char(_) | KeyCode::BackTab => event.modifiers - KeyModifiers::SHIFT,
            _ => event.modifiers,
        };
        Self(event.code, mods)
    }

    fn plain(code: KeyCode) -> Self {
        Self(code, KeyModifiers::NONE)
    }

    fn ch(c: char) -> Self {
        Self::plain(KeyCode::Char(c))
    }

    fn ctrl(c: char) -> Self {
        Self(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    /// `j`, `↓`, `ctrl-d`, `home`.
    fn name(self) -> String {
        let base = match self.0 {
            KeyCode::Char(c) => c.to_string(),
            KeyCode::Down => "↓".to_string(),
            KeyCode::Up => "↑".to_string(),
            KeyCode::Left => "←".to_string(),
            KeyCode::Right => "→".to_string(),
            KeyCode::Home => "home".to_string(),
            KeyCode::End => "end".to_string(),
            KeyCode::Tab => "tab".to_string(),
            KeyCode::BackTab => "backtab".to_string(),
            KeyCode::Enter => "enter".to_string(),
            KeyCode::Esc => "esc".to_string(),
            other => format!("{other}").to_lowercase(),
        };
        if self.1.contains(KeyModifiers::CONTROL) {
            format!("ctrl-{base}")
        } else if self.1.contains(KeyModifiers::ALT) {
            format!("alt-{base}")
        } else {
            base
        }
    }
}

/// One row of the table: an action, the key sequences that trigger it, and
/// its line in the help (a custom key label for grouped rows like `1 … 5`;
/// no line for the rows such a group covers).
struct Entry {
    action: Action,
    keys: Vec<Vec<Key>>,
    help: Option<(&'static str, Option<&'static str>)>,
}

/// The key table, and the first key of a sequence being typed.
pub(crate) struct Keymap {
    entries: Vec<Entry>,
    pending: Option<(Key, Instant)>,
}

impl Default for Keymap {
    /// The default keys (design table, spec §13.2 and D32).
    fn default() -> Self {
        let mut entries = movement_entries();
        entries.extend(view_entries());
        Self {
            entries,
            pending: None,
        }
    }
}

/// A key sequence of one key.
fn one(key: Key) -> Vec<Key> {
    vec![key]
}

/// A table row with its own help line.
fn entry(action: Action, keys: Vec<Vec<Key>>, help: &'static str) -> Entry {
    Entry {
        action,
        keys,
        help: Some((help, None)),
    }
}

/// Moving the cursor and the focus, and `enter`.
fn movement_entries() -> Vec<Entry> {
    vec![
        entry(
            Action::MoveDown,
            vec![one(Key::ch('j')), one(Key::plain(KeyCode::Down))],
            "move down",
        ),
        entry(
            Action::MoveUp,
            vec![one(Key::ch('k')), one(Key::plain(KeyCode::Up))],
            "move up",
        ),
        entry(
            Action::Top,
            vec![
                vec![Key::ch('g'), Key::ch('g')],
                one(Key::plain(KeyCode::Home)),
            ],
            "top",
        ),
        entry(
            Action::Bottom,
            vec![one(Key::ch('G')), one(Key::plain(KeyCode::End))],
            "bottom",
        ),
        entry(
            Action::HalfPageDown,
            vec![one(Key::ctrl('d'))],
            "half a page down",
        ),
        entry(
            Action::HalfPageUp,
            vec![one(Key::ctrl('u'))],
            "half a page up",
        ),
        entry(
            Action::FocusLeft,
            vec![one(Key::ch('h')), one(Key::plain(KeyCode::Left))],
            "pane to the left",
        ),
        entry(
            Action::FocusRight,
            vec![one(Key::ch('l')), one(Key::plain(KeyCode::Right))],
            "pane to the right",
        ),
        entry(
            Action::FocusNext,
            vec![one(Key::plain(KeyCode::Tab))],
            "next pane",
        ),
        entry(
            Action::FocusPrev,
            vec![one(Key::plain(KeyCode::BackTab))],
            "previous pane",
        ),
        entry(
            Action::Select,
            vec![one(Key::plain(KeyCode::Enter))],
            "open a view / fold subtasks",
        ),
    ]
}

/// Views, pickers, toggles, panes, help and quit.
fn view_entries() -> Vec<Entry> {
    let mut entries = Vec::new();
    for (i, c) in ['1', '2', '3', '4', '5'].into_iter().enumerate() {
        entries.push(Entry {
            action: Action::OpenView(i),
            keys: vec![one(Key::ch(c))],
            help: (i == 0).then_some(("Today Upcoming Inbox All Done", Some("1 … 5"))),
        });
    }
    entries.extend([
        entry(
            Action::PickProject,
            vec![one(Key::ch('@'))],
            "go to a project",
        ),
        entry(Action::PickTag, vec![one(Key::ch('+'))], "go to a tag"),
        entry(
            Action::ShowDone,
            vec![one(Key::ch('.'))],
            "show / hide done tasks",
        ),
        entry(
            Action::GroupByProject,
            vec![one(Key::ch('o'))],
            "group by project",
        ),
        entry(
            Action::ShowTags,
            vec![one(Key::ch('t'))],
            "show / hide tags",
        ),
        entry(
            Action::ToggleSidebar,
            vec![one(Key::ch('['))],
            "hide / show the sidebar",
        ),
        entry(
            Action::ToggleDetail,
            vec![one(Key::ch(']'))],
            "hide / show the detail",
        ),
        entry(Action::Help, vec![one(Key::ch('?'))], "this help"),
        entry(Action::Quit, vec![one(Key::ch('q'))], "quit"),
    ]);
    entries
}

impl Keymap {
    /// The action for `event` in `mode`, or `None` (an unbound key, a key
    /// release, or the first key of a sequence). `ctrl-c` quits in every
    /// mode. A sequence's second key must come within a second; any other
    /// key cancels it and is then handled as usual.
    pub(crate) fn resolve(&mut self, mode: Mode, event: KeyEvent, now: Instant) -> Option<Action> {
        if event.kind == KeyEventKind::Release {
            return None;
        }
        let key = Key::of(event);
        if key == Key::ctrl('c') {
            self.pending = None;
            return Some(Action::Quit);
        }
        match mode {
            Mode::Help => {
                if matches!(key.0, KeyCode::Esc | KeyCode::Char('q' | '?')) {
                    self.pending = None;
                    return Some(Action::Cancel);
                }
                // The movement keys (and `g g`) scroll the help.
                self.normal(key, now).filter(|action| {
                    matches!(
                        action,
                        Action::MoveDown
                            | Action::MoveUp
                            | Action::Top
                            | Action::Bottom
                            | Action::HalfPageDown
                            | Action::HalfPageUp
                    )
                })
            }
            Mode::Picker(_) => picker_action(key),
            Mode::Normal => self.normal(key, now),
        }
    }

    fn normal(&mut self, key: Key, now: Instant) -> Option<Action> {
        if let Some((first, at)) = self.pending.take()
            && now.saturating_duration_since(at) <= SEQUENCE_WAIT
            && let Some(action) = self.find(&[first, key])
        {
            return Some(action);
        }
        if let Some(action) = self.find(&[key]) {
            return Some(action);
        }
        let starts_sequence = self
            .entries
            .iter()
            .flat_map(|e| &e.keys)
            .any(|seq| seq.len() > 1 && seq[0] == key);
        if starts_sequence {
            self.pending = Some((key, now));
        }
        None
    }

    fn find(&self, keys: &[Key]) -> Option<Action> {
        self.entries
            .iter()
            .find(|e| e.keys.iter().any(|seq| seq.as_slice() == keys))
            .map(|e| e.action)
    }

    /// The first key of a sequence being typed, for the status bar.
    pub(crate) fn pending(&self) -> Option<String> {
        self.pending.map(|(key, _)| key.name())
    }

    /// The help overlay's rows: the keys (`j ↓`, `g g  home`) and what they
    /// do, in table order.
    pub(crate) fn help_rows(&self) -> Vec<(String, &'static str)> {
        self.entries
            .iter()
            .filter_map(|e| {
                let (desc, label) = e.help?;
                let keys = label.map_or_else(
                    || {
                        let names: Vec<String> = e
                            .keys
                            .iter()
                            .map(|seq| seq.iter().map(|k| k.name()).collect::<Vec<_>>().join(" "))
                            .collect();
                        let sep = if e.keys.iter().any(|seq| seq.len() > 1) {
                            "  "
                        } else {
                            " "
                        };
                        names.join(sep)
                    },
                    str::to_string,
                );
                Some((keys, desc))
            })
            .collect()
    }
}

/// The picker's fixed keys: typing narrows, arrows move, enter opens.
fn picker_action(key: Key) -> Option<Action> {
    let ctrl = key.1.contains(KeyModifiers::CONTROL);
    match key.0 {
        KeyCode::Esc => Some(Action::Cancel),
        KeyCode::Enter => Some(Action::PickerOpen),
        KeyCode::Backspace => Some(Action::PickerBackspace),
        KeyCode::Down => Some(Action::PickerDown),
        KeyCode::Up => Some(Action::PickerUp),
        KeyCode::Char('n') if ctrl => Some(Action::PickerDown),
        KeyCode::Char('p') if ctrl => Some(Action::PickerUp),
        KeyCode::Char(c) if !ctrl && !key.1.contains(KeyModifiers::ALT) => {
            Some(Action::PickerInput(c))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::PickKind;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ch(c: char) -> KeyEvent {
        key(KeyCode::Char(c))
    }

    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    fn normal(map: &mut Keymap, k: KeyEvent) -> Option<Action> {
        map.resolve(Mode::Normal, k, Instant::now())
    }

    #[test]
    fn default_keys_resolve() {
        let cases = [
            (ch('j'), Action::MoveDown),
            (key(KeyCode::Down), Action::MoveDown),
            (ch('k'), Action::MoveUp),
            (key(KeyCode::Up), Action::MoveUp),
            (key(KeyCode::Home), Action::Top),
            (ch('G'), Action::Bottom),
            (
                KeyEvent::new(KeyCode::Char('G'), KeyModifiers::SHIFT),
                Action::Bottom,
            ),
            (key(KeyCode::End), Action::Bottom),
            (ctrl('d'), Action::HalfPageDown),
            (ctrl('u'), Action::HalfPageUp),
            (ch('h'), Action::FocusLeft),
            (key(KeyCode::Left), Action::FocusLeft),
            (ch('l'), Action::FocusRight),
            (key(KeyCode::Right), Action::FocusRight),
            (key(KeyCode::Tab), Action::FocusNext),
            (key(KeyCode::BackTab), Action::FocusPrev),
            // Terminals send shift-tab as BackTab with the shift flag set.
            (
                KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT),
                Action::FocusPrev,
            ),
            (key(KeyCode::Enter), Action::Select),
            (ch('1'), Action::OpenView(0)),
            (ch('3'), Action::OpenView(2)),
            (ch('5'), Action::OpenView(4)),
            (ch('@'), Action::PickProject),
            (ch('+'), Action::PickTag),
            (ch('.'), Action::ShowDone),
            (ch('o'), Action::GroupByProject),
            (ch('t'), Action::ShowTags),
            (ch('['), Action::ToggleSidebar),
            (ch(']'), Action::ToggleDetail),
            (ch('?'), Action::Help),
            (ch('q'), Action::Quit),
        ];
        let mut map = Keymap::default();
        for (k, action) in cases {
            assert_eq!(normal(&mut map, k), Some(action), "{k:?}");
        }
        assert_eq!(normal(&mut map, ch('z')), None);
    }

    #[test]
    fn g_g_within_a_second_is_top() {
        let mut map = Keymap::default();
        let now = Instant::now();
        assert_eq!(map.resolve(Mode::Normal, ch('g'), now), None);
        assert_eq!(map.pending(), Some("g".to_string()));
        let later = now + Duration::from_millis(900);
        assert_eq!(map.resolve(Mode::Normal, ch('g'), later), Some(Action::Top));
        assert_eq!(map.pending(), None);
    }

    #[test]
    fn g_then_pause_is_cancelled() {
        let mut map = Keymap::default();
        let now = Instant::now();
        map.resolve(Mode::Normal, ch('g'), now);
        let late = now + Duration::from_millis(1100);
        // The late `g` starts a new sequence instead of finishing the old one.
        assert_eq!(map.resolve(Mode::Normal, ch('g'), late), None);
        assert_eq!(map.pending(), Some("g".to_string()));
    }

    #[test]
    fn cancelling_key_is_handled_normally() {
        let mut map = Keymap::default();
        let now = Instant::now();
        map.resolve(Mode::Normal, ch('g'), now);
        assert_eq!(
            map.resolve(Mode::Normal, ch('j'), now),
            Some(Action::MoveDown)
        );
        assert_eq!(map.pending(), None);
    }

    #[test]
    fn ctrl_c_quits_in_every_mode() {
        let mut map = Keymap::default();
        let now = Instant::now();
        for mode in [Mode::Normal, Mode::Help, Mode::Picker(PickKind::Project)] {
            assert_eq!(
                map.resolve(mode, ctrl('c'), now),
                Some(Action::Quit),
                "{mode:?}"
            );
        }
    }

    #[test]
    fn picker_keys_are_fixed() {
        let mut map = Keymap::default();
        let picker = Mode::Picker(PickKind::Tag);
        let now = Instant::now();
        let mut r = |k| map.resolve(picker, k, now);
        assert_eq!(r(ch('j')), Some(Action::PickerInput('j')));
        assert_eq!(r(ch('q')), Some(Action::PickerInput('q')));
        assert_eq!(r(key(KeyCode::Backspace)), Some(Action::PickerBackspace));
        assert_eq!(r(key(KeyCode::Down)), Some(Action::PickerDown));
        assert_eq!(r(ctrl('n')), Some(Action::PickerDown));
        assert_eq!(r(key(KeyCode::Up)), Some(Action::PickerUp));
        assert_eq!(r(ctrl('p')), Some(Action::PickerUp));
        assert_eq!(r(key(KeyCode::Enter)), Some(Action::PickerOpen));
        assert_eq!(r(key(KeyCode::Esc)), Some(Action::Cancel));
    }

    #[test]
    fn help_scrolls_with_the_movement_keys() {
        let mut map = Keymap::default();
        let now = Instant::now();
        let cases = [
            (ch('j'), Action::MoveDown),
            (key(KeyCode::Down), Action::MoveDown),
            (ch('k'), Action::MoveUp),
            (key(KeyCode::Up), Action::MoveUp),
            (ch('G'), Action::Bottom),
            (key(KeyCode::Home), Action::Top),
            (ctrl('d'), Action::HalfPageDown),
            (ctrl('u'), Action::HalfPageUp),
        ];
        for (k, action) in cases {
            assert_eq!(map.resolve(Mode::Help, k, now), Some(action), "{k:?}");
        }
        assert_eq!(map.resolve(Mode::Help, ch('g'), now), None);
        assert_eq!(map.resolve(Mode::Help, ch('g'), now), Some(Action::Top));
    }

    #[test]
    fn help_closes_with_esc_q_or_question_mark() {
        let mut map = Keymap::default();
        let now = Instant::now();
        for k in [key(KeyCode::Esc), ch('q'), ch('?')] {
            assert_eq!(map.resolve(Mode::Help, k, now), Some(Action::Cancel));
        }
        assert_eq!(map.resolve(Mode::Help, ch('x'), now), None);
        assert_eq!(map.resolve(Mode::Help, ch('1'), now), None);
    }

    #[test]
    fn key_releases_are_ignored() {
        let mut map = Keymap::default();
        let mut release = ch('j');
        release.kind = ratatui::crossterm::event::KeyEventKind::Release;
        assert_eq!(normal(&mut map, release), None);
    }

    #[test]
    fn help_rows_come_from_the_table() {
        let rows = Keymap::default().help_rows();
        let find = |desc: &str| {
            rows.iter()
                .find(|(_, d)| *d == desc)
                .map(|(k, _)| k.as_str())
        };
        assert_eq!(find("move down"), Some("j ↓"));
        assert_eq!(find("top"), Some("g g  home"));
        assert_eq!(find("half a page down"), Some("ctrl-d"));
        assert_eq!(find("Today Upcoming Inbox All Done"), Some("1 … 5"));
        assert_eq!(find("quit"), Some("q"));
    }
}
