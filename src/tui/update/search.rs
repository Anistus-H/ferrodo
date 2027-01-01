//! Live search (`/`, spec §8.2): the search line filters the current view
//! with the CLI's filter words on every keystroke. A query that doesn't
//! parse yet keeps the last good rows (see [`App::reload`]).

use ratatui::crossterm::event::KeyEvent;

use crate::error::Result;
use crate::service::TaskService;
use crate::tui::app::{App, Mode};
use crate::tui::input::{Input, InputEvent};

/// A key on the search line: typing filters at once, `enter` keeps the
/// search and leaves the line, `esc` drops it.
pub(super) fn search_key(app: &mut App, key: KeyEvent, service: &mut TaskService) -> Result<()> {
    match app.search.handle(key) {
        InputEvent::Changed => app.reload(service)?,
        InputEvent::Submit => app.mode = Mode::Normal,
        InputEvent::Cancel => {
            app.mode = Mode::Normal;
            clear_search(app, service)?;
        }
        InputEvent::Moved | InputEvent::Ignored => {}
    }
    Ok(())
}

/// Drops the search and shows the whole view again.
pub(super) fn clear_search(app: &mut App, service: &mut TaskService) -> Result<()> {
    app.search = Input::default();
    app.search_error = None;
    app.reload(service)
}

#[cfg(test)]
mod tests {
    use ratatui::crossterm::event::{KeyCode, KeyModifiers};

    use super::*;
    use crate::clock::FixedClock;
    use crate::service::test_support::*;
    use crate::service::{Settings, View};
    use crate::store::Store;
    use crate::tui::action::Action;
    use crate::tui::app::Mode;
    use crate::tui::app::fixture::*;
    use crate::tui::update::update;
    use jiff::tz::TimeZone;

    fn ready() -> (tempfile::TempDir, TaskService, App) {
        let (tmp, mut s) = service();
        fixture(&mut s);
        let mut app = app(&mut s);
        open(&mut app, &mut s, View::All);
        (tmp, s, app)
    }

    fn run(app: &mut App, s: &mut TaskService, actions: &[Action]) {
        for &action in actions {
            update(app, action, s).unwrap();
        }
    }

    fn key(code: KeyCode) -> Action {
        Action::InputKey(KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn type_text(app: &mut App, s: &mut TaskService, text: &str) {
        for c in text.chars() {
            run(app, s, &[key(KeyCode::Char(c))]);
        }
    }

    /// Another `fdo` on the same database.
    fn second(tmp: &tempfile::TempDir) -> TaskService {
        let store = Store::open(&tmp.path().join("ferrodo.db")).unwrap();
        let clock = Box::new(FixedClock::new(now(), TimeZone::UTC));
        TaskService::new(store, clock, Settings::default())
    }

    #[test]
    fn search_narrows_live() {
        let (_tmp, mut s, mut app) = ready();
        let all = task_ids(&app);
        run(&mut app, &mut s, &[Action::Search]);
        assert_eq!(app.mode, Mode::Search);
        type_text(&mut app, &mut s, "@work");
        assert_eq!(task_ids(&app), [1, 2, 3, 4]);
        assert_eq!(app.search_error, None);
        assert_ne!(task_ids(&app), all);
    }

    #[test]
    fn search_keeps_the_last_good_rows_on_a_half_typed_word() {
        let (_tmp, mut s, mut app) = ready();
        run(&mut app, &mut s, &[Action::Search]);
        type_text(&mut app, &mut s, "Fix p:h");
        assert_eq!(task_ids(&app), [1]);
        // Changing the priority: `p:` alone doesn't parse.
        run(&mut app, &mut s, &[key(KeyCode::Backspace)]);
        assert_eq!(task_ids(&app), [1]);
        let error = app.search_error.clone().unwrap();
        assert!(error.contains("p:"), "{error}");
        type_text(&mut app, &mut s, "m");
        assert_eq!(task_ids(&app), Vec::<u64>::new());
        assert_eq!(app.search_error, None);
    }

    #[test]
    fn enter_keeps_the_search_esc_clears_it() {
        let (_tmp, mut s, mut app) = ready();
        let all = task_ids(&app);
        run(&mut app, &mut s, &[Action::Search]);
        type_text(&mut app, &mut s, "milk");
        run(&mut app, &mut s, &[key(KeyCode::Enter)]);
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.search.text(), "milk");
        assert_eq!(task_ids(&app), [5]);
        // `/` again edits the same search.
        run(&mut app, &mut s, &[Action::Search]);
        assert_eq!(app.search.text(), "milk");
        run(&mut app, &mut s, &[key(KeyCode::Esc)]);
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.search.text(), "");
        assert_eq!(task_ids(&app), all);
    }

    #[test]
    fn esc_in_normal_clears_an_active_search() {
        let (_tmp, mut s, mut app) = ready();
        let all = task_ids(&app);
        run(&mut app, &mut s, &[Action::Search]);
        type_text(&mut app, &mut s, "milk p:");
        run(&mut app, &mut s, &[key(KeyCode::Enter)]);
        assert!(app.search_error.is_some());
        run(&mut app, &mut s, &[Action::ClearSearch]);
        assert_eq!(app.search.text(), "");
        assert_eq!(app.search_error, None);
        assert_eq!(task_ids(&app), all);
    }

    #[test]
    fn switching_views_clears_the_search() {
        let (_tmp, mut s, mut app) = ready();
        run(&mut app, &mut s, &[Action::Search]);
        type_text(&mut app, &mut s, "zzz");
        run(
            &mut app,
            &mut s,
            &[key(KeyCode::Enter), Action::OpenView(2)],
        );
        assert_eq!(app.search.text(), "");
        assert_eq!(task_ids(&app), [5]);
    }

    #[test]
    fn search_with_show_done_adds_is_all_unless_given() {
        let (_tmp, mut s, mut app) = ready();
        assert_eq!(app.filter(), "");
        app.show_done = true;
        assert_eq!(app.filter(), "is:all");
        app.search = Input::new("milk ");
        assert_eq!(app.filter(), "milk is:all");
        app.search = Input::new("is:done chore");
        assert_eq!(app.filter(), "is:done chore");
        app.search = Input::new("IS:open");
        assert_eq!(app.filter(), "IS:open");
        // Today's `.` adds today's done tasks from the Done view instead.
        open(&mut app, &mut s, View::Today);
        app.search = Input::new("milk");
        assert_eq!(app.filter(), "milk");
        open(&mut app, &mut s, View::Done);
        assert_eq!(app.filter(), "milk");
    }

    #[test]
    fn search_applies_to_the_done_tasks_dot_adds_in_today() {
        let (_tmp, mut s, mut app) = ready();
        open(&mut app, &mut s, View::Today);
        run(&mut app, &mut s, &[Action::ShowDone]);
        assert!(task_ids(&app).contains(&6));
        run(&mut app, &mut s, &[Action::Search]);
        type_text(&mut app, &mut s, "write");
        assert_eq!(task_ids(&app), [2, 3, 4]);
    }

    #[test]
    fn search_survives_a_live_reload_with_a_bad_query() {
        let (tmp, mut s, mut app) = ready();
        run(&mut app, &mut s, &[Action::Search]);
        type_text(&mut app, &mut s, "Fix p:h");
        run(&mut app, &mut s, &[key(KeyCode::Backspace)]);
        assert_eq!(task_ids(&app), [1]);
        let mut other = second(&tmp);
        other
            .add("Fix the fence", crate::service::AddOptions::default())
            .unwrap();
        update(&mut app, Action::Tick, &mut s).unwrap();
        assert_eq!(task_ids(&app), [1]);
        assert_eq!(app.search.text(), "Fix p:");
        assert!(app.search_error.is_some());
        assert_eq!(app.mode, Mode::Search);
        // A toggle's reload with the bad query doesn't fail either.
        run(&mut app, &mut s, &[key(KeyCode::Enter), Action::ShowTags]);
        run(&mut app, &mut s, &[Action::ShowDone]);
        assert_eq!(task_ids(&app), [1]);
    }

    #[test]
    fn a_bad_search_left_active_still_shows_changes() {
        let (tmp, mut s, mut app) = ready();
        run(&mut app, &mut s, &[Action::Search]);
        type_text(&mut app, &mut s, "Fix p:h");
        run(
            &mut app,
            &mut s,
            &[key(KeyCode::Backspace), key(KeyCode::Enter)],
        );
        assert!(app.search_error.is_some());
        assert_eq!(task_ids(&app), [1]);
        let all = app.overview.all;
        // Another fdo adds a task the last good search matches.
        second(&tmp)
            .add("Fix the fence p:h", crate::service::AddOptions::default())
            .unwrap();
        run(&mut app, &mut s, &[Action::Tick]);
        assert_eq!(task_ids(&app), [1, 10]);
        assert_eq!(app.overview.all, all + 1);
        // A change made here shows too.
        select(&mut app, 1);
        run(&mut app, &mut s, &[Action::Delete]);
        assert_eq!(task_ids(&app), [10]);
        assert_eq!(app.overview.all, all);
    }

    #[test]
    fn sidebar_counts_ignore_the_search() {
        let (_tmp, mut s, mut app) = ready();
        let before = app.overview.clone();
        run(&mut app, &mut s, &[Action::Search]);
        type_text(&mut app, &mut s, "milk");
        assert_eq!(task_ids(&app), [5]);
        assert_eq!(app.overview, before);
    }
}
