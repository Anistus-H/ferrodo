//! The key table (spec §13.2): which keys do what in each mode. Fixed in
//! this version; a later one reads changes from `[keys]`.

use std::time::{Duration, Instant};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::config::{self, KeyPress, Keys};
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
            KeyCode::Char(' ') => "space".to_string(),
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
    /// The help's group it's listed under.
    group: &'static str,
}

/// The help's groups: each starts at the named action (in [`HELP`] order).
const GROUPS: [(&str, &str); 5] = [
    ("move_down", "Move"),
    ("toggle_done", "Change"),
    ("search", "Find"),
    ("show_done", "Show"),
    ("edit_config", "General"),
];

/// A line of the help overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HelpLine {
    /// A group's name.
    Heading(&'static str),
    /// The gap before a heading.
    Blank,
    /// The keys (`j | ↓`, `gg | home`) and what they do.
    Key(String, &'static str),
}

/// A sequence as the help writes it: single characters together (`gg`,
/// `,,`), anything longer apart (`ctrl-x ctrl-s`).
fn sequence_text(sequence: &[Key]) -> String {
    let plain = sequence
        .iter()
        .all(|key| key.1 == KeyModifiers::NONE && matches!(key.0, KeyCode::Char(c) if c != ' '));
    let names: Vec<String> = sequence.iter().map(|key| key.name()).collect();
    names.join(if plain { "" } else { " " })
}

/// The key table, and the first key of a sequence being typed.
pub(crate) struct Keymap {
    entries: Vec<Entry>,
    pending: Option<(Key, Instant)>,
}

impl Default for Keymap {
    /// The default keys (spec §13.2, D32, D33).
    fn default() -> Self {
        Self::new(&Keys::default())
    }
}

/// Every action: its name in `[keys]`, what it does, and its help line, in
/// the help's order (the config's `ACTIONS` order).
pub(crate) const HELP: [(&str, Action, &str); 38] = [
    ("move_down", Action::MoveDown, "move down"),
    ("move_up", Action::MoveUp, "move up"),
    ("top", Action::Top, "top"),
    ("bottom", Action::Bottom, "bottom"),
    ("half_page_down", Action::HalfPageDown, "half a page down"),
    ("half_page_up", Action::HalfPageUp, "half a page up"),
    ("focus_left", Action::FocusLeft, "pane to the left"),
    ("focus_right", Action::FocusRight, "pane to the right"),
    ("focus_next", Action::FocusNext, "next pane"),
    ("focus_prev", Action::FocusPrev, "previous pane"),
    ("select", Action::Select, "open a view / fold subtasks"),
    ("toggle_done", Action::ToggleDone, "done / reopen"),
    ("add", Action::Add, "add a task"),
    ("add_subtask", Action::AddSubtask, "add a subtask"),
    ("edit", Action::Edit, "edit"),
    ("edit_notes", Action::EditNotes, "notes in your editor"),
    ("delete", Action::Delete, "delete"),
    ("cycle_priority", Action::CyclePriority, "cycle priority"),
    ("indent", Action::Indent, "make a subtask"),
    ("outdent", Action::Outdent, "promote"),
    ("undo", Action::Undo, "undo"),
    ("search", Action::Search, "search"),
    ("clear_search", Action::ClearSearch, "clear the search"),
    ("view_1", Action::OpenView(0), "Today"),
    ("view_2", Action::OpenView(1), "Upcoming"),
    ("view_3", Action::OpenView(2), "Inbox"),
    ("view_4", Action::OpenView(3), "All"),
    ("view_5", Action::OpenView(4), "Done"),
    ("pick_project", Action::PickProject, "go to a project"),
    ("pick_tag", Action::PickTag, "go to a tag"),
    ("show_done", Action::ShowDone, "show / hide done tasks"),
    (
        "group_by_project",
        Action::GroupByProject,
        "group by project",
    ),
    ("show_tags", Action::ShowTags, "show / hide tags"),
    (
        "toggle_sidebar",
        Action::ToggleSidebar,
        "hide / show the sidebar",
    ),
    (
        "toggle_detail",
        Action::ToggleDetail,
        "hide / show the detail",
    ),
    ("edit_config", Action::EditConfig, "edit the settings"),
    ("help", Action::Help, "this help"),
    ("quit", Action::Quit, "quit"),
];

impl From<KeyPress> for Key {
    fn from(press: KeyPress) -> Self {
        let code = match press.code {
            config::KeyCode::Char(c) => KeyCode::Char(c),
            config::KeyCode::Enter => KeyCode::Enter,
            config::KeyCode::Esc => KeyCode::Esc,
            config::KeyCode::Tab => KeyCode::Tab,
            config::KeyCode::BackTab => KeyCode::BackTab,
            config::KeyCode::Backspace => KeyCode::Backspace,
            config::KeyCode::Up => KeyCode::Up,
            config::KeyCode::Down => KeyCode::Down,
            config::KeyCode::Left => KeyCode::Left,
            config::KeyCode::Right => KeyCode::Right,
            config::KeyCode::Home => KeyCode::Home,
            config::KeyCode::End => KeyCode::End,
            config::KeyCode::PageUp => KeyCode::PageUp,
            config::KeyCode::PageDown => KeyCode::PageDown,
        };
        let mut mods = KeyModifiers::NONE;
        if press.ctrl {
            mods |= KeyModifiers::CONTROL;
        }
        if press.alt {
            mods |= KeyModifiers::ALT;
        }
        Self(code, mods)
    }
}

impl Keymap {
    /// The table for `keys` (the config's `[keys]`). The five views share
    /// one help line (`1 … 5`) while they have their default keys.
    pub(crate) fn new(keys: &Keys) -> Self {
        let defaults = Keys::default();
        let views_default = (1..=5).all(|n| {
            let name = format!("view_{n}");
            keys.get(&name) == defaults.get(&name)
        });
        let mut group = GROUPS[0].1;
        let entries = HELP
            .iter()
            .map(|&(name, action, help)| {
                let sequences: Vec<Vec<Key>> = keys
                    .get(name)
                    .iter()
                    .map(|sequence| sequence.iter().map(|&press| Key::from(press)).collect())
                    .collect();
                let help = match action {
                    Action::OpenView(0) if views_default => {
                        Some(("Today Upcoming Inbox All Done", Some("1 … 5")))
                    }
                    Action::OpenView(_) if views_default => None,
                    _ => Some((help, None)),
                };
                if let Some((_, heading)) = GROUPS.iter().find(|(first, _)| *first == name) {
                    group = heading;
                }
                Entry {
                    action,
                    keys: sequences,
                    help,
                    group,
                }
            })
            .collect();
        Self {
            entries,
            pending: None,
        }
    }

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
                // The movement keys (and `g g`) scroll the help; its own key
                // closes it, remapped or not.
                let action = self.normal(key, now);
                if action == Some(Action::Help) {
                    return Some(Action::Cancel);
                }
                action.filter(|action| {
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
            // The box and the search line have their own fixed keys.
            Mode::Input(_) | Mode::Search => {
                self.pending = None;
                Some(Action::InputKey(event))
            }
            Mode::Confirm(_) => match key {
                _ if key == Key::ch('y') || key == Key::plain(KeyCode::Enter) => {
                    Some(Action::ConfirmYes)
                }
                _ if key == Key::ch('n') || key == Key::plain(KeyCode::Esc) => Some(Action::Cancel),
                _ => None,
            },
            Mode::Normal => self.normal(key, now),
        }
    }

    /// Drops the first key of a sequence once its second can no longer
    /// come, so the status bar stops showing `g…`.
    pub(crate) fn expire(&mut self, now: Instant) {
        if let Some((_, at)) = self.pending
            && now.saturating_duration_since(at) > SEQUENCE_WAIT
        {
            self.pending = None;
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

    /// How `action`'s first key is written (`,`, `g g`), if it has one.
    pub(crate) fn key_name(&self, action: Action) -> Option<String> {
        let entry = self.entries.iter().find(|e| e.action == action)?;
        entry.keys.first().map(|keys| sequence_text(keys))
    }

    /// The first key of a sequence being typed, for the status bar.
    pub(crate) fn pending(&self) -> Option<String> {
        self.pending.map(|(key, _)| key.name())
    }

    /// The help's key rows, without groups: the keys (`j | ↓`, `gg | home`) and what they
    /// do, in table order.
    #[cfg(test)]
    pub(crate) fn help_rows(&self) -> Vec<(String, &'static str)> {
        self.entries.iter().filter_map(help_row).collect()
    }

    /// The help overlay's lines: the rows under their groups' headings,
    /// with a gap before each heading but the first. A group whose actions
    /// all lost their keys is left out.
    pub(crate) fn help_lines(&self) -> Vec<HelpLine> {
        let mut lines = Vec::new();
        let mut group = None;
        for entry in &self.entries {
            let Some((keys, what)) = help_row(entry) else {
                continue;
            };
            if group != Some(entry.group) {
                if !lines.is_empty() {
                    lines.push(HelpLine::Blank);
                }
                lines.push(HelpLine::Heading(entry.group));
                group = Some(entry.group);
            }
            lines.push(HelpLine::Key(keys, what));
        }
        lines
    }
}

/// An entry's help row: its keys (alternatives split by ` | `) and what
/// it does; none without keys or help.
fn help_row(entry: &Entry) -> Option<(String, &'static str)> {
    let (what, label) = entry.help.filter(|_| !entry.keys.is_empty())?;
    let keys = label.map_or_else(
        || {
            let names: Vec<String> = entry.keys.iter().map(|seq| sequence_text(seq)).collect();
            names.join(" | ")
        },
        str::to_string,
    );
    Some((keys, what))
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
    use crate::config::Keys;
    use crate::model::ShortId;
    use crate::tui::app::{ConfirmKind, InputKind, PickKind};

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
    fn editing_keys_resolve() {
        let cases = [
            (ch('x'), Action::ToggleDone),
            (ch('a'), Action::Add),
            (ch('A'), Action::AddSubtask),
            (
                KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT),
                Action::AddSubtask,
            ),
            (ch('e'), Action::Edit),
            (ch('n'), Action::EditNotes),
            (ch('p'), Action::CyclePriority),
            (ch('>'), Action::Indent),
            (ch('<'), Action::Outdent),
            (ch('u'), Action::Undo),
            (ch('/'), Action::Search),
            (key(KeyCode::Esc), Action::ClearSearch),
        ];
        let mut map = Keymap::default();
        for (k, action) in cases {
            assert_eq!(normal(&mut map, k), Some(action), "{k:?}");
        }
        let now = Instant::now();
        assert_eq!(map.resolve(Mode::Normal, ch('d'), now), None);
        assert_eq!(map.pending(), Some("d".to_string()));
        assert_eq!(
            map.resolve(Mode::Normal, ch('d'), now),
            Some(Action::Delete)
        );
    }

    #[test]
    fn input_and_search_modes_pass_keys_through() {
        let mut map = Keymap::default();
        let now = Instant::now();
        let modes = [
            Mode::Input(InputKind::Add),
            Mode::Input(InputKind::Edit(ShortId::new(3).unwrap())),
            Mode::Search,
        ];
        for mode in modes {
            for k in [
                ch('q'),
                ch('j'),
                ch('d'),
                ch('d'),
                key(KeyCode::Esc),
                key(KeyCode::Enter),
                ctrl('w'),
            ] {
                assert_eq!(
                    map.resolve(mode, k, now),
                    Some(Action::InputKey(k)),
                    "{mode:?} {k:?}"
                );
            }
            assert_eq!(map.resolve(mode, ctrl('c'), now), Some(Action::Quit));
        }
    }

    #[test]
    fn confirm_keys() {
        let mut map = Keymap::default();
        let now = Instant::now();
        let confirm = Mode::Confirm(ConfirmKind::Delete(ShortId::new(1).unwrap()));
        let mut r = |k| map.resolve(confirm, k, now);
        assert_eq!(r(ch('y')), Some(Action::ConfirmYes));
        assert_eq!(r(key(KeyCode::Enter)), Some(Action::ConfirmYes));
        assert_eq!(r(ch('n')), Some(Action::Cancel));
        assert_eq!(r(key(KeyCode::Esc)), Some(Action::Cancel));
        assert_eq!(r(ch('x')), None);
        assert_eq!(r(ch('q')), None);
    }

    #[test]
    fn expire_clears_a_late_pending_key() {
        let mut map = Keymap::default();
        let now = Instant::now();
        map.resolve(Mode::Normal, ch('g'), now);
        map.expire(now + Duration::from_millis(500));
        assert_eq!(map.pending(), Some("g".to_string()));
        map.expire(now + Duration::from_millis(1100));
        assert_eq!(map.pending(), None);
    }

    #[test]
    fn help_lists_the_editing_keys() {
        let rows = Keymap::default().help_rows();
        let find = |desc: &str| {
            rows.iter()
                .find(|(_, d)| *d == desc)
                .map(|(k, _)| k.as_str())
        };
        assert_eq!(find("done / reopen"), Some("x"));
        assert_eq!(find("add a task"), Some("a"));
        assert_eq!(find("add a subtask"), Some("A"));
        assert_eq!(find("edit"), Some("e"));
        assert_eq!(find("notes in your editor"), Some("n"));
        assert_eq!(find("delete"), Some("dd"));
        assert_eq!(find("cycle priority"), Some("p"));
        assert_eq!(find("make a subtask"), Some(">"));
        assert_eq!(find("promote"), Some("<"));
        assert_eq!(find("undo"), Some("u"));
        assert_eq!(find("search"), Some("/"));
        assert_eq!(find("clear the search"), Some("esc"));
    }

    #[test]
    fn help_rows_come_from_the_table() {
        let rows = Keymap::default().help_rows();
        let find = |desc: &str| {
            rows.iter()
                .find(|(_, d)| *d == desc)
                .map(|(k, _)| k.as_str())
        };
        assert_eq!(find("move down"), Some("j | ↓"));
        assert_eq!(find("top"), Some("gg | home"));
        assert_eq!(find("half a page down"), Some("ctrl-d"));
        assert_eq!(find("Today Upcoming Inbox All Done"), Some("1 … 5"));
        assert_eq!(find("quit"), Some("q"));
    }

    // ---- keys from the config (TUI PR 3) ---------------------------------

    fn keys(text: &str) -> Keys {
        crate::config::Config::parse(&format!("[keys]\n{text}"))
            .unwrap()
            .keys
    }

    #[test]
    fn keymap_follows_the_config() {
        let mut map = Keymap::new(&keys("quit = \"Q\"\ndelete = \"ctrl-x\""));
        assert_eq!(normal(&mut map, ch('Q')), Some(Action::Quit));
        assert_eq!(normal(&mut map, ch('q')), None);
        assert_eq!(normal(&mut map, ctrl('x')), Some(Action::Delete));
        assert_eq!(normal(&mut map, ch('d')), None);
        assert_eq!(map.pending(), None, "d no longer starts a sequence");
        // Everything else keeps its default.
        assert_eq!(normal(&mut map, ch('j')), Some(Action::MoveDown));
    }

    #[test]
    fn comma_edits_the_config() {
        let mut map = Keymap::default();
        // Twice, so a stray `,` doesn't open the editor.
        assert_eq!(normal(&mut map, ch(',')), None);
        assert_eq!(map.pending(), Some(",".to_string()));
        assert_eq!(normal(&mut map, ch(',')), Some(Action::EditConfig));
        let rows = map.help_rows();
        assert!(
            rows.contains(&(",,".to_string(), "edit the settings")),
            "{rows:?}"
        );
    }

    #[test]
    fn help_shows_remapped_keys() {
        let rows = Keymap::new(&keys("quit = [\"Q\"]")).help_rows();
        assert!(rows.contains(&("Q".to_string(), "quit")), "{rows:?}");
        let rows = Keymap::new(&keys("view_1 = [\"!\"]")).help_rows();
        let views: Vec<_> = rows
            .iter()
            .filter(|(_, d)| ["Today", "Upcoming", "Inbox", "All", "Done"].contains(d))
            .cloned()
            .collect();
        assert_eq!(
            views,
            [
                ("!".to_string(), "Today"),
                ("2".to_string(), "Upcoming"),
                ("3".to_string(), "Inbox"),
                ("4".to_string(), "All"),
                ("5".to_string(), "Done"),
            ]
        );
        assert!(!rows.iter().any(|(k, _)| k == "1 … 5"));
    }

    #[test]
    fn unbound_actions_leave_the_help() {
        let map = Keymap::new(&keys("help = []"));
        assert!(!map.help_rows().iter().any(|(_, d)| *d == "this help"));
        assert_eq!(
            Keymap::default().help_rows().len() - 1,
            map.help_rows().len()
        );
    }

    #[test]
    fn help_table_names_every_config_action() {
        let names: Vec<&str> = HELP.iter().map(|(name, _, _)| *name).collect();
        let actions: Vec<&str> = crate::config::ACTIONS.iter().map(|(a, _)| *a).collect();
        assert_eq!(names, actions);
    }

    #[test]
    fn sequences_are_written_together_and_alternatives_split_by_a_bar() {
        let rows = Keymap::new(&keys(
            "delete = [\"ctrl-x ctrl-d\"]\nquit = [\"space\", \"Q\"]\ntop = [\"g home\"]",
        ))
        .help_rows();
        let find = |desc: &str| {
            rows.iter()
                .find(|(_, d)| *d == desc)
                .map(|(k, _)| k.clone())
        };
        assert_eq!(find("delete").as_deref(), Some("ctrl-x ctrl-d"));
        assert_eq!(find("quit").as_deref(), Some("space | Q"));
        assert_eq!(find("top").as_deref(), Some("g home"));
        assert_eq!(find("bottom").as_deref(), Some("G | end"));
    }

    #[test]
    fn help_is_grouped() {
        let map = Keymap::default();
        let lines = map.help_lines();
        let headings: Vec<&str> = lines
            .iter()
            .filter_map(|line| match line {
                HelpLine::Heading(heading) => Some(*heading),
                _ => None,
            })
            .collect();
        assert_eq!(headings, ["Move", "Change", "Find", "Show", "General"]);
        assert_eq!(lines[0], HelpLine::Heading("Move"));
        assert_eq!(lines[1], HelpLine::Key("j | ↓".to_string(), "move down"));
        let change = lines
            .iter()
            .position(|line| *line == HelpLine::Heading("Change"))
            .unwrap();
        assert_eq!(lines[change - 1], HelpLine::Blank);
        assert_eq!(
            lines[change + 1],
            HelpLine::Key("x".to_string(), "done / reopen")
        );
        assert_eq!(lines.len(), map.help_rows().len() + 5 + 4);
        assert_eq!(lines.last(), Some(&HelpLine::Key("q".to_string(), "quit")));
    }

    #[test]
    fn an_empty_group_loses_its_heading() {
        let lines = Keymap::new(&keys("edit_config = []\nhelp = []\nquit = []")).help_lines();
        assert!(!lines.contains(&HelpLine::Heading("General")));
        assert_ne!(lines.last(), Some(&HelpLine::Blank));
    }

    #[test]
    fn readme_lists_every_default_key() {
        let readme = include_str!("../../README.md");
        for (keys, what) in Keymap::default().help_rows() {
            let cell = format!("| {what} |");
            let line = readme
                .lines()
                .find(|line| line.contains(&cell))
                .unwrap_or_else(|| panic!("README's key table has no row for {what:?}"));
            for key in keys.split(" | ") {
                assert!(
                    line.contains(&format!("`{key}`")),
                    "README's row for {what:?} lacks `{key}`: {line}"
                );
            }
        }
    }

    #[test]
    fn a_remapped_help_key_also_closes_the_help() {
        let mut map = Keymap::new(&keys("help = [\"H\"]"));
        let now = Instant::now();
        assert_eq!(map.resolve(Mode::Normal, ch('H'), now), Some(Action::Help));
        assert_eq!(map.resolve(Mode::Help, ch('H'), now), Some(Action::Cancel));
        assert_eq!(map.resolve(Mode::Help, ch('?'), now), Some(Action::Cancel));
    }
}
