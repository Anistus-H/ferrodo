//! `update` (spec §4.3): carries out an [`Action`] on the [`App`], calling
//! the service when data must be read again.

mod changes;
mod notes;
mod search;
mod settings;

pub(crate) use notes::{Edited, edit_notes};
pub(crate) use settings::edit_config;

use crate::error::Result;
use crate::service::{TaskService, View};
use crate::tui::action::{Action, Effect};
use crate::tui::app::{App, ListLine, Message, Mode, Pane, PickKind, SideItem};
use crate::tui::input::{Input, InputEvent};
use crate::tui::widgets;

/// The views `1`…`5` open.
const NUMBERED: [View; 5] = [
    View::Today,
    View::Upcoming,
    View::Inbox,
    View::All,
    View::Done,
];

/// Carries out `action`. Every action but a tick or a resize first clears
/// the status bar's message.
///
/// # Errors
///
/// Database errors while reloading.
pub(crate) fn update(
    app: &mut App,
    action: Action,
    service: &mut TaskService,
) -> Result<Vec<Effect>> {
    if !matches!(action, Action::Tick | Action::Resize(..)) {
        app.message = None;
    }
    if app.mode == Mode::Help && scroll_help(app, action) {
        return Ok(Vec::new());
    }
    let selected = app.selected().map(|task| task.id);
    let mut effects = Vec::new();
    match action {
        Action::MoveDown => move_by(app, 1),
        Action::MoveUp => move_by(app, -1),
        Action::Top => move_to(app, false),
        Action::Bottom => move_to(app, true),
        Action::HalfPageDown => move_by(app, half_page(app)),
        Action::HalfPageUp => move_by(app, -half_page(app)),
        Action::FocusLeft => focus_step(app, -1, false),
        Action::FocusRight => focus_step(app, 1, false),
        Action::FocusNext => focus_step(app, 1, true),
        Action::FocusPrev => focus_step(app, -1, true),
        Action::Select => select(app, service)?,
        Action::OpenView(i) => {
            if let Some(view) = NUMBERED.get(i) {
                open_view(app, view.clone(), service)?;
            }
        }
        Action::PickProject
        | Action::PickTag
        | Action::PickerInput(_)
        | Action::PickerBackspace
        | Action::PickerDown
        | Action::PickerUp
        | Action::PickerOpen => picker(app, action, service)?,
        Action::Cancel => {
            if matches!(app.mode, Mode::Confirm(_)) {
                app.message = Some(Message::info("cancelled"));
            }
            app.mode = Mode::Normal;
        }
        Action::ShowDone | Action::GroupByProject | Action::ShowTags => {
            toggle(app, action, service)?;
        }
        Action::ToggleSidebar => {
            app.sidebar_override = Some(!app.show_sidebar());
            app.layout();
        }
        Action::ToggleDetail => {
            app.detail_override = Some(!app.show_detail());
            app.layout();
        }
        Action::Help => {
            app.mode = Mode::Help;
            app.help_scroll = 0;
        }
        Action::Quit => effects.push(Effect::Quit),
        Action::Tick => {
            // Another process wrote, or midnight passed (Today, "today" and
            // overdue all depend on the date).
            if service.data_version()? != app.data_version || service.today() != app.today {
                app.reload(service)?;
            }
        }
        Action::Resize(width, height) => {
            app.size = (width, height);
            app.layout();
        }
        Action::EditNotes => {
            if let Some(task) = app.selected() {
                effects.push(Effect::EditNotes(task.short_id));
            }
        }
        Action::EditConfig => effects.push(Effect::EditConfig),
        Action::Search => app.mode = Mode::Search,
        Action::ClearSearch => {
            if !app.search.text().is_empty() {
                search::clear_search(app, service)?;
            }
        }
        Action::InputKey(key) if app.mode == Mode::Search => {
            search::search_key(app, key, service)?;
        }
        Action::ToggleDone
        | Action::Add
        | Action::AddSubtask
        | Action::Edit
        | Action::Delete
        | Action::CyclePriority
        | Action::Indent
        | Action::Outdent
        | Action::Undo
        | Action::InputKey(_)
        | Action::ConfirmYes => changes::change(app, action, service),
    }
    scroll_into_view(app);
    // The detail starts at the top for each task, and never scrolls past
    // its end (notes can shrink under it too).
    if app.selected().map(|task| task.id) != selected {
        app.detail_scroll = 0;
    }
    if app.detail_scroll > 0 {
        app.detail_scroll = app.detail_scroll.min(widgets::detail_max_scroll(app));
    }
    Ok(effects)
}

/// Pasted text: into the box or the search line, never run as keys.
///
/// # Errors
///
/// Database errors while reloading.
pub(crate) fn paste(app: &mut App, text: &str, service: &mut TaskService) -> Result<()> {
    let event = match app.mode {
        Mode::Input(_) => app.input.insert(text),
        Mode::Search => app.search.insert(text),
        _ => return Ok(()),
    };
    if event == InputEvent::Changed {
        if app.mode == Mode::Search {
            app.reload(service)?;
            scroll_into_view(app);
        } else {
            app.input_error = None;
        }
    }
    Ok(())
}

/// The `@` / `+` picker's actions.
fn picker(app: &mut App, action: Action, service: &mut TaskService) -> Result<()> {
    match action {
        Action::PickProject => open_picker(app, PickKind::Project),
        Action::PickTag => open_picker(app, PickKind::Tag),
        Action::PickerInput(c) => {
            app.picker_query.extend(c.to_lowercase());
            app.picker_cursor = 0;
        }
        Action::PickerBackspace => {
            if app.picker_query.pop().is_none() {
                app.mode = Mode::Normal;
            }
            app.picker_cursor = 0;
        }
        Action::PickerDown => {
            let last = app.picker_items().len().saturating_sub(1);
            app.picker_cursor = (app.picker_cursor + 1).min(last);
        }
        Action::PickerUp => app.picker_cursor = app.picker_cursor.saturating_sub(1),
        Action::PickerOpen => {
            if let Some((view, _)) = app.picker_items().into_iter().nth(app.picker_cursor) {
                app.mode = Mode::Normal;
                open_view(app, view, service)?;
                app.focus = Pane::List;
            }
        }
        _ => {}
    }
    Ok(())
}

/// The `.`, `o` and `t` toggles.
fn toggle(app: &mut App, action: Action, service: &mut TaskService) -> Result<()> {
    match action {
        Action::ShowDone => {
            if app.view == View::Done {
                app.message = Some(Message::info("the Done view already shows done tasks"));
            } else {
                app.show_done = !app.show_done;
                app.reload(service)?;
                app.message = Some(Message::info(if app.show_done {
                    "showing done tasks · . to hide"
                } else {
                    "done tasks hidden"
                }));
            }
        }
        Action::GroupByProject => {
            keep_selection(app, |app| {
                app.group = !app.group;
                app.rebuild_lines();
            });
            let message = if !app.group {
                "ungrouped"
            } else if matches!(app.view, View::Project(_)) {
                "grouped by project (no effect inside a project)"
            } else {
                "grouped by project · o to ungroup"
            };
            app.message = Some(Message::info(message));
        }
        Action::ShowTags => {
            app.show_tags = !app.show_tags;
            let message = if app.show_tags {
                "tags shown · t to hide"
            } else {
                "tags hidden"
            };
            app.message = Some(Message::info(message));
        }
        _ => {}
    }
    Ok(())
}

/// In the help, the movement actions scroll it, within its rows. Returns
/// whether `action` was one of them.
fn scroll_help(app: &mut App, action: Action) -> bool {
    let visible = app.help_visible();
    let most = app.help_len.saturating_sub(visible);
    let half = (visible / 2).max(1);
    let at = app.help_scroll;
    app.help_scroll = match action {
        Action::MoveDown => at + 1,
        Action::MoveUp => at.saturating_sub(1),
        Action::HalfPageDown => at + half,
        Action::HalfPageUp => at.saturating_sub(half),
        Action::Top => 0,
        Action::Bottom => most,
        _ => return false,
    }
    .min(most);
    true
}

/// Half the list's height, at least one line.
fn half_page(app: &App) -> isize {
    isize::try_from(app.list_height() / 2)
        .unwrap_or(isize::MAX)
        .max(1)
}

fn move_by(app: &mut App, delta: isize) {
    match app.focus {
        Pane::Sidebar => {
            let items = app.side_items();
            let views: Vec<usize> = (0..items.len())
                .filter(|&i| matches!(items[i], SideItem::View(..)))
                .collect();
            let at = views
                .iter()
                .position(|&i| i == app.side_cursor)
                .unwrap_or(0);
            app.side_cursor = views[step(at, delta, views.len())];
        }
        Pane::List => {
            let count = app.task_line_count();
            if count > 0 {
                app.list_cursor = step(app.list_cursor, delta, count);
                app.detail_scroll = 0;
            }
        }
        Pane::Detail => {
            app.detail_scroll = if delta < 0 {
                app.detail_scroll.saturating_sub(1)
            } else {
                app.detail_scroll.saturating_add(1)
            };
        }
    }
}

/// `at + delta`, kept within `0..len`.
fn step(at: usize, delta: isize, len: usize) -> usize {
    at.saturating_add_signed(delta).min(len.saturating_sub(1))
}

fn move_to(app: &mut App, end: bool) {
    match app.focus {
        Pane::Sidebar => {
            let items = app.side_items();
            let mut views = (0..items.len()).filter(|&i| matches!(items[i], SideItem::View(..)));
            let found = if end { views.next_back() } else { views.next() };
            app.side_cursor = found.unwrap_or(0);
        }
        Pane::List => {
            app.list_cursor = if end {
                app.task_line_count().saturating_sub(1)
            } else {
                0
            };
            app.detail_scroll = 0;
        }
        Pane::Detail => {
            app.detail_scroll = if end {
                widgets::detail_max_scroll(app)
            } else {
                0
            };
        }
    }
}

fn focus_step(app: &mut App, delta: isize, wrap: bool) {
    let panes = app.panes();
    let at = panes.iter().position(|&p| p == app.focus).unwrap_or(0);
    let next = if wrap {
        let len = isize::try_from(panes.len()).unwrap_or(1);
        let at = isize::try_from(at).unwrap_or(0);
        usize::try_from((at + delta).rem_euclid(len)).unwrap_or(0)
    } else {
        step(at, delta, panes.len())
    };
    app.focus = panes[next];
}

/// `enter`: in the sidebar, open the view and go to the list; in the list,
/// fold or unfold a parent.
fn select(app: &mut App, service: &mut TaskService) -> Result<()> {
    match app.focus {
        Pane::Sidebar => {
            if let Some(SideItem::View(view, _)) = app.side_items().into_iter().nth(app.side_cursor)
            {
                open_view(app, view, service)?;
                app.focus = Pane::List;
            }
        }
        Pane::List => {
            let parent = app
                .task_lines()
                .get(app.list_cursor)
                .and_then(|&(row, sub)| {
                    let row = &app.rows[row];
                    (sub.is_none() && !row.subtasks.is_empty()).then_some(row.task.id)
                });
            if let Some(id) = parent
                && !app.folded.remove(&id)
            {
                app.folded.insert(id);
            }
            app.rebuild_lines();
        }
        Pane::Detail => {}
    }
    Ok(())
}

/// Opens `view` at its top, with the sidebar's cursor on it.
fn open_view(app: &mut App, view: View, service: &mut TaskService) -> Result<()> {
    app.view = view;
    app.list_cursor = 0;
    app.list_offset = 0;
    app.detail_scroll = 0;
    // A search belongs to the view it was typed in.
    app.search = Input::default();
    app.search_error = None;
    // Forget the old selection so the reload starts at the top.
    app.rows.clear();
    app.rebuild_lines();
    app.reload(service)?;
    if let Some(i) = app
        .side_items()
        .iter()
        .position(|item| matches!(item, SideItem::View(v, _) if *v == app.view))
    {
        app.side_cursor = i;
    }
    Ok(())
}

fn open_picker(app: &mut App, kind: PickKind) {
    app.mode = Mode::Picker(kind);
    app.picker_query.clear();
    app.picker_cursor = 0;
}

/// Runs `change` (which reorders the lines) and puts the cursor back on the
/// task it was on.
fn keep_selection(app: &mut App, change: impl FnOnce(&mut App)) {
    let selected = app.selected().map(|task| task.id);
    change(app);
    if let Some(id) = selected
        && let Some(at) = app
            .task_lines()
            .iter()
            .position(|&(row, sub)| app.task_at(row, sub).id == id)
    {
        app.list_cursor = at;
    }
}

/// Scrolls the list so the cursor's line is on screen, with the heading
/// right above it when there is one.
fn scroll_into_view(app: &mut App) {
    let height = app.list_height().max(1);
    let lines = app.lines();
    let Some(at) = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| matches!(line, ListLine::Task { .. }))
        .nth(app.list_cursor)
        .map(|(i, _)| i)
    else {
        app.list_offset = 0;
        return;
    };
    let mut offset = app.list_offset;
    if at < offset {
        offset = at;
        if at > 0 && matches!(lines[at - 1], ListLine::Heading(..)) {
            offset = at - 1;
        }
    } else if at >= offset + height {
        offset = at + 1 - height;
    }
    app.list_offset = offset.min(lines.len().saturating_sub(height));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FixedClock;
    use crate::model::{ProjectName, TagName};
    use crate::service::Settings;
    use crate::service::test_support::*;
    use crate::store::Store;
    use crate::tui::app::fixture::*;
    use crate::tui::app::{Message, Mode, Pane, PickKind};
    use jiff::tz::TimeZone;

    fn message(app: &App) -> Option<&str> {
        app.message.as_ref().map(|m| m.text.as_str())
    }

    fn ready() -> (tempfile::TempDir, TaskService, App) {
        let (tmp, mut s) = service();
        fixture(&mut s);
        let app = app(&mut s);
        (tmp, s, app)
    }

    fn run(app: &mut App, s: &mut TaskService, actions: &[Action]) -> Vec<Effect> {
        let mut effects = Vec::new();
        for &action in actions {
            effects.extend(update(app, action, s).unwrap());
        }
        effects
    }

    /// Another `fdo` on the same database.
    fn second(tmp: &tempfile::TempDir) -> TaskService {
        let store = Store::open(&tmp.path().join("ferrodo.db")).unwrap();
        let clock = Box::new(FixedClock::new(now(), TimeZone::UTC));
        TaskService::new(store, clock, Settings::default())
    }

    fn project(name: &str) -> View {
        View::Project(ProjectName::new(name).unwrap())
    }

    fn cursor_id(app: &App) -> u64 {
        app.selected().unwrap().short_id.get()
    }

    fn select(app: &mut App, id: u64) {
        app.list_cursor = task_ids(app).iter().position(|&n| n == id).unwrap();
    }

    #[test]
    fn move_down_stops_at_the_last_row() {
        let (_tmp, mut s, mut app) = ready();
        run(&mut app, &mut s, &[Action::MoveDown; 10]);
        assert_eq!(app.list_cursor, 3);
        run(&mut app, &mut s, &[Action::MoveUp; 10]);
        assert_eq!(app.list_cursor, 0);
    }

    #[test]
    fn top_and_bottom() {
        let (_tmp, mut s, mut app) = ready();
        run(&mut app, &mut s, &[Action::Bottom]);
        assert_eq!(app.list_cursor, 3);
        run(&mut app, &mut s, &[Action::Top]);
        assert_eq!(app.list_cursor, 0);
    }

    #[test]
    fn move_in_sidebar_skips_headings() {
        let (_tmp, mut s, mut app) = ready();
        app.focus = Pane::Sidebar;
        app.side_cursor = 4; // Done; 5 is the Projects heading
        run(&mut app, &mut s, &[Action::MoveDown]);
        assert_eq!(app.side_cursor, 6);
        run(&mut app, &mut s, &[Action::MoveUp]);
        assert_eq!(app.side_cursor, 4);
        run(&mut app, &mut s, &[Action::Bottom]);
        assert_eq!(app.side_cursor, app.side_items().len() - 1);
    }

    #[test]
    fn half_page_moves_by_half_the_list_height() {
        let (_tmp, mut s) = service();
        fixture(&mut s);
        // 12 rows: the list pane is 11 high, 9 inside its border.
        let mut app = App::new(&mut s, options(), (120, 12)).unwrap();
        run(
            &mut app,
            &mut s,
            &[Action::OpenView(3), Action::HalfPageDown],
        );
        assert_eq!(app.list_cursor, 4);
        run(&mut app, &mut s, &[Action::HalfPageUp]);
        assert_eq!(app.list_cursor, 0);
    }

    #[test]
    fn moving_keeps_the_cursor_on_screen() {
        let (_tmp, mut s) = service();
        for n in 0..20 {
            add(&mut s, &format!("task {n}"));
        }
        let mut app = App::new(&mut s, options(), (120, 12)).unwrap();
        run(&mut app, &mut s, &[Action::OpenView(3), Action::Bottom]);
        assert_eq!(app.list_cursor, 19);
        assert_eq!(app.list_offset, 20 - 9);
        run(&mut app, &mut s, &[Action::Top]);
        assert_eq!(app.list_offset, 0);
    }

    #[test]
    fn focus_left_and_right_do_not_wrap() {
        let (_tmp, mut s, mut app) = ready();
        run(&mut app, &mut s, &[Action::FocusLeft, Action::FocusLeft]);
        assert_eq!(app.focus, Pane::Sidebar);
        run(
            &mut app,
            &mut s,
            &[Action::FocusRight, Action::FocusRight, Action::FocusRight],
        );
        assert_eq!(app.focus, Pane::Detail);
    }

    #[test]
    fn focus_next_wraps() {
        let (_tmp, mut s, mut app) = ready();
        run(&mut app, &mut s, &[Action::FocusNext, Action::FocusNext]);
        assert_eq!(app.focus, Pane::Sidebar);
        run(&mut app, &mut s, &[Action::FocusPrev]);
        assert_eq!(app.focus, Pane::Detail);
    }

    /// Task 1 with 40 lines of notes, selected, so the detail can scroll.
    fn long_notes(app: &mut App, s: &mut TaskService) {
        let notes: Vec<String> = (1..=40).map(|n| format!("line {n}")).collect();
        let options = crate::service::EditOptions {
            notes: Some(notes.join("\n")),
            ..crate::service::EditOptions::default()
        };
        s.edit(ids(&[1])[0], "", options).unwrap();
        app.reload(s).unwrap();
        select(app, 1);
    }

    #[test]
    fn a_paste_goes_into_the_box_not_the_keys() {
        let (_tmp, mut s, mut app) = ready();
        // In the list, pasted text is not a run of commands.
        paste(&mut app, "xq", &mut s).unwrap();
        assert_eq!(app.mode, Mode::Normal);
        assert!(!by_short_id(&mut s, 1).unwrap().status.is_done());
        run(&mut app, &mut s, &[Action::Add]);
        paste(&mut app, "Buy milk\nd d", &mut s).unwrap();
        assert_eq!(app.mode, Mode::Input(crate::tui::app::InputKind::Add));
        assert_eq!(app.input.text(), "due:today Buy milk d d");
        run(&mut app, &mut s, &[Action::Cancel]);
        app.mode = Mode::Normal;
        open_view(&mut app, View::All, &mut s).unwrap();
        run(&mut app, &mut s, &[Action::Search]);
        paste(&mut app, "milk", &mut s).unwrap();
        assert_eq!(task_ids(&app), [5]);
    }

    #[test]
    fn detail_scroll_stops_at_the_end() {
        let (_tmp, mut s, mut app) = ready();
        long_notes(&mut app, &mut s);
        app.focus = Pane::Detail;
        run(&mut app, &mut s, &[Action::Bottom]);
        let end = app.detail_scroll;
        // 40 note lines and the fields, in a pane 28 rows high inside.
        assert!(end > 20, "{end}");
        run(&mut app, &mut s, &[Action::MoveDown, Action::HalfPageDown]);
        assert_eq!(app.detail_scroll, end);
        run(&mut app, &mut s, &[Action::MoveUp]);
        assert_eq!(app.detail_scroll, end - 1);
        // Without notes to scroll, it doesn't move at all.
        app.focus = Pane::List;
        run(&mut app, &mut s, &[Action::MoveDown]);
        app.focus = Pane::Detail;
        run(&mut app, &mut s, &[Action::MoveDown]);
        assert_eq!(app.detail_scroll, 0);
    }

    #[test]
    fn detail_scroll_resets_on_a_new_selection() {
        let (tmp, mut s, mut app) = ready();
        long_notes(&mut app, &mut s);
        app.focus = Pane::Detail;
        run(&mut app, &mut s, &[Action::MoveDown, Action::MoveDown]);
        assert_eq!(app.detail_scroll, 2);
        // Another fdo completes task 1: the selection moves on.
        second(&tmp).complete(&ids(&[1]), false).unwrap();
        run(&mut app, &mut s, &[Action::Tick]);
        assert_ne!(cursor_id(&app), 1);
        assert_eq!(app.detail_scroll, 0);
    }

    #[test]
    fn picker_cursor_is_clamped_after_a_reload() {
        let (tmp, mut s, mut app) = ready();
        run(&mut app, &mut s, &[Action::PickProject]);
        run(&mut app, &mut s, &[Action::PickerDown, Action::PickerDown]);
        assert_eq!(app.picker_cursor, 2);
        // Another fdo deletes the home and travel tasks: one project left.
        second(&tmp).delete(&ids(&[7, 8]), false).unwrap();
        run(&mut app, &mut s, &[Action::Tick]);
        assert_eq!(app.picker_items().len(), 1);
        assert_eq!(app.picker_cursor, 0);
    }

    #[test]
    fn detail_focus_scrolls_the_detail() {
        let (_tmp, mut s, mut app) = ready();
        long_notes(&mut app, &mut s);
        app.focus = Pane::Detail;
        run(&mut app, &mut s, &[Action::MoveDown, Action::MoveDown]);
        assert_eq!((app.detail_scroll, app.list_cursor), (2, 0));
        run(&mut app, &mut s, &[Action::Top]);
        assert_eq!(app.detail_scroll, 0);
    }

    #[test]
    fn select_in_sidebar_opens_view_and_focuses_list() {
        let (_tmp, mut s, mut app) = ready();
        app.focus = Pane::Sidebar;
        app.side_cursor = 2;
        run(&mut app, &mut s, &[Action::Select]);
        assert_eq!(app.view, View::Inbox);
        assert_eq!(app.focus, Pane::List);
        assert_eq!(task_ids(&app), [5]);
    }

    #[test]
    fn select_on_parent_folds_and_unfolds() {
        let (_tmp, mut s, mut app) = ready();
        select(&mut app, 2);
        run(&mut app, &mut s, &[Action::Select]);
        assert_eq!(task_ids(&app), [1, 2]);
        run(&mut app, &mut s, &[Action::Select]);
        assert_eq!(task_ids(&app), [1, 2, 3, 4]);
    }

    #[test]
    fn number_keys_open_views_and_keep_focus() {
        let (_tmp, mut s, mut app) = ready();
        app.focus = Pane::Sidebar;
        run(&mut app, &mut s, &[Action::OpenView(3)]);
        assert_eq!(app.view, View::All);
        assert_eq!(app.focus, Pane::Sidebar);
        assert_eq!(app.side_cursor, 3);
        run(&mut app, &mut s, &[Action::OpenView(4)]);
        // The done subtask 3 comes with its open parent 2 as a context row.
        assert_eq!(task_ids(&app), [2, 3, 6, 9]);
    }

    #[test]
    fn show_done_toggles_and_keeps_the_selection() {
        let (_tmp, mut s, mut app) = ready();
        run(&mut app, &mut s, &[Action::OpenView(2), Action::ShowDone]);
        assert!(app.show_done);
        assert_eq!(task_ids(&app), [5, 6, 9]);
        assert_eq!(cursor_id(&app), 5);
        assert_eq!(message(&app), Some("showing done tasks · . to hide"));
        run(&mut app, &mut s, &[Action::ShowDone]);
        assert_eq!(task_ids(&app), [5]);
        assert_eq!(message(&app), Some("done tasks hidden"));
    }

    #[test]
    fn show_done_in_done_view_says_so() {
        let (_tmp, mut s, mut app) = ready();
        run(&mut app, &mut s, &[Action::OpenView(4), Action::ShowDone]);
        assert!(!app.show_done);
        assert_eq!(
            message(&app),
            Some("the Done view already shows done tasks")
        );
    }

    #[test]
    fn group_keeps_the_selected_task() {
        let (_tmp, mut s, mut app) = ready();
        run(&mut app, &mut s, &[Action::OpenView(3)]);
        select(&mut app, 5);
        run(&mut app, &mut s, &[Action::GroupByProject]);
        assert!(app.grouped());
        assert_eq!(cursor_id(&app), 5);
        assert_eq!(message(&app), Some("grouped by project · o to ungroup"));
        run(&mut app, &mut s, &[Action::GroupByProject]);
        assert_eq!(message(&app), Some("ungrouped"));
    }

    #[test]
    fn group_in_project_view_says_no_effect() {
        let (_tmp, mut s, mut app) = ready();
        app.view = project("work");
        app.reload(&mut s).unwrap();
        run(&mut app, &mut s, &[Action::GroupByProject]);
        assert_eq!(
            message(&app),
            Some("grouped by project (no effect inside a project)")
        );
    }

    #[test]
    fn show_tags_toggles() {
        let (_tmp, mut s, mut app) = ready();
        run(&mut app, &mut s, &[Action::ShowTags]);
        assert!(app.show_tags);
        assert_eq!(message(&app), Some("tags shown · t to hide"));
        run(&mut app, &mut s, &[Action::ShowTags]);
        assert_eq!(message(&app), Some("tags hidden"));
    }

    #[test]
    fn actions_clear_the_message_but_ticks_do_not() {
        let (_tmp, mut s, mut app) = ready();
        app.message = Some(Message::info("hello"));
        run(&mut app, &mut s, &[Action::Tick]);
        assert_eq!(message(&app), Some("hello"));
        run(&mut app, &mut s, &[Action::MoveDown]);
        assert_eq!(app.message, None);
    }

    #[test]
    fn toggle_detail_overrides_width() {
        let (_tmp, mut s) = service();
        let mut app = App::new(&mut s, options(), (100, 30)).unwrap();
        assert!(app.areas.detail.is_none());
        run(&mut app, &mut s, &[Action::ToggleDetail]);
        assert!(app.areas.detail.is_some());
        run(&mut app, &mut s, &[Action::ToggleSidebar]);
        assert!(app.areas.sidebar.is_none());
    }

    #[test]
    fn resize_below_110_hides_detail_and_moves_focus_to_list() {
        let (_tmp, mut s, mut app) = ready();
        app.focus = Pane::Detail;
        run(&mut app, &mut s, &[Action::Resize(100, 30)]);
        assert!(app.areas.detail.is_none());
        assert_eq!(app.focus, Pane::List);
    }

    #[test]
    fn resize_below_60_hides_sidebar() {
        let (_tmp, mut s, mut app) = ready();
        app.focus = Pane::Sidebar;
        run(&mut app, &mut s, &[Action::Resize(59, 30)]);
        assert!(app.areas.sidebar.is_none());
        assert_eq!(app.focus, Pane::List);
    }

    #[test]
    fn picker_narrows_and_opens_the_project() {
        let (_tmp, mut s, mut app) = ready();
        run(&mut app, &mut s, &[Action::PickProject]);
        assert_eq!(app.mode, Mode::Picker(PickKind::Project));
        assert_eq!(app.picker_items().len(), 3);
        run(
            &mut app,
            &mut s,
            &[Action::PickerInput('W'), Action::PickerInput('o')],
        );
        assert_eq!(app.picker_items(), [(project("work"), 3)]);
        run(&mut app, &mut s, &[Action::PickerOpen]);
        assert_eq!(app.view, project("work"));
        assert_eq!((app.mode, app.focus), (Mode::Normal, Pane::List));
    }

    #[test]
    fn tag_picker_lists_tags() {
        let (_tmp, mut s, mut app) = ready();
        run(
            &mut app,
            &mut s,
            &[Action::PickTag, Action::PickerDown, Action::PickerDown],
        );
        assert_eq!(app.picker_cursor, 1);
        run(&mut app, &mut s, &[Action::PickerOpen]);
        assert_eq!(app.view, View::Tag(TagName::new("trip").unwrap()));
    }

    #[test]
    fn picker_with_no_match_opens_nothing() {
        let (_tmp, mut s, mut app) = ready();
        run(
            &mut app,
            &mut s,
            &[
                Action::PickProject,
                Action::PickerInput('z'),
                Action::PickerOpen,
            ],
        );
        assert_eq!(app.view, View::Today);
        assert_eq!(app.mode, Mode::Picker(PickKind::Project));
    }

    #[test]
    fn picker_backspace_on_empty_cancels() {
        let (_tmp, mut s, mut app) = ready();
        run(
            &mut app,
            &mut s,
            &[
                Action::PickProject,
                Action::PickerInput('w'),
                Action::PickerBackspace,
            ],
        );
        assert_eq!(app.mode, Mode::Picker(PickKind::Project));
        run(&mut app, &mut s, &[Action::PickerBackspace]);
        assert_eq!(app.mode, Mode::Normal);
    }

    #[test]
    fn help_scrolls_and_stops_at_the_end() {
        let (_tmp, mut s) = service();
        fixture(&mut s);
        // 14 rows: the help box shows 12 of its rows.
        let mut app = App::new(&mut s, options(), (80, 14)).unwrap();
        let most = app.help_len - 12;
        run(&mut app, &mut s, &[Action::Help]);
        run(&mut app, &mut s, &[Action::MoveDown; 40]);
        assert_eq!(app.help_scroll, most);
        assert_eq!(app.list_cursor, 0, "the list stays put under the help");
        run(
            &mut app,
            &mut s,
            &[Action::Top, Action::MoveDown, Action::HalfPageDown],
        );
        assert_eq!(app.help_scroll, 1 + 6);
        run(&mut app, &mut s, &[Action::Bottom]);
        assert_eq!(app.help_scroll, most);
        run(&mut app, &mut s, &[Action::Cancel, Action::Help]);
        assert_eq!(app.help_scroll, 0);
    }

    #[test]
    fn help_opens_and_cancel_closes() {
        let (_tmp, mut s, mut app) = ready();
        run(&mut app, &mut s, &[Action::Help]);
        assert_eq!(app.mode, Mode::Help);
        run(&mut app, &mut s, &[Action::Cancel]);
        assert_eq!(app.mode, Mode::Normal);
    }

    #[test]
    fn quit_returns_effect() {
        let (_tmp, mut s, mut app) = ready();
        assert_eq!(run(&mut app, &mut s, &[Action::Quit]), [Effect::Quit]);
    }

    #[test]
    fn tick_reloads_after_another_connection_writes() {
        let (tmp, mut s, mut app) = ready();
        add(&mut second(&tmp), "New thing due:today");
        run(&mut app, &mut s, &[Action::Tick]);
        assert_eq!(task_ids(&app), [1, 2, 3, 4, 10]);
    }

    /// A clock the test can move forward.
    #[derive(Debug, Clone)]
    struct MovingClock(std::sync::Arc<std::sync::Mutex<jiff::Timestamp>>);

    impl crate::clock::Clock for MovingClock {
        fn now(&self) -> jiff::Timestamp {
            *self.0.lock().unwrap()
        }
        fn today(&self) -> jiff::civil::Date {
            self.now().to_zoned_datetime(TimeZone::UTC).date()
        }
        fn moment(&self) -> crate::clock::Moment {
            crate::clock::Moment {
                now: self.now(),
                today: self.today(),
            }
        }
    }

    #[test]
    fn tick_reloads_when_the_day_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(&tmp.path().join("ferrodo.db")).unwrap();
        let clock = MovingClock(std::sync::Arc::new(std::sync::Mutex::new(now())));
        let mut s = TaskService::new(store, Box::new(clock.clone()), Settings::default());
        add(&mut s, "Today's task due:today");
        add(&mut s, "Tomorrow's task due:tomorrow");
        let mut app = app(&mut s);
        assert_eq!(task_ids(&app), [1]);
        *clock.0.lock().unwrap() = ts("2026-10-10T00:00:05Z");
        run(&mut app, &mut s, &[Action::Tick]);
        assert_eq!(app.today, d("2026-10-10"));
        assert_eq!(task_ids(&app), [1, 2]);
    }

    #[test]
    fn tick_without_changes_does_not_reload() {
        let (_tmp, mut s, mut app) = ready();
        app.rows.clear();
        app.rebuild_lines();
        run(&mut app, &mut s, &[Action::Tick]);
        assert!(app.rows.is_empty(), "reloaded without a change");
    }

    #[test]
    fn empty_database_every_action_is_a_no_op() {
        let (_tmp, mut s) = service();
        let mut app = app(&mut s);
        let all = [
            Action::MoveDown,
            Action::MoveUp,
            Action::Top,
            Action::Bottom,
            Action::HalfPageDown,
            Action::HalfPageUp,
            Action::FocusLeft,
            Action::Select,
            Action::FocusRight,
            Action::FocusRight,
            Action::Select,
            Action::FocusNext,
            Action::FocusPrev,
            Action::OpenView(4),
            Action::ShowDone,
            Action::OpenView(0),
            Action::ShowDone,
            Action::GroupByProject,
            Action::ShowTags,
            Action::ToggleSidebar,
            Action::ToggleDetail,
            Action::PickProject,
            Action::PickerDown,
            Action::PickerUp,
            Action::PickerInput('x'),
            Action::PickerOpen,
            Action::Cancel,
            Action::PickTag,
            Action::PickerBackspace,
            Action::Help,
            Action::Cancel,
            Action::Tick,
            Action::Resize(39, 9),
            Action::MoveDown,
            Action::Resize(120, 30),
        ];
        run(&mut app, &mut s, &all);
        assert_eq!((app.list_cursor, app.list_offset), (0, 0));
        assert!(app.selected().is_none());
    }
}
