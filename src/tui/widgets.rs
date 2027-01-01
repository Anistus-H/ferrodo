//! `render` (spec §4.3): draws the [`App`] on a frame. Pure: it reads the
//! state and calls no service.

mod confirm;
mod detail;
mod help;
mod input_box;
mod picker;
mod sidebar;
mod status_bar;
mod task_list;

pub(crate) use detail::max_scroll as detail_max_scroll;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::symbols::border;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};

use crate::service::View;
use crate::tui::app::{App, MIN_SIZE, Mode, Pane};
use crate::tui::keymap::Keymap;
use crate::tui::theme::Theme;

/// Draws the whole screen.
pub(crate) fn render(app: &App, keymap: &Keymap, frame: &mut Frame) {
    let theme = &app.options.theme;
    let screen = frame.area();
    if theme.modern && theme.colored {
        let base = Style::new().bg(theme.bg).fg(theme.text);
        frame.render_widget(Block::new().style(base), screen);
    }
    if app.too_small() {
        let text = format!("terminal too small (need {}x{})", MIN_SIZE.0, MIN_SIZE.1);
        let middle = Rect::new(screen.x, screen.y + screen.height / 2, screen.width, 1);
        frame.render_widget(Paragraph::new(text).centered(), middle);
        return;
    }
    let panes = app.panes();
    let last = panes.len() - 1;
    for (i, pane) in panes.iter().enumerate() {
        let focused = app.focus == *pane;
        let joins = Joins {
            first: i == 0,
            last: i == last,
        };
        match pane {
            Pane::Sidebar => {
                if let Some(area) = app.areas.sidebar {
                    let block = pane_block(theme, "Views", focused, joins);
                    sidebar::render(app, frame, area, block, focused);
                }
            }
            Pane::List => {
                let block = pane_block(theme, &list_title(app), focused, joins);
                task_list::render(app, frame, app.areas.list, block, focused);
            }
            Pane::Detail => {
                if let Some(area) = app.areas.detail {
                    let block = pane_block(theme, "Detail", focused, joins);
                    detail::render(app, frame, area, block);
                }
            }
        }
    }
    status_bar::render(app, keymap, frame, app.areas.status);
    match app.mode {
        Mode::Help => help::render(app, keymap, frame, screen),
        Mode::Picker(kind) => picker::render(app, kind, frame, screen),
        Mode::Input(kind) => input_box::render(app, kind, frame, screen),
        Mode::Confirm(kind) => confirm::render(app, kind, frame, screen),
        // The search line is the status bar's.
        Mode::Normal | Mode::Search => {}
    }
}

/// Where a pane sits, for the plain look's joined borders.
#[derive(Clone, Copy)]
struct Joins {
    first: bool,
    last: bool,
}

/// A pane's box. Modern: its own rounded box, the border and title in the
/// accent colour when focused. Plain: boxes share border columns, joined
/// with `┬ ┴ ├ ┤` to the status bar below.
fn pane_block<'a>(theme: &Theme, title: &str, focused: bool, joins: Joins) -> Block<'a> {
    let title_style = if focused {
        theme.accent_style()
    } else {
        theme.muted()
    };
    let title = Span::styled(format!(" {title} "), title_style);
    if !theme.joined() {
        let border = if focused { theme.accent } else { theme.border };
        return Block::bordered()
            .border_type(theme.borders)
            .border_style(theme.fg(border))
            .title(title);
    }
    let set = border::Set {
        top_left: if joins.first { "┌" } else { "┬" },
        bottom_left: if joins.first { "├" } else { "┴" },
        bottom_right: if joins.last { "┤" } else { "┘" },
        ..border::PLAIN
    };
    Block::new()
        .borders(Borders::ALL)
        .border_set(set)
        .title(title)
}

/// A view's name: `Today`, `@work`, `+backend`.
fn view_name(view: &View) -> String {
    match view {
        View::Today => "Today".to_string(),
        View::Upcoming => "Upcoming".to_string(),
        View::Inbox => "Inbox".to_string(),
        View::All => "All".to_string(),
        View::Done => "Done".to_string(),
        View::Project(p) => format!("@{}", p.as_str()),
        View::Tag(t) => format!("+{}", t.as_str()),
    }
}

/// `Today (4)`, `@work (7 + 2 done)`, `+backend (2)`, then ` /query` while
/// a search is on.
fn list_title(app: &App) -> String {
    let name = view_name(&app.view);
    let title = match app.counts() {
        (open, 0) if !app.show_done || app.view == View::Done => format!("{name} ({open})"),
        (open, done) => format!("{name} ({open} + {done} done)"),
    };
    match app.search.text().trim() {
        "" => title,
        query => format!("{title} /{query}"),
    }
}

/// A `w` × `h` rectangle in the middle of `area` (smaller if it must be;
/// it may cover the whole area).
fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    )
}

/// Clears a popup's area (painting it in the raised shade when modern)
/// and returns its box.
fn popup<'a>(theme: &Theme, frame: &mut Frame, area: Rect, title: &str, hint: &str) -> Block<'a> {
    frame.render_widget(Clear, area);
    let mut block = Block::bordered()
        .border_type(theme.borders)
        .title(Span::styled(format!(" {title} "), theme.accent_style()));
    if !hint.is_empty() {
        block = block.title_bottom(
            Line::from(Span::styled(format!(" {hint} "), theme.muted())).right_aligned(),
        );
    }
    if theme.modern && theme.colored {
        block = block
            .border_style(Style::new().fg(theme.accent))
            .style(Style::new().bg(theme.surface).fg(theme.text));
    }
    block
}

/// A line padded (or cut) to exactly `width` columns, so a background
/// covers the whole row.
fn fill(mut spans: Vec<Span<'static>>, width: usize) -> Line<'static> {
    let used: usize = spans.iter().map(Span::width).sum();
    if used < width {
        spans.push(Span::raw(" ".repeat(width - used)));
    }
    Line::from(spans)
}

/// Bold text.
fn bold() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::TaskService;
    use crate::service::test_support::*;
    use crate::tui::action::Action;
    use crate::tui::app::fixture::*;
    use crate::tui::app::{Options, Pane};
    use crate::tui::theme::Theme;
    use crate::tui::update::update;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::style::Color;

    fn app_sized(s: &mut TaskService, options: Options, w: u16, h: u16) -> App {
        App::new(s, options, (w, h)).unwrap()
    }

    fn draw(app: &App) -> Terminal<TestBackend> {
        let mut terminal = Terminal::new(TestBackend::new(app.size.0, app.size.1)).unwrap();
        terminal
            .draw(|frame| render(app, &Keymap::default(), frame))
            .unwrap();
        terminal
    }

    fn with_fixture(w: u16, h: u16) -> (tempfile::TempDir, TaskService, App) {
        let (tmp, mut s) = service();
        fixture(&mut s);
        let app = app_sized(&mut s, options(), w, h);
        (tmp, s, app)
    }

    fn act(app: &mut App, s: &mut TaskService, actions: &[Action]) {
        for &action in actions {
            update(app, action, s).unwrap();
        }
    }

    /// Row `y` of the screen as text.
    fn row(terminal: &Terminal<TestBackend>, y: u16) -> String {
        let buffer = terminal.backend().buffer();
        (0..buffer.area.width)
            .map(|x| buffer[(x, y)].symbol().to_string())
            .collect()
    }

    fn themed(theme: Theme) -> Options {
        Options { theme, ..options() }
    }

    #[test]
    fn today_120x30() {
        let (_tmp, _s, app) = with_fixture(120, 30);
        insta::assert_snapshot!(draw(&app).backend());
    }

    #[test]
    fn today_80x24() {
        let (_tmp, _s, app) = with_fixture(80, 24);
        insta::assert_snapshot!(draw(&app).backend());
    }

    #[test]
    fn today_50x15() {
        let (_tmp, _s, app) = with_fixture(50, 15);
        insta::assert_snapshot!(draw(&app).backend());
    }

    #[test]
    fn too_small_39x12() {
        let (_tmp, _s, app) = with_fixture(39, 12);
        let terminal = draw(&app);
        insta::assert_snapshot!(terminal.backend());
        assert!(row(&terminal, 6).contains("terminal too small (need 40x10)"));
    }

    #[test]
    fn all_grouped_with_tags_120x30() {
        let (_tmp, mut s, mut app) = with_fixture(120, 30);
        act(
            &mut app,
            &mut s,
            &[
                Action::OpenView(3),
                Action::GroupByProject,
                Action::ShowTags,
            ],
        );
        insta::assert_snapshot!(draw(&app).backend());
    }

    #[test]
    fn all_with_projects_and_tags_100x24() {
        let (_tmp, mut s, mut app) = with_fixture(100, 24);
        act(&mut app, &mut s, &[Action::OpenView(3), Action::ShowTags]);
        insta::assert_snapshot!(draw(&app).backend());
    }

    #[test]
    fn upcoming_headings_100x24() {
        let (_tmp, mut s, mut app) = with_fixture(100, 24);
        act(&mut app, &mut s, &[Action::OpenView(1)]);
        insta::assert_snapshot!(draw(&app).backend());
    }

    #[test]
    fn done_toggle_100x24() {
        let (_tmp, mut s, mut app) = with_fixture(100, 24);
        act(&mut app, &mut s, &[Action::OpenView(2), Action::ShowDone]);
        insta::assert_snapshot!(draw(&app).backend());
    }

    #[test]
    fn done_view_100x24() {
        let (_tmp, mut s, mut app) = with_fixture(100, 24);
        act(&mut app, &mut s, &[Action::OpenView(4)]);
        insta::assert_snapshot!(draw(&app).backend());
    }

    #[test]
    fn folded_parent_120x30() {
        let (_tmp, mut s, mut app) = with_fixture(120, 30);
        act(&mut app, &mut s, &[Action::MoveDown, Action::Select]);
        insta::assert_snapshot!(draw(&app).backend());
    }

    #[test]
    fn sidebar_focus_120x30() {
        let (_tmp, mut s, mut app) = with_fixture(120, 30);
        act(
            &mut app,
            &mut s,
            &[Action::FocusLeft, Action::MoveDown, Action::MoveDown],
        );
        insta::assert_snapshot!(draw(&app).backend());
    }

    #[test]
    fn help_overlay_100x30() {
        let (_tmp, mut s, mut app) = with_fixture(100, 30);
        act(&mut app, &mut s, &[Action::Help]);
        insta::assert_snapshot!(draw(&app).backend());
    }

    #[test]
    fn help_reaches_every_key_at_80x24() {
        let (_tmp, mut s, mut app) = with_fixture(80, 24);
        act(&mut app, &mut s, &[Action::Help]);
        let screen = |app: &App| {
            let terminal = draw(app);
            (0..24).map(|y| row(&terminal, y)).collect::<String>()
        };
        let top = screen(&app);
        assert!(top.contains("move down") && top.contains("↓ more"), "{top}");
        act(&mut app, &mut s, &[Action::Bottom]);
        let bottom = screen(&app);
        assert!(
            bottom.contains("quit") && bottom.contains("↑ more"),
            "{bottom}"
        );
    }

    #[test]
    fn short_help_scrolls_to_quit() {
        let (_tmp, mut s, mut app) = with_fixture(80, 14);
        act(&mut app, &mut s, &[Action::Help]);
        let screen = |app: &App| {
            let terminal = draw(app);
            (0..14).map(|y| row(&terminal, y)).collect::<String>()
        };
        let top = screen(&app);
        assert!(top.contains("move down") && !top.contains("quit"), "{top}");
        assert!(top.contains("↓ more") && !top.contains("↑ more"), "{top}");
        act(&mut app, &mut s, &[Action::Bottom]);
        let bottom = screen(&app);
        assert!(
            bottom.contains("quit") && !bottom.contains("move down"),
            "{bottom}"
        );
        assert!(
            bottom.contains("↑ more") && !bottom.contains("↓ more"),
            "{bottom}"
        );
    }

    #[test]
    fn short_picker_keeps_the_selection_on_screen() {
        let (_tmp, mut s) = service();
        for n in 1..=12 {
            add(&mut s, &format!("task {n} @proj{n:02}"));
        }
        let mut app = app_sized(&mut s, options(), 100, 11);
        act(&mut app, &mut s, &[Action::PickProject]);
        act(&mut app, &mut s, &[Action::PickerDown; 9]);
        let terminal = draw(&app);
        let screen: String = (0..11).map(|y| row(&terminal, y)).collect();
        assert!(screen.contains("proj10"), "{screen}");
    }

    #[test]
    fn project_picker_100x24() {
        let (_tmp, mut s, mut app) = with_fixture(100, 24);
        act(
            &mut app,
            &mut s,
            &[Action::PickProject, Action::PickerInput('o')],
        );
        insta::assert_snapshot!(draw(&app).backend());
    }

    #[test]
    fn empty_database_100x24() {
        let (_tmp, mut s) = service();
        let mut app = app_sized(&mut s, options(), 100, 24);
        act(&mut app, &mut s, &[Action::PickProject]);
        insta::assert_snapshot!(draw(&app).backend());
    }

    #[test]
    fn terminal_theme_80x24() {
        let (_tmp, mut s) = service();
        fixture(&mut s);
        let app = app_sized(&mut s, themed(Theme::terminal()), 80, 24);
        insta::assert_snapshot!(draw(&app).backend());
    }

    #[test]
    fn monochrome_80x24() {
        let (_tmp, mut s) = service();
        fixture(&mut s);
        let app = app_sized(&mut s, themed(Theme::monochrome()), 80, 24);
        insta::assert_snapshot!(draw(&app).backend());
    }

    #[test]
    fn focused_border_uses_the_accent() {
        let (_tmp, _s, app) = with_fixture(120, 30);
        let terminal = draw(&app);
        let list = app.areas.list;
        let corner = &terminal.backend().buffer()[(list.x, list.y)];
        assert_eq!(corner.fg, Color::Rgb(0x6c, 0x9f, 0xd8));
        let sidebar = app.areas.sidebar.unwrap();
        let other = &terminal.backend().buffer()[(sidebar.x, sidebar.y)];
        assert_eq!(other.fg, app.options.theme.border);
    }

    #[test]
    fn selected_row_is_tinted() {
        let (_tmp, _s, app) = with_fixture(120, 30);
        let terminal = draw(&app);
        let list = app.areas.list;
        let buffer = terminal.backend().buffer();
        // The cursor is on the first task, the list's first inside line.
        let cell = &buffer[(list.x + 10, list.y + 1)];
        assert_eq!(cell.bg, app.options.theme.sel);
        let below = &buffer[(list.x + 10, list.y + 2)];
        assert_eq!(below.bg, app.options.theme.bg);
    }

    #[test]
    fn overdue_date_is_red() {
        let (_tmp, _s, app) = with_fixture(120, 30);
        let terminal = draw(&app);
        let list = app.areas.list;
        let line = row(&terminal, list.y + 1);
        let at = line.find("Oct 04").unwrap();
        let x = u16::try_from(line[..at].chars().count()).unwrap();
        let cell = &terminal.backend().buffer()[(x, list.y + 1)];
        assert_eq!(cell.fg, app.options.theme.red);
    }

    #[test]
    fn monochrome_has_no_colors() {
        let (_tmp, mut s) = service();
        fixture(&mut s);
        let mut app = app_sized(&mut s, themed(Theme::monochrome()), 120, 30);
        act(&mut app, &mut s, &[Action::ShowTags, Action::PickProject]);
        let terminal = draw(&app);
        for cell in terminal.backend().buffer().content() {
            assert_eq!((cell.fg, cell.bg), (Color::Reset, Color::Reset), "{cell:?}");
        }
    }

    #[test]
    fn wide_titles_are_cut_by_width() {
        let (_tmp, mut s) = service();
        add(
            &mut s,
            "修复登录错误并且写很多测试然后再检查一遍 🚀🚀 @a-very-long-project-name due:today",
        );
        let app = app_sized(&mut s, options(), 50, 15);
        assert_eq!(app.focus, Pane::List);
        let terminal = draw(&app);
        let line = row(&terminal, app.areas.list.y + 1);
        assert!(line.contains('…'), "{line}");
        assert!(line.trim_end().ends_with("today │"), "{line}");
    }

    #[test]
    fn notes_control_characters_are_escaped() {
        let (_tmp, mut s) = service();
        let mut task = add(&mut s, "Has notes due:today");
        task.notes = Some("a\u{1b}[31mb\tc\rd".to_string());
        save(&mut s, &task);
        let app = app_sized(&mut s, options(), 120, 30);
        let terminal = draw(&app);
        let cells = terminal.backend().buffer().content();
        assert!(
            cells
                .iter()
                .all(|c| !c.symbol().chars().any(char::is_control))
        );
        let shown = (0..30).map(|y| row(&terminal, y)).collect::<String>();
        assert!(shown.contains(r"a\u{1b}[31mb"), "{shown}");
        assert!(shown.contains(r"c\u{d}d"), "{shown}");
    }

    /// Spec §15.4 (as decided 2027-01-01): at 10,000 tasks a reload takes
    /// under 50 ms, and a key plus the redraw under 16 ms, grouped or not.
    #[test]
    #[cfg_attr(
        debug_assertions,
        ignore = "timing: cargo test --release --lib tui_is_fast_enough -- --nocapture"
    )]
    fn tui_is_fast_enough() {
        use std::time::{Duration, Instant};
        let (_tmp, mut s) = service();
        seed_10k(&mut s);
        let mut app = app_sized(&mut s, options(), 160, 50);
        act(&mut app, &mut s, &[Action::OpenView(3)]);
        let best = |n: usize, run: &mut dyn FnMut()| {
            (0..n)
                .map(|_| {
                    let start = Instant::now();
                    run();
                    start.elapsed()
                })
                .min()
                .unwrap()
        };
        let reload = best(3, &mut || app.reload(&mut s).unwrap());
        eprintln!("reload: {reload:?}");
        let mut terminal = Terminal::new(TestBackend::new(160, 50)).unwrap();
        let mut key_and_draw = |app: &mut App, s: &mut TaskService| {
            best(5, &mut || {
                update(app, Action::MoveDown, s).unwrap();
                terminal
                    .draw(|frame| render(app, &Keymap::default(), frame))
                    .unwrap();
            })
        };
        let plain = key_and_draw(&mut app, &mut s);
        act(
            &mut app,
            &mut s,
            &[Action::GroupByProject, Action::ShowDone],
        );
        let grouped = key_and_draw(&mut app, &mut s);
        eprintln!("key + draw: {plain:?}, grouped with done: {grouped:?}");
        assert!(reload < Duration::from_millis(50), "reload {reload:?}");
        assert!(plain < Duration::from_millis(16), "key + draw {plain:?}");
        assert!(grouped < Duration::from_millis(16), "grouped {grouped:?}");
    }

    #[test]
    fn done_titles_are_struck_through() {
        let (_tmp, mut s, mut app) = with_fixture(100, 24);
        act(&mut app, &mut s, &[Action::OpenView(4)]);
        let terminal = draw(&app);
        let list = app.areas.list;
        let line = row(&terminal, list.y + 3);
        let at = line.find("Call the bank").unwrap();
        let x = u16::try_from(line[..at].chars().count()).unwrap();
        let cell = &terminal.backend().buffer()[(x, list.y + 3)];
        assert!(
            cell.modifier
                .contains(ratatui::style::Modifier::CROSSED_OUT)
        );
    }

    // ---- changing tasks (PR 2) -------------------------------------------

    fn input_key(code: ratatui::crossterm::event::KeyCode) -> Action {
        use ratatui::crossterm::event::{KeyEvent, KeyModifiers};
        Action::InputKey(KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn type_text(app: &mut App, s: &mut TaskService, text: &str) {
        use ratatui::crossterm::event::KeyCode;
        for c in text.chars() {
            act(app, s, &[input_key(KeyCode::Char(c))]);
        }
    }

    #[test]
    fn add_box_100x24() {
        let (_tmp, mut s, mut app) = with_fixture(100, 24);
        act(&mut app, &mut s, &[Action::Add]);
        insta::assert_snapshot!(draw(&app).backend());
    }

    #[test]
    fn edit_box_with_error_100x24() {
        use ratatui::crossterm::event::KeyCode;
        let (_tmp, mut s, mut app) = with_fixture(100, 24);
        act(&mut app, &mut s, &[Action::Edit]);
        type_text(&mut app, &mut s, " p:zz");
        act(&mut app, &mut s, &[input_key(KeyCode::Enter)]);
        assert!(app.input_error.is_some());
        insta::assert_snapshot!(draw(&app).backend());
    }

    #[test]
    fn subtask_box_100x24() {
        let (_tmp, mut s, mut app) = with_fixture(100, 24);
        select(&mut app, 2);
        act(&mut app, &mut s, &[Action::AddSubtask]);
        type_text(&mut app, &mut s, "docs");
        insta::assert_snapshot!(draw(&app).backend());
    }

    #[test]
    fn delete_confirm_100x24() {
        let (_tmp, mut s, mut app) = with_fixture(100, 24);
        select(&mut app, 2);
        act(&mut app, &mut s, &[Action::Delete]);
        let terminal = draw(&app);
        let screen: String = (0..24).map(|y| row(&terminal, y)).collect();
        assert!(
            screen.contains("Delete \"Write tests\" and its 2 subtasks?"),
            "{screen}"
        );
        insta::assert_snapshot!(terminal.backend());
    }

    #[test]
    fn delete_confirm_without_subtasks_asks_plainly() {
        let (_tmp, mut s, mut app) = with_fixture(100, 24);
        app.options.confirm_delete = crate::config::ConfirmDelete::Always;
        select(&mut app, 1);
        act(&mut app, &mut s, &[Action::Delete]);
        let terminal = draw(&app);
        let screen: String = (0..24).map(|y| row(&terminal, y)).collect();
        assert!(screen.contains("Delete \"Fix login bug\"?"), "{screen}");
        assert!(!screen.contains("subtask"), "{screen}");
        // A subtask is asked about by its title too.
        act(&mut app, &mut s, &[Action::Cancel]);
        select(&mut app, 4);
        act(&mut app, &mut s, &[Action::Delete]);
        let terminal = draw(&app);
        let screen: String = (0..24).map(|y| row(&terminal, y)).collect();
        assert!(screen.contains("Delete \"integration\"?"), "{screen}");
    }

    #[test]
    fn complete_confirm_100x24() {
        let (_tmp, mut s, mut app) = with_fixture(100, 24);
        select(&mut app, 2);
        act(&mut app, &mut s, &[Action::ToggleDone]);
        let terminal = draw(&app);
        let screen: String = (0..24).map(|y| row(&terminal, y)).collect();
        assert!(
            screen.contains("Complete \"Write tests\" and its 1 open subtask?"),
            "{screen}"
        );
        insta::assert_snapshot!(terminal.backend());
    }

    #[test]
    fn search_line_100x24() {
        let (_tmp, mut s, mut app) = with_fixture(100, 24);
        act(&mut app, &mut s, &[Action::OpenView(3), Action::Search]);
        type_text(&mut app, &mut s, "@work");
        insta::assert_snapshot!(draw(&app).backend());
    }

    #[test]
    fn search_error_100x24() {
        use ratatui::crossterm::event::KeyCode;
        let (_tmp, mut s, mut app) = with_fixture(100, 24);
        act(&mut app, &mut s, &[Action::OpenView(3), Action::Search]);
        type_text(&mut app, &mut s, "Fix p:h");
        act(&mut app, &mut s, &[input_key(KeyCode::Backspace)]);
        insta::assert_snapshot!(draw(&app).backend());
    }

    #[test]
    fn list_title_shows_the_search_and_an_empty_result_says_so() {
        use ratatui::crossterm::event::KeyCode;
        let (_tmp, mut s, mut app) = with_fixture(100, 24);
        act(&mut app, &mut s, &[Action::OpenView(3), Action::Search]);
        type_text(&mut app, &mut s, "zzz");
        act(&mut app, &mut s, &[input_key(KeyCode::Enter)]);
        let terminal = draw(&app);
        let screen: String = (0..24).map(|y| row(&terminal, y)).collect();
        assert!(screen.contains("All (0) /zzz"), "{screen}");
        assert!(screen.contains("no tasks match the search"), "{screen}");
    }

    #[test]
    fn long_input_scrolls_60x20() {
        let (_tmp, mut s, mut app) = with_fixture(60, 20);
        act(&mut app, &mut s, &[Action::OpenView(2), Action::Add]);
        type_text(
            &mut app,
            &mut s,
            "Write the quarterly report for the board with all the numbers @work p:h",
        );
        insta::assert_snapshot!(draw(&app).backend());
    }

    #[test]
    fn help_with_editing_keys_80x24() {
        let (_tmp, mut s, mut app) = with_fixture(80, 24);
        act(&mut app, &mut s, &[Action::Help]);
        act(&mut app, &mut s, &[Action::MoveDown; 10]);
        insta::assert_snapshot!(draw(&app).backend());
    }

    #[test]
    fn input_cursor_is_placed_by_width() {
        use ratatui::crossterm::event::KeyCode;
        let (_tmp, mut s, mut app) = with_fixture(100, 24);
        act(&mut app, &mut s, &[Action::OpenView(2), Action::Add]);
        type_text(&mut app, &mut s, "修复 bug");
        act(&mut app, &mut s, &[input_key(KeyCode::Left); 4]);
        let mut terminal = draw(&app);
        let box_text_row = app.areas.status.y - 2;
        // Border, a space, then `修复` (4 columns).
        assert_eq!(
            terminal.get_cursor_position().unwrap(),
            ratatui::layout::Position::new(6, box_text_row)
        );
    }

    #[test]
    fn picker_long_query_keeps_the_cursor_inside() {
        let (_tmp, mut s, mut app) = with_fixture(100, 24);
        act(&mut app, &mut s, &[Action::PickProject]);
        for c in "averyveryverylongprojectnamethatdoesnotfitatall".chars() {
            act(&mut app, &mut s, &[Action::PickerInput(c)]);
        }
        let mut terminal = draw(&app);
        let cursor = terminal.get_cursor_position().unwrap();
        // The 40-wide box starts at column 30; its right border is column 69.
        assert!(cursor.x < 69, "{cursor:?}");
        let line = row(&terminal, cursor.y);
        assert!(line.contains("notfitatall"), "{line}");
    }

    fn configured(text: &str, look: crate::tui::theme::Look, w: u16, h: u16) -> App {
        let (tmp, mut s) = service();
        fixture(&mut s);
        let config = crate::config::Config::parse(text).unwrap();
        let options = Options::new(&config, look, jiff::tz::TimeZone::UTC);
        let app = app_sized(&mut s, options, w, h);
        // The database can go: drawing reads only the app.
        drop((tmp, s));
        app
    }

    #[test]
    fn light_theme_thick_borders_100x24() {
        let look = crate::tui::theme::Look {
            colored: true,
            truecolor: true,
        };
        let app = configured(
            "[ui]\ntheme = \"ferrodo-light\"\nborders = \"thick\"",
            look,
            100,
            24,
        );
        let terminal = draw(&app);
        assert_eq!(
            terminal.backend().buffer()[(50, 10)].bg,
            Color::Rgb(0xf6, 0xf7, 0xf9)
        );
        insta::assert_snapshot!(terminal.backend());
    }

    #[test]
    fn terminal_theme_rounded_boxes_80x24() {
        let look = crate::tui::theme::Look {
            colored: true,
            truecolor: false,
        };
        let app = configured("[ui]\nborders = \"rounded\"", look, 80, 24);
        insta::assert_snapshot!(draw(&app).backend());
    }

    #[test]
    fn the_help_hint_follows_the_keys() {
        let (_tmp, _s, app) = with_fixture(100, 24);
        let screen = |keys: &str| {
            let config = crate::config::Config::parse(&format!("[keys]\n{keys}")).unwrap();
            let keymap = Keymap::new(&config.keys);
            let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
            terminal.draw(|frame| render(&app, &keymap, frame)).unwrap();
            row(&terminal, 23)
        };
        assert!(screen("").contains("? help"), "{}", screen(""));
        assert!(screen("help = \"H\"").contains("H help"));
        assert!(!screen("help = []").contains("help"));
    }
}
