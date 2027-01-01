//! The actions that change tasks (D33): `x a A e dd p > < u`, the add /
//! edit box and the confirmations. Every change goes through the service,
//! then the view reloads with the cursor on the changed task (or the
//! nearest row) and the status bar says what happened in the CLI's words.

use ratatui::crossterm::event::KeyEvent;

use crate::cli::output::{added, completed, deleted, edited, reopened, undid};
use crate::config::ConfirmDelete;
use crate::error::Result;
use crate::model::{Priority, ShortId, TaskId};
use crate::parse::{Change, edit_line};
use crate::service::{AddOptions, EditOptions, TaskService, View};
use crate::tui::action::Action;
use crate::tui::app::{App, ConfirmKind, InputKind, Message, Mode};
use crate::tui::input::{Input, InputEvent};

/// Carries out a changing action. A refused change is a message, never an
/// error: the TUI keeps running.
pub(super) fn change(app: &mut App, action: Action, service: &mut TaskService) {
    if let Err(err) = apply(app, action, service) {
        app.message = Some(Message::error(&err));
    }
}

fn apply(app: &mut App, action: Action, service: &mut TaskService) -> Result<()> {
    match action {
        Action::Add => {
            let context = match &app.view {
                View::Today => "due:today ".to_string(),
                View::Project(name) => format!("@{name} "),
                View::Tag(name) => format!("+{name} "),
                _ => String::new(),
            };
            open_box(app, InputKind::Add, &context);
        }
        Action::InputKey(key) => {
            if let Mode::Input(kind) = app.mode {
                input_key(app, kind, key, service)?;
            }
        }
        Action::ConfirmYes => {
            if let Mode::Confirm(kind) = app.mode {
                app.mode = Mode::Normal;
                confirmed(app, kind, service)?;
            }
        }
        Action::Undo => {
            let description = service.undo()?;
            if description.is_some() {
                app.reload(service)?;
            }
            app.message = Some(Message::info(undid(description.as_deref())));
        }
        _ => on_selection(app, action, service)?,
    }
    Ok(())
}

/// The actions on the selected task; nothing when there is none.
fn on_selection(app: &mut App, action: Action, service: &mut TaskService) -> Result<()> {
    let Some(&(row, sub)) = app.task_lines().get(app.list_cursor) else {
        return Ok(());
    };
    let Some(task) = app.selected().cloned() else {
        return Ok(());
    };
    let id = task.short_id;
    // A top-level row's live subtasks, shown or not: `(done, total)`.
    let subtasks = if sub.is_none() {
        app.rows[row].subtask_counts
    } else {
        (0, 0)
    };
    match action {
        Action::ToggleDone => {
            if task.status.is_done() {
                let report = service.reopen(&[id])?;
                changed(app, service, task.id, &reopened(&report, &[id]))?;
            } else if subtasks.1 > subtasks.0 {
                app.mode = Mode::Confirm(ConfirmKind::CompleteParent(id));
            } else {
                let report = service.complete(&[id], false)?;
                changed(app, service, task.id, &completed(&report, &[id]))?;
            }
        }
        Action::AddSubtask => {
            let parent = if sub.is_some() {
                app.rows[row].task.short_id
            } else {
                id
            };
            open_box(app, InputKind::AddSubtask(parent), "");
        }
        Action::Edit => open_box(app, InputKind::Edit(id), &edit_line(&task)),
        Action::Delete => {
            let parent = subtasks.1 > 0;
            let ask = match app.options.confirm_delete {
                ConfirmDelete::Always => true,
                ConfirmDelete::WithSubtasks => parent,
                ConfirmDelete::Never => false,
            };
            if ask {
                app.mode = Mode::Confirm(ConfirmKind::Delete(id));
            } else {
                // With confirmations off, a parent goes with its subtasks.
                let report = service.delete(&[id], parent)?;
                changed(app, service, task.id, &deleted(&report))?;
            }
        }
        Action::CyclePriority => {
            let next = match task.priority {
                None => "p:low",
                Some(Priority::Low) => "p:med",
                Some(Priority::Med) => "p:high",
                Some(Priority::High) => "p:none",
            };
            let report = service.edit(id, next, EditOptions::default())?;
            changed(app, service, task.id, &[edited(&report)])?;
        }
        // A subtask is already under the nearest top-level task above it:
        // its parent.
        Action::Indent if task.parent.is_none() => {
            // The nearest top-level task above the selection.
            let above = app.task_lines()[..app.list_cursor]
                .iter()
                .rev()
                .map(|&(row, sub)| app.task_at(row, sub))
                .find(|other| other.parent.is_none() && other.id != task.id)
                .map(|other| other.short_id);
            let Some(parent) = above else {
                app.message = Some(Message::info("no task above to put it under"));
                return Ok(());
            };
            move_task(app, service, id, Change::Set(parent))?;
        }
        Action::Outdent if task.parent.is_some() => {
            move_task(app, service, id, Change::Clear)?;
        }
        _ => {}
    }
    Ok(())
}

fn move_task(
    app: &mut App,
    service: &mut TaskService,
    id: ShortId,
    parent: Change<ShortId>,
) -> Result<()> {
    let options = EditOptions {
        parent,
        ..EditOptions::default()
    };
    let report = service.edit(id, "", options)?;
    if !report.changed {
        app.message = Some(Message::info(edited(&report)));
        return Ok(());
    }
    if let Some(parent) = report.task.parent {
        app.folded.remove(&parent);
    }
    changed(app, service, report.task.id, &[edited(&report)])
}

fn open_box(app: &mut App, kind: InputKind, text: &str) {
    app.mode = Mode::Input(kind);
    app.input = Input::new(text);
    app.input_error = None;
}

/// A key in the add / edit box.
fn input_key(
    app: &mut App,
    kind: InputKind,
    key: KeyEvent,
    service: &mut TaskService,
) -> Result<()> {
    match app.input.handle(key) {
        InputEvent::Cancel => {
            app.mode = Mode::Normal;
            app.input_error = None;
            app.message = Some(Message::info("cancelled"));
        }
        InputEvent::Submit => submit(app, kind, service)?,
        InputEvent::Changed => app.input_error = None,
        InputEvent::Moved | InputEvent::Ignored => {}
    }
    Ok(())
}

/// `enter` in the box: add or replace. A refused line stays in the box
/// with the reason under it.
fn submit(app: &mut App, kind: InputKind, service: &mut TaskService) -> Result<()> {
    let text = app.input.text().to_string();
    let parent = match kind {
        InputKind::Edit(id) => {
            match service.replace(id, &text) {
                Err(err) => app.input_error = Some(err.to_string()),
                Ok(report) => {
                    app.mode = Mode::Normal;
                    if report.changed {
                        changed(app, service, report.task.id, &[edited(&report)])?;
                    } else {
                        app.message = Some(Message::info(edited(&report)));
                    }
                }
            }
            return Ok(());
        }
        InputKind::AddSubtask(parent) => Some(parent),
        InputKind::Add => None,
    };
    let options = AddOptions {
        parent,
        ..AddOptions::default()
    };
    match service.add(&text, options) {
        Err(err) => app.input_error = Some(err.to_string()),
        Ok(task) => {
            app.mode = Mode::Normal;
            // A new subtask shows even under a folded parent.
            if let Some(parent) = task.parent {
                app.folded.remove(&parent);
            }
            let mut text = added(&task);
            app.reload(service)?;
            if !select_task(app, task.id) {
                text.push_str(" (not in this view)");
            }
            app.message = Some(Message::info(format!("{text}{}", app.undo_hint())));
        }
    }
    Ok(())
}

/// `y` in a confirmation: the forced complete or delete.
fn confirmed(app: &mut App, kind: ConfirmKind, service: &mut TaskService) -> Result<()> {
    match kind {
        ConfirmKind::Delete(id) => {
            let report = service.delete(&[id], true)?;
            let task = report_task(app, id);
            changed(app, service, task, &deleted(&report))
        }
        ConfirmKind::CompleteParent(id) => {
            let report = service.complete(&[id], true)?;
            let task = report_task(app, id);
            changed(app, service, task, &completed(&report, &[id]))
        }
    }
}

/// The internal ID of the selected task with short ID `id` (to keep the
/// cursor on it), if it is the selection.
fn report_task(app: &App, id: ShortId) -> Option<TaskId> {
    app.selected()
        .filter(|task| task.short_id == id)
        .map(|task| task.id)
}

/// After a change: reload, keep the cursor on `task` if it is still shown
/// (else the nearest row), and say what happened.
fn changed(
    app: &mut App,
    service: &mut TaskService,
    task: impl Into<Option<TaskId>>,
    lines: &[String],
) -> Result<()> {
    app.reload(service)?;
    if let Some(task) = task.into() {
        select_task(app, task);
    }
    let hint = app.undo_hint();
    app.message = Some(Message::info(format!("{}{hint}", lines.join(" · "))));
    Ok(())
}

/// Puts the cursor on `task`; whether it is shown.
fn select_task(app: &mut App, task: TaskId) -> bool {
    let found = app
        .task_lines()
        .iter()
        .position(|&(row, sub)| app.task_at(row, sub).id == task);
    if let Some(at) = found {
        app.list_cursor = at;
    }
    found.is_some()
}

#[cfg(test)]
mod tests {
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    use super::*;
    use crate::model::{Priority, ProjectName, ShortId, TagName};
    use crate::service::View;
    use crate::service::test_support::*;
    use crate::tui::app::fixture::*;
    use crate::tui::app::{ConfirmKind, InputKind, Mode};
    use crate::tui::input::Input;
    use crate::tui::update::update;

    fn sid(n: u64) -> ShortId {
        ShortId::new(n).unwrap()
    }

    fn ready() -> (tempfile::TempDir, TaskService, App) {
        let (tmp, mut s) = service();
        fixture(&mut s);
        let app = app(&mut s);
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

    /// Types `text` into the box and presses enter.
    fn submit(app: &mut App, s: &mut TaskService, text: &str) {
        let ctrl_u = KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL);
        run(app, s, &[Action::InputKey(ctrl_u)]);
        for c in text.chars() {
            run(app, s, &[key(KeyCode::Char(c))]);
        }
        run(app, s, &[key(KeyCode::Enter)]);
    }

    fn message(app: &App) -> Option<&str> {
        app.message.as_ref().map(|m| m.text.as_str())
    }

    fn is_error(app: &App) -> bool {
        app.message.as_ref().is_some_and(|m| m.error)
    }

    fn cursor_id(app: &App) -> u64 {
        app.selected().unwrap().short_id.get()
    }

    fn is_done(s: &mut TaskService, id: u64) -> bool {
        by_short_id(s, id).unwrap().status.is_done()
    }

    fn parent_of(s: &mut TaskService, id: u64) -> Option<u64> {
        let parent = by_short_id(s, id).unwrap().parent?;
        (1..=20).find(|&n| by_short_id(s, n).is_some_and(|task| task.id == parent))
    }

    #[test]
    fn x_completes_and_moves_to_the_nearest_row() {
        let (_tmp, mut s, mut app) = ready();
        let before = task_ids(&app);
        let at = before.iter().position(|&n| n == 1).unwrap();
        select(&mut app, 1);
        run(&mut app, &mut s, &[Action::ToggleDone]);
        assert!(is_done(&mut s, 1));
        assert_eq!(message(&app), Some("completed 1 · u to undo"));
        assert!(!task_ids(&app).contains(&1));
        assert_eq!(cursor_id(&app), before[at + 1]);
    }

    #[test]
    fn x_on_a_parent_with_open_subtasks_asks_then_completes_all() {
        let (_tmp, mut s, mut app) = ready();
        select(&mut app, 2);
        run(&mut app, &mut s, &[Action::ToggleDone]);
        assert_eq!(app.mode, Mode::Confirm(ConfirmKind::CompleteParent(sid(2))));
        assert!(!is_done(&mut s, 2));
        run(&mut app, &mut s, &[Action::ConfirmYes]);
        assert_eq!(app.mode, Mode::Normal);
        assert!(is_done(&mut s, 2) && is_done(&mut s, 4));
        assert_eq!(
            message(&app),
            Some("completed 2 (with subtasks 4) · u to undo")
        );
    }

    #[test]
    fn x_reopens_a_done_task() {
        let (_tmp, mut s, mut app) = ready();
        open(&mut app, &mut s, View::Done);
        select(&mut app, 6);
        run(&mut app, &mut s, &[Action::ToggleDone]);
        assert!(!is_done(&mut s, 6));
        assert_eq!(message(&app), Some("reopened 6 · u to undo"));
    }

    #[test]
    fn x_on_a_repeating_task_shows_the_next_one() {
        let (_tmp, mut s, mut app) = ready();
        add(&mut s, "Water plants due:today every:day"); // 10
        app.reload(&mut s).unwrap();
        select(&mut app, 10);
        run(&mut app, &mut s, &[Action::ToggleDone]);
        let text = message(&app).unwrap();
        assert!(text.starts_with("completed 10; next: 11 due "), "{text}");
        assert!(text.ends_with(" · u to undo"), "{text}");
    }

    #[test]
    fn a_prefills_the_views_context() {
        let (_tmp, mut s, mut app) = ready();
        let cases = [
            (View::Today, "due:today "),
            (View::Project(ProjectName::new("work").unwrap()), "@work "),
            (View::Tag(TagName::new("trip").unwrap()), "+trip "),
            (View::Inbox, ""),
            (View::All, ""),
        ];
        for (view, text) in cases {
            open(&mut app, &mut s, view.clone());
            run(&mut app, &mut s, &[Action::Add]);
            assert_eq!(app.mode, Mode::Input(InputKind::Add), "{view:?}");
            assert_eq!(app.input.text(), text, "{view:?}");
            run(&mut app, &mut s, &[key(KeyCode::Esc)]);
        }
    }

    #[test]
    fn a_adds_and_selects_the_new_task() {
        let (_tmp, mut s, mut app) = ready();
        open(&mut app, &mut s, View::Inbox);
        run(&mut app, &mut s, &[Action::Add]);
        submit(&mut app, &mut s, "Buy bread");
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(cursor_id(&app), 10);
        assert_eq!(message(&app), Some("added 10: Buy bread · u to undo"));
    }

    #[test]
    fn a_in_a_view_that_hides_it_says_so() {
        let (_tmp, mut s, mut app) = ready();
        run(&mut app, &mut s, &[Action::Add]);
        submit(&mut app, &mut s, "Someday maybe");
        assert!(by_short_id(&mut s, 10).is_some());
        assert_eq!(
            message(&app),
            Some("added 10: Someday maybe (not in this view) · u to undo")
        );
    }

    #[test]
    fn a_with_a_bad_line_keeps_the_box_and_text() {
        let (_tmp, mut s, mut app) = ready();
        open(&mut app, &mut s, View::Inbox);
        run(&mut app, &mut s, &[Action::Add]);
        submit(&mut app, &mut s, "x p:zz");
        assert_eq!(app.mode, Mode::Input(InputKind::Add));
        assert_eq!(app.input.text(), "x p:zz");
        let error = app.input_error.clone().unwrap();
        assert!(error.contains("p:zz"), "{error}");
        assert!(by_short_id(&mut s, 10).is_none());
        run(&mut app, &mut s, &[key(KeyCode::Backspace)]);
        assert_eq!(app.input_error, None);
        let empty = app.input.text().is_empty();
        assert!(!empty);
    }

    #[test]
    fn capital_a_adds_under_the_parent_of_a_subtask() {
        let (_tmp, mut s, mut app) = ready();
        select(&mut app, 4);
        run(&mut app, &mut s, &[Action::AddSubtask]);
        assert_eq!(app.mode, Mode::Input(InputKind::AddSubtask(sid(2))));
        assert_eq!(app.input.text(), "");
        submit(&mut app, &mut s, "docs");
        assert_eq!(parent_of(&mut s, 10), Some(2));
        assert_eq!(cursor_id(&app), 10);
    }

    #[test]
    fn capital_a_unfolds_the_parent_to_show_the_new_subtask() {
        let (_tmp, mut s, mut app) = ready();
        select(&mut app, 2);
        run(&mut app, &mut s, &[Action::Select]); // fold 2
        run(&mut app, &mut s, &[Action::AddSubtask]);
        submit(&mut app, &mut s, "docs");
        assert_eq!(cursor_id(&app), 10);
        assert_eq!(message(&app), Some("added 10: docs · u to undo"));
    }

    #[test]
    fn e_prefills_the_edit_line_and_replaces() {
        let (_tmp, mut s, mut app) = ready();
        select(&mut app, 1);
        run(&mut app, &mut s, &[Action::Edit]);
        assert_eq!(app.mode, Mode::Input(InputKind::Edit(sid(1))));
        assert_eq!(
            app.input.text(),
            "Fix login bug @work +backend p:high due:2026-10-04"
        );
        run(&mut app, &mut s, &[key(KeyCode::Enter)]);
        assert_eq!(message(&app), Some("1 unchanged"));
        run(&mut app, &mut s, &[Action::Edit]);
        submit(
            &mut app,
            &mut s,
            "Fix the login bug @work p:h due:2026-10-04",
        );
        let task = by_short_id(&mut s, 1).unwrap();
        assert_eq!(task.title.as_str(), "Fix the login bug");
        assert!(task.tags.is_empty());
        assert_eq!(message(&app), Some("edited 1 · u to undo"));
        assert_eq!(cursor_id(&app), 1);
    }

    #[test]
    fn e_dropping_due_of_a_repeating_task_shows_the_error_inline() {
        let (_tmp, mut s, mut app) = ready();
        add(&mut s, "Water plants due:today every:day"); // 10
        app.reload(&mut s).unwrap();
        select(&mut app, 10);
        run(&mut app, &mut s, &[Action::Edit]);
        app.input = Input::new("Water plants every:day");
        run(&mut app, &mut s, &[key(KeyCode::Enter)]);
        assert_eq!(app.mode, Mode::Input(InputKind::Edit(sid(10))));
        assert_eq!(
            app.input_error.as_deref(),
            Some("a recurring task needs a due date")
        );
        assert_eq!(app.input.text(), "Water plants every:day");
    }

    #[test]
    fn esc_in_the_box_cancels() {
        let (_tmp, mut s, mut app) = ready();
        run(&mut app, &mut s, &[Action::Add, key(KeyCode::Char('x'))]);
        run(&mut app, &mut s, &[key(KeyCode::Esc)]);
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(message(&app), Some("cancelled"));
        assert!(by_short_id(&mut s, 10).is_none());
    }

    #[test]
    fn dd_deletes_or_asks_for_a_parent() {
        let (_tmp, mut s, mut app) = ready();
        select(&mut app, 1);
        run(&mut app, &mut s, &[Action::Delete]);
        assert!(by_short_id(&mut s, 1).is_none());
        assert_eq!(message(&app), Some("deleted 1 · u to undo"));
        select(&mut app, 2);
        run(&mut app, &mut s, &[Action::Delete]);
        assert_eq!(app.mode, Mode::Confirm(ConfirmKind::Delete(sid(2))));
        run(&mut app, &mut s, &[Action::ConfirmYes]);
        assert!(by_short_id(&mut s, 2).is_none());
        assert_eq!(
            message(&app),
            Some("deleted 2 (with subtasks 3 4) · u to undo")
        );
    }

    #[test]
    fn confirm_delete_always_asks_even_without_subtasks() {
        let (_tmp, mut s, mut app) = ready();
        app.options.confirm_delete = ConfirmDelete::Always;
        select(&mut app, 1);
        run(&mut app, &mut s, &[Action::Delete]);
        assert_eq!(app.mode, Mode::Confirm(ConfirmKind::Delete(sid(1))));
        assert!(by_short_id(&mut s, 1).is_some());
        run(&mut app, &mut s, &[Action::ConfirmYes]);
        assert!(by_short_id(&mut s, 1).is_none());
        assert_eq!(message(&app), Some("deleted 1 · u to undo"));
    }

    #[test]
    fn confirm_delete_never_deletes_a_parent_at_once() {
        let (_tmp, mut s, mut app) = ready();
        app.options.confirm_delete = ConfirmDelete::Never;
        select(&mut app, 2);
        run(&mut app, &mut s, &[Action::Delete]);
        assert_eq!(app.mode, Mode::Normal);
        assert!(by_short_id(&mut s, 2).is_none());
        assert_eq!(
            message(&app),
            Some("deleted 2 (with subtasks 3 4) · u to undo")
        );
    }

    #[test]
    fn n_in_confirm_cancels() {
        let (_tmp, mut s, mut app) = ready();
        select(&mut app, 2);
        run(&mut app, &mut s, &[Action::Delete, Action::Cancel]);
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(message(&app), Some("cancelled"));
        assert!(by_short_id(&mut s, 2).is_some());
    }

    #[test]
    fn p_cycles_priority() {
        let (_tmp, mut s, mut app) = ready();
        open(&mut app, &mut s, View::Inbox);
        select(&mut app, 5);
        let mut seen = Vec::new();
        for _ in 0..4 {
            run(&mut app, &mut s, &[Action::CyclePriority]);
            seen.push(by_short_id(&mut s, 5).unwrap().priority);
        }
        let want = [
            Some(Priority::Low),
            Some(Priority::Med),
            Some(Priority::High),
            None,
        ];
        assert_eq!(seen, want);
        assert_eq!(message(&app), Some("edited 5 · u to undo"));
    }

    #[test]
    fn indent_and_outdent() {
        let (_tmp, mut s) = service();
        add(&mut s, "First");
        add(&mut s, "Second");
        let mut app = app(&mut s);
        open(&mut app, &mut s, View::All);
        assert_eq!(task_ids(&app), [1, 2]);
        select(&mut app, 1);
        run(&mut app, &mut s, &[Action::Indent]);
        assert_eq!(message(&app), Some("no task above to put it under"));
        assert!(!is_error(&app));
        select(&mut app, 2);
        run(&mut app, &mut s, &[Action::Indent]);
        assert_eq!(parent_of(&mut s, 2), Some(1));
        assert_eq!(message(&app), Some("edited 2 · u to undo"));
        assert_eq!(cursor_id(&app), 2);
        run(&mut app, &mut s, &[Action::Outdent]);
        assert_eq!(parent_of(&mut s, 2), None);
        // A top-level task has nothing to come out of.
        run(&mut app, &mut s, &[Action::Outdent]);
        assert_eq!(message(&app), None);
    }

    #[test]
    fn indent_on_a_subtask_does_nothing() {
        let (_tmp, mut s, mut app) = ready();
        select(&mut app, 4);
        run(&mut app, &mut s, &[Action::Indent]);
        assert_eq!(message(&app), None);
        assert_eq!(parent_of(&mut s, 4), Some(2));
    }

    #[test]
    fn indent_a_parent_is_refused_with_an_error_message() {
        let (_tmp, mut s) = service();
        add(&mut s, "First");
        add(&mut s, "Parent");
        add_under(&mut s, "child", 2).unwrap();
        let mut app = app(&mut s);
        open(&mut app, &mut s, View::All);
        select(&mut app, 2);
        run(&mut app, &mut s, &[Action::Indent]);
        assert!(is_error(&app));
        assert_eq!(message(&app), Some("task 2 has subtasks"));
        assert_eq!(parent_of(&mut s, 2), None);
    }

    #[test]
    fn the_undo_hint_follows_the_keys() {
        let (_tmp, mut s, mut app) = ready();
        app.undo_key = Some("U".to_string());
        select(&mut app, 1);
        run(&mut app, &mut s, &[Action::ToggleDone]);
        assert_eq!(message(&app), Some("completed 1 · U to undo"));
        app.undo_key = None;
        run(&mut app, &mut s, &[Action::Undo]);
        select(&mut app, 1);
        run(&mut app, &mut s, &[Action::ToggleDone]);
        assert_eq!(message(&app), Some("completed 1"));
    }

    #[test]
    fn u_undoes_and_says_what() {
        let (_tmp, mut s, mut app) = ready();
        select(&mut app, 1);
        run(&mut app, &mut s, &[Action::ToggleDone, Action::Undo]);
        assert!(!is_done(&mut s, 1));
        assert_eq!(message(&app), Some("undid: complete 1"));
        assert!(task_ids(&app).contains(&1));
    }

    #[test]
    fn u_with_nothing_to_undo() {
        let (_tmp, mut s) = service();
        let mut app = app(&mut s);
        run(&mut app, &mut s, &[Action::Undo]);
        assert_eq!(message(&app), Some("nothing to undo"));
    }

    #[test]
    fn editing_keys_on_an_empty_list_do_nothing() {
        let (_tmp, mut s) = service();
        let mut app = app(&mut s);
        for action in [
            Action::ToggleDone,
            Action::AddSubtask,
            Action::Edit,
            Action::EditNotes,
            Action::Delete,
            Action::CyclePriority,
            Action::Indent,
            Action::Outdent,
            Action::ConfirmYes,
        ] {
            run(&mut app, &mut s, &[action]);
            assert_eq!(app.mode, Mode::Normal, "{action:?}");
            assert_eq!(message(&app), None, "{action:?}");
        }
        run(&mut app, &mut s, &[Action::Add]);
        assert_eq!(app.mode, Mode::Input(InputKind::Add));
    }
}
