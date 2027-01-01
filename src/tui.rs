//! The full-screen terminal UI (`fdo` / `fdo tui`): an Elm-style loop over
//! the same service the CLI uses (spec §4.3).

mod action;
mod app;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "used by the edit boxes and search from the next commit"
    )
)]
mod input;
mod keymap;
pub(crate) mod theme;
mod update;
mod widgets;

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{self, Event};
use ratatui::crossterm::{cursor, execute};
use signal_hook::consts::{SIGHUP, SIGINT, SIGQUIT, SIGTERM};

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
        let _ = execute!(io::stdout(), cursor::Show);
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
pub(crate) fn run(service: &mut TaskService, options: Options) -> Result<()> {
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

    let mut terminal = ratatui::try_init().map_err(io_error("cannot set up the terminal"))?;
    let restore = Restore;
    let size = terminal
        .size()
        .map_err(io_error("cannot read the terminal size"))?;
    let mut app = App::new(service, options, (size.width, size.height))?;
    let mut keymap = Keymap::default();
    let outcome = event_loop(
        &mut app,
        &mut keymap,
        service,
        &mut |app, keymap| {
            terminal
                .draw(|frame| widgets::render(app, keymap, frame))
                .map(|_| ())
        },
        &mut |timeout| {
            if event::poll(timeout)? {
                event::read().map(Some)
            } else {
                Ok(None)
            }
        },
        &|| {
            flags
                .iter()
                .find(|(_, flag)| flag.load(Ordering::Relaxed))
                .map(|(signal, _)| *signal)
        },
    )?;
    drop(restore);
    if let Outcome::Signal(signal) = outcome {
        std::process::exit(128 + signal);
    }
    Ok(())
}

/// Draws, waits up to [`TICK`] for an event, and carries it out, until
/// the user quits or `stop` reports a signal. A key goes through the key
/// table; no event is a tick; a resize re-lays the screen.
fn event_loop(
    app: &mut App,
    keymap: &mut Keymap,
    service: &mut TaskService,
    draw: &mut dyn FnMut(&App, &Keymap) -> io::Result<()>,
    next_event: &mut dyn FnMut(Duration) -> io::Result<Option<Event>>,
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
        draw(app, keymap).map_err(io_error("cannot draw the screen"))?;
        let action = match next_event(TICK).map_err(io_error("cannot read the terminal"))? {
            None => {
                keymap.expire(Instant::now());
                Some(Action::Tick)
            }
            Some(Event::Key(key)) => keymap.resolve(app.mode, key, Instant::now()),
            Some(Event::Resize(width, height)) => Some(Action::Resize(width, height)),
            Some(_) => None,
        };
        if let Some(action) = action
            && update::update(app, action, service)?.contains(&Effect::Quit)
        {
            return Ok(Outcome::Quit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FixedClock;
    use crate::service::Settings;
    use crate::service::test_support::*;
    use crate::store::Store;
    use crate::tui::app::fixture::*;
    use jiff::tz::TimeZone;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use std::collections::VecDeque;

    fn key(c: char) -> Event {
        Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
    }

    /// Runs the loop over `events` (then `q` forever) on a test screen.
    fn run_loop(
        app: &mut App,
        s: &mut TaskService,
        events: Vec<Option<Event>>,
        before_each: &mut dyn FnMut(usize),
        stop: &dyn Fn() -> Option<i32>,
    ) -> Result<Outcome> {
        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        let mut keymap = Keymap::default();
        let mut queue: VecDeque<Option<Event>> = events.into();
        let mut n = 0;
        event_loop(
            app,
            &mut keymap,
            s,
            &mut |app, keymap| {
                terminal
                    .draw(|frame| widgets::render(app, keymap, frame))
                    .map(|_| ())
                    .map_err(|never| match never {})
            },
            &mut |_timeout| {
                before_each(n);
                n += 1;
                Ok(queue.pop_front().unwrap_or_else(|| Some(key('q'))))
            },
            stop,
        )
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
