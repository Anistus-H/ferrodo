//! The full-screen terminal UI (`fdo` / `fdo tui`): an Elm-style loop over
//! the same service the CLI uses (spec §4.3).

mod action;
mod app;
mod input;
mod keymap;
pub(crate) mod theme;
mod update;
mod widgets;

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event};
use ratatui::crossterm::{cursor, execute, terminal};
use ratatui::layout::Rect;
use signal_hook::consts::{SIGHUP, SIGINT, SIGQUIT, SIGTERM};

use crate::cli::editor::NoteEditor;
use crate::config::Keys;
use crate::error::{Error, Result};
use crate::service::TaskService;
use action::{Action, Effect};
use app::App;
pub(crate) use app::Options;
use keymap::Keymap;

/// How often the loop wakes without a key, to check for changes made by
/// other processes (spec §13.4).
const TICK: Duration = Duration::from_millis(250);

/// How the loop ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    /// `q` or `ctrl-c`.
    Quit,
    /// One of [`STOP_SIGNALS`], with its number.
    Signal(i32),
}

/// Restores the terminal when dropped, so every way out of [`run`] —
/// quitting, an error, a signal — leaves the terminal usable: normal mode,
/// the main screen, the cursor shown. Never panics (the terminal may be
/// gone after a hangup).
struct Restore;

impl Drop for Restore {
    fn drop(&mut self) {
        let _ = ratatui::try_restore();
        let _ = execute!(io::stdout(), cursor::Show, event::DisableBracketedPaste);
    }
}

/// What the loop draws on and reads from: the terminal, or a test screen.
trait Screen {
    fn draw(&mut self, app: &App, keymap: &Keymap) -> io::Result<()>;
    /// The next event, or `None` after `timeout` without one.
    fn next_event(&mut self, timeout: Duration) -> io::Result<Option<Event>>;
    /// Steps aside and lets the user edit `initial` (see
    /// [`NoteEditor::edit`]). The outer error is the terminal's (fatal); the
    /// inner result is the editor's.
    fn edit_notes(&mut self, initial: &str, name: &str) -> io::Result<update::Edited>;
}

/// The real terminal and the user's editor.
struct TerminalScreen<'a> {
    terminal: DefaultTerminal,
    editor: &'a dyn NoteEditor,
}

impl Screen for TerminalScreen<'_> {
    fn draw(&mut self, app: &App, keymap: &Keymap) -> io::Result<()> {
        self.terminal
            .draw(|frame| widgets::render(app, keymap, frame))
            .map(|_| ())
    }

    fn next_event(&mut self, timeout: Duration) -> io::Result<Option<Event>> {
        if event::poll(timeout)? {
            event::read().map(Some)
        } else {
            Ok(None)
        }
    }

    /// Gives the editor the normal screen (cooked mode, cursor shown), then
    /// takes the terminal back and redraws everything.
    fn edit_notes(&mut self, initial: &str, name: &str) -> io::Result<update::Edited> {
        ratatui::try_restore()?;
        execute!(io::stdout(), cursor::Show, event::DisableBracketedPaste)?;
        let result = self.editor.edit(initial, name);
        terminal::enable_raw_mode()?;
        execute!(
            io::stdout(),
            terminal::EnterAlternateScreen,
            event::EnableBracketedPaste
        )?;
        // Clears and forces a full redraw at the current size. (Not
        // `clear`, which asks the terminal where the cursor is and fails
        // when no answer comes.)
        let size = self.terminal.size()?;
        self.terminal
            .resize(Rect::new(0, 0, size.width, size.height))?;
        Ok(result)
    }
}

/// The signals that end the TUI cleanly (spec §13.4 names SIGTERM and
/// SIGHUP; SIGINT and SIGQUIT sent with `kill` would otherwise leave the
/// terminal in raw mode).
const STOP_SIGNALS: [i32; 4] = [SIGTERM, SIGHUP, SIGINT, SIGQUIT];

/// Runs the TUI until the user quits. Takes over the terminal (alternate
/// screen, raw mode) and gives it back on every exit; a panic restores it
/// too (ratatui's panic hook, which then runs fdo's crash report). SIGTERM,
/// SIGHUP, SIGINT and SIGQUIT restore it and exit with 128 + the signal
/// number.
///
/// # Errors
///
/// Terminal errors, and database errors while reading tasks.
pub(crate) fn run(
    service: &mut TaskService,
    options: Options,
    keys: &Keys,
    editor: &dyn NoteEditor,
) -> Result<()> {
    let io_error = |context: &str| {
        let context = context.to_string();
        move |source| Error::Io { context, source }
    };
    let flags: Vec<(i32, Arc<AtomicBool>)> = STOP_SIGNALS
        .iter()
        .map(|&signal| (signal, Arc::new(AtomicBool::new(false))))
        .collect();
    for (signal, flag) in &flags {
        signal_hook::flag::register(*signal, Arc::clone(flag))
            .map_err(io_error("cannot watch for signals"))?;
    }

    let terminal = ratatui::try_init().map_err(io_error("cannot set up the terminal"))?;
    let restore = Restore;
    // A paste arrives as one event, so its line breaks aren't `enter`.
    execute!(io::stdout(), event::EnableBracketedPaste)
        .map_err(io_error("cannot set up the terminal"))?;
    let size = terminal
        .size()
        .map_err(io_error("cannot read the terminal size"))?;
    let mut app = App::new(service, options, (size.width, size.height))?;
    let mut keymap = Keymap::new(keys);
    app.help_len = keymap.help_rows().len();
    let mut screen = TerminalScreen { terminal, editor };
    let outcome = event_loop(&mut app, &mut keymap, service, &mut screen, &|| {
        flags
            .iter()
            .find(|(_, flag)| flag.load(Ordering::Relaxed))
            .map(|(signal, _)| *signal)
    })?;
    drop(restore);
    if let Outcome::Signal(signal) = outcome {
        std::process::exit(128 + signal);
    }
    Ok(())
}

/// Draws, waits up to [`TICK`] for an event, and carries it out, until
/// the user quits or `stop` reports a signal. A key goes through the key
/// table; no event is a tick; a resize re-lays the screen. `n` steps aside
/// for the editor.
fn event_loop(
    app: &mut App,
    keymap: &mut Keymap,
    service: &mut TaskService,
    screen: &mut dyn Screen,
    stop: &dyn Fn() -> Option<i32>,
) -> Result<Outcome> {
    let io_error = |context: &'static str| {
        move |source| Error::Io {
            context: context.to_string(),
            source,
        }
    };
    loop {
        if let Some(signal) = stop() {
            return Ok(Outcome::Signal(signal));
        }
        screen
            .draw(app, keymap)
            .map_err(io_error("cannot draw the screen"))?;
        let event = screen
            .next_event(TICK)
            .map_err(io_error("cannot read the terminal"))?;
        let action = match event {
            None => {
                keymap.expire(Instant::now());
                Some(Action::Tick)
            }
            Some(Event::Key(key)) => keymap.resolve(app.mode, key, Instant::now()),
            Some(Event::Resize(width, height)) => Some(Action::Resize(width, height)),
            Some(Event::Paste(text)) => {
                update::paste(app, &text, service)?;
                None
            }
            Some(_) => None,
        };
        let Some(action) = action else {
            continue;
        };
        for effect in update::update(app, action, service)? {
            match effect {
                Effect::Quit => return Ok(Outcome::Quit),
                Effect::EditNotes(id) => {
                    update::edit_notes(app, service, id, &mut |initial, name| {
                        screen.edit_notes(initial, name)
                    })
                    .map_err(io_error("cannot take the terminal back from the editor"))?;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::editor::{Draft, NoteEditor, ShellEditor};
    use crate::clock::FixedClock;
    use crate::model::ShortId;
    use crate::service::test_support::*;
    use crate::service::{EditOptions, Settings};
    use crate::store::Store;
    use crate::tui::app::fixture::*;
    use jiff::tz::TimeZone;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use std::cell::Cell;
    use std::collections::VecDeque;

    fn key(c: char) -> Event {
        Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
    }

    type FakeEditor<'a> = Box<dyn FnMut(&str, &str) -> Result<Option<Draft>> + 'a>;

    /// A screen over a test backend: scripted events (then `q` forever), a
    /// hook before each read, and a fake editor that records what it was
    /// given.
    struct TestScreen<'a> {
        terminal: Terminal<TestBackend>,
        events: VecDeque<Option<Event>>,
        before_each: &'a mut dyn FnMut(usize),
        reads: usize,
        editor: FakeEditor<'a>,
        edited: Vec<(String, String)>,
    }

    impl<'a> TestScreen<'a> {
        fn new(events: Vec<Option<Event>>, before_each: &'a mut dyn FnMut(usize)) -> Self {
            Self {
                terminal: Terminal::new(TestBackend::new(120, 30)).unwrap(),
                events: events.into(),
                before_each,
                reads: 0,
                editor: Box::new(|_, _| panic!("the editor should not open")),
                edited: Vec::new(),
            }
        }
    }

    impl Screen for TestScreen<'_> {
        fn draw(&mut self, app: &App, keymap: &Keymap) -> io::Result<()> {
            self.terminal
                .draw(|frame| widgets::render(app, keymap, frame))
                .map(|_| ())
                .map_err(|never| match never {})
        }

        fn next_event(&mut self, _timeout: Duration) -> io::Result<Option<Event>> {
            (self.before_each)(self.reads);
            self.reads += 1;
            Ok(self.events.pop_front().unwrap_or_else(|| Some(key('q'))))
        }

        fn edit_notes(&mut self, initial: &str, name: &str) -> io::Result<update::Edited> {
            self.edited.push((initial.to_string(), name.to_string()));
            Ok((self.editor)(initial, name))
        }
    }

    /// Runs the loop over `events` (then `q` forever) on a test screen.
    fn run_loop(
        app: &mut App,
        s: &mut TaskService,
        events: Vec<Option<Event>>,
        before_each: &mut dyn FnMut(usize),
        stop: &dyn Fn() -> Option<i32>,
    ) -> Result<Outcome> {
        let mut screen = TestScreen::new(events, before_each);
        event_loop(app, &mut Keymap::default(), s, &mut screen, stop)
    }

    /// Presses `keys` with `editor` as the editor, then stops (as a signal
    /// would, so the last message is still there). Returns what the editor
    /// was given.
    fn press_with_editor(
        app: &mut App,
        s: &mut TaskService,
        keys: &str,
        editor: FakeEditor<'_>,
    ) -> Vec<(String, String)> {
        let events: Vec<Option<Event>> = keys.chars().map(|c| Some(key(c))).collect();
        let count = events.len();
        let mut nothing = |_| {};
        let mut screen = TestScreen::new(events, &mut nothing);
        screen.editor = editor;
        let calls = Cell::new(0);
        let stop = || {
            calls.set(calls.get() + 1);
            (calls.get() > count).then_some(0)
        };
        let outcome = event_loop(app, &mut Keymap::default(), s, &mut screen, &stop).unwrap();
        assert_eq!(outcome, Outcome::Signal(0));
        screen.edited
    }

    fn message(app: &App) -> Option<(&str, bool)> {
        app.message.as_ref().map(|m| (m.text.as_str(), m.error))
    }

    fn notes(s: &mut TaskService, id: u64) -> Option<String> {
        by_short_id(s, id).unwrap().notes
    }

    /// The fixture with notes on task 1, selected.
    fn with_notes() -> (tempfile::TempDir, TaskService, App) {
        let (tmp, mut s) = service();
        fixture(&mut s);
        let options = EditOptions {
            notes: Some("old notes".to_string()),
            ..EditOptions::default()
        };
        s.edit(ShortId::new(1).unwrap(), "", options).unwrap();
        let mut app = app(&mut s);
        select(&mut app, 1);
        (tmp, s, app)
    }

    #[test]
    fn n_opens_the_editor_with_the_notes_and_saves() {
        let (_tmp, mut s, mut app) = with_notes();
        let edited = press_with_editor(
            &mut app,
            &mut s,
            "n",
            Box::new(|_, _| Ok(Some(Draft::new("new notes")))),
        );
        assert_eq!(edited, [("old notes".to_string(), "1".to_string())]);
        assert_eq!(notes(&mut s, 1).as_deref(), Some("new notes"));
        assert_eq!(message(&app), Some(("edited 1 · u to undo", false)));
        assert_eq!(app.selected().unwrap().notes.as_deref(), Some("new notes"));
    }

    #[test]
    fn n_unchanged_writes_nothing() {
        let (_tmp, mut s, mut app) = with_notes();
        press_with_editor(&mut app, &mut s, "n", Box::new(|_, _| Ok(None)));
        assert_eq!(message(&app), Some(("notes unchanged", false)));
        assert_eq!(s.undo().unwrap().as_deref(), Some("edit 1"));
    }

    #[test]
    fn n_editor_failure_keeps_the_tui_running() {
        let (_tmp, mut s, mut app) = with_notes();
        let failing = |_: &str, _: &str| {
            Err(Error::Editor {
                reason: "cannot run the editor \"vim\"".to_string(),
                hint: Some("check $VISUAL or $EDITOR".to_string()),
            })
        };
        press_with_editor(&mut app, &mut s, "nj", Box::new(failing));
        assert_eq!(
            message(&app),
            None,
            "the next key clears the message as usual"
        );
        press_with_editor(&mut app, &mut s, "n", Box::new(failing));
        assert_eq!(
            message(&app),
            Some((
                "cannot run the editor \"vim\" · check $VISUAL or $EDITOR",
                true
            ))
        );
        assert_eq!(notes(&mut s, 1).as_deref(), Some("old notes"));
    }

    #[test]
    fn n_save_failure_keeps_the_notes_file() {
        let (tmp, mut s, mut app) = with_notes();
        let path = tmp.path().join("ferrodo.db");
        // The task is deleted (by another fdo) while the editor is open.
        let editor = move |initial: &str, name: &str| {
            let store = Store::open(&path).unwrap();
            let clock = Box::new(FixedClock::new(now(), TimeZone::UTC));
            let mut other = TaskService::new(store, clock, Settings::default());
            other.delete(&[ShortId::new(1).unwrap()], false).unwrap();
            ShellEditor::with_command("printf 'typed notes' >").edit(initial, name)
        };
        press_with_editor(&mut app, &mut s, "n", Box::new(editor));
        let (text, error) = message(&app).unwrap();
        assert!(error, "{text}");
        let (reason, kept) = text
            .split_once(" · your notes are saved in ")
            .unwrap_or_else(|| panic!("{text}"));
        assert_eq!(reason, Error::TaskNotFound { id: 1 }.to_string());
        assert_eq!(std::fs::read_to_string(kept).unwrap(), "typed notes");
        std::fs::remove_file(kept).unwrap();
    }

    #[test]
    fn n_with_nothing_selected_does_nothing() {
        let (_tmp, mut s) = service();
        let mut app = app(&mut s);
        let edited = press_with_editor(
            &mut app,
            &mut s,
            "n",
            Box::new(|_, _| panic!("no task, no editor")),
        );
        assert_eq!(edited, Vec::new());
        assert_eq!(message(&app), None);
    }

    #[test]
    fn event_loop_pastes_into_the_box() {
        let (_tmp, mut s) = service();
        fixture(&mut s);
        let mut app = app(&mut s);
        let events = vec![
            Some(key('a')),
            Some(Event::Paste("Buy milk\nq".to_string())),
        ];
        let mut nothing = |_| {};
        let mut screen = TestScreen::new(events, &mut nothing);
        let calls = Cell::new(0);
        let stop = || {
            calls.set(calls.get() + 1);
            (calls.get() > 2).then_some(0)
        };
        event_loop(&mut app, &mut Keymap::default(), &mut s, &mut screen, &stop).unwrap();
        assert_eq!(app.input.text(), "due:today Buy milk q");
    }

    #[test]
    fn event_loop_quits_on_q() {
        let (_tmp, mut s) = service();
        fixture(&mut s);
        let mut app = app(&mut s);
        let outcome = run_loop(
            &mut app,
            &mut s,
            vec![Some(key('j')), Some(key('q'))],
            &mut |_| {},
            &|| None,
        );
        assert_eq!(outcome.unwrap(), Outcome::Quit);
        assert_eq!(app.list_cursor, 1);
    }

    #[test]
    fn event_loop_ticks_when_idle() {
        let (tmp, mut s) = service();
        fixture(&mut s);
        let mut app = app(&mut s);
        let path = tmp.path().join("ferrodo.db");
        let mut write = |n: usize| {
            if n == 0 {
                let store = Store::open(&path).unwrap();
                let clock = Box::new(FixedClock::new(now(), TimeZone::UTC));
                let mut other = TaskService::new(store, clock, Settings::default());
                add(&mut other, "From another window due:today");
            }
        };
        run_loop(&mut app, &mut s, vec![None], &mut write, &|| None).unwrap();
        assert_eq!(task_ids(&app), [1, 2, 3, 4, 10]);
    }

    #[test]
    fn event_loop_stops_on_a_signal() {
        let (_tmp, mut s) = service();
        let mut app = app(&mut s);
        let outcome = run_loop(&mut app, &mut s, vec![None, None], &mut |_| {}, &|| {
            Some(15)
        });
        assert_eq!(outcome.unwrap(), Outcome::Signal(15));
    }

    #[test]
    fn event_loop_returns_update_errors() {
        let (tmp, mut s) = service();
        fixture(&mut s);
        let mut app = app(&mut s);
        let path = tmp.path().join("ferrodo.db");
        let mut break_db = |n: usize| {
            if n == 0 {
                let conn = rusqlite::Connection::open(&path).unwrap();
                conn.execute_batch("DROP TABLE task_tags").unwrap();
            }
        };
        let result = run_loop(&mut app, &mut s, vec![None], &mut break_db, &|| None);
        assert!(
            matches!(result, Err(crate::Error::Database { .. })),
            "{result:?}"
        );
    }
}
