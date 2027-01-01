//! The TUI's state (spec §4.3): the open view and its rows, the sidebar's
//! counts, the selection, which panes show, and the session toggles.
//! Rendering reads it; only `update` changes it.

use std::collections::{HashMap, HashSet};

use jiff::civil::Date;
use jiff::tz::TimeZone;
use ratatui::layout::{Constraint, Layout, Rect};

use crate::cli::output::{date_heading, upcoming_date};
use crate::config::{Config, ConfirmDelete, DetailPane};
use crate::error::{Error, Result};
use crate::model::{ShortId, Task, TaskId};
use crate::service::{Overview, TaskService, View, ViewRow, matched_count};
use crate::tui::action::Action;
use crate::tui::input::Input;
use crate::tui::keymap::Keymap;
use crate::tui::theme::{Look, Theme};

/// A pane that can have the focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pane {
    Sidebar,
    List,
    Detail,
}

/// What the `@` / `+` picker lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PickKind {
    Project,
    Tag,
}

/// What the add / edit box is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InputKind {
    Add,
    /// A subtask of this task.
    AddSubtask(ShortId),
    Edit(ShortId),
}

/// What a confirmation asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConfirmKind {
    /// Delete a task with its subtasks.
    Delete(ShortId),
    /// Complete a task with its open subtasks.
    CompleteParent(ShortId),
}

/// What keys currently do (spec §13.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Normal,
    Help,
    Picker(PickKind),
    /// The add / edit box.
    Input(InputKind),
    /// Typing the search.
    Search,
    Confirm(ConfirmKind),
}

/// The status bar's message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Message {
    pub text: String,
    /// Shown after a red `error:`.
    pub error: bool,
}

impl Message {
    pub(crate) fn info(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            error: false,
        }
    }

    /// The error's own words (its hint is for the command line).
    pub(crate) fn error(err: &Error) -> Self {
        Self {
            text: err.to_string(),
            error: true,
        }
    }
}

/// A line of the sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SideItem {
    /// `Projects` or `Tags`.
    Heading(&'static str),
    /// A view with its count (none for Done).
    View(View, Option<usize>),
}

/// What a heading in the task list stands for (it decides its colour).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeadingKind {
    /// An Upcoming day.
    Date,
    /// A project group.
    Project,
    /// The group of tasks without a project.
    NoProject,
    /// The done tasks `.` adds.
    Done,
}

/// A line of the task list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ListLine {
    Heading(String, HeadingKind),
    /// The gap before a heading.
    Blank,
    /// `rows[row]`, or its subtask `sub`.
    Task {
        row: usize,
        sub: Option<usize>,
    },
}

/// Where each pane is on screen, from the last layout. Kept in the state
/// so a later version can tell what a mouse click hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Areas {
    pub sidebar: Option<Rect>,
    pub list: Rect,
    pub detail: Option<Rect>,
    pub status: Rect,
}

/// The sidebar's width.
const SIDEBAR_WIDTH: u16 = 22;
/// Below this width the sidebar hides.
const SIDEBAR_MIN_WIDTH: u16 = 60;
/// The smallest screen the TUI draws on.
pub(crate) const MIN_SIZE: (u16, u16) = (40, 10);

/// How the TUI shows things, decided at startup.
#[derive(Debug, Clone)]
pub(crate) struct Options {
    /// `ui.date_format`.
    pub date_format: String,
    /// For completion dates.
    pub tz: TimeZone,
    pub theme: Theme,
    /// What the terminal can show (to rebuild the theme).
    pub look: Look,
    /// `ui.sidebar`: shown at start (when wide enough).
    pub sidebar: bool,
    /// `ui.detail_pane`.
    pub detail_pane: DetailPane,
    /// `ui.auto_detail_min_width`.
    pub auto_detail_min_width: u16,
    /// `ui.confirm_delete`.
    pub confirm_delete: ConfirmDelete,
    /// The config these options were made from (to tell a real change).
    pub config: Config,
}

impl Options {
    /// The options `config` asks for, on a terminal that can show `look`.
    pub(crate) fn new(config: &Config, look: Look, tz: TimeZone) -> Self {
        Self {
            date_format: config.date_format.clone(),
            tz,
            theme: Theme::build(config, look),
            look,
            sidebar: config.sidebar,
            detail_pane: config.detail_pane,
            auto_detail_min_width: config.auto_detail_min_width,
            confirm_delete: config.confirm_delete,
            config: config.clone(),
        }
    }
}

/// Everything the screen shows.
#[derive(Debug)]
pub(crate) struct App {
    pub view: View,
    pub rows: Vec<ViewRow>,
    pub overview: Overview,
    /// Index into [`App::side_items`].
    pub side_cursor: usize,
    /// Index into the task lines (headings and blanks don't count).
    pub list_cursor: usize,
    /// The first list line on screen.
    pub list_offset: usize,
    pub detail_scroll: u16,
    pub focus: Pane,
    pub folded: HashSet<TaskId>,
    /// `.`: done tasks join the view.
    pub show_done: bool,
    /// `o`: group by project.
    pub group: bool,
    /// `t`: tags on rows.
    pub show_tags: bool,
    /// `[`: the sidebar shown or hidden whatever the width.
    pub sidebar_override: Option<bool>,
    /// `]`: the detail pane shown or hidden whatever the width.
    pub detail_override: Option<bool>,
    pub mode: Mode,
    /// The status bar's message, cleared by the next key.
    pub message: Option<Message>,
    /// The add / edit box.
    pub input: Input,
    /// Why the box's line was refused; cleared by typing.
    pub input_error: Option<String>,
    /// The search (`/`); empty when there is none.
    pub search: Input,
    /// Why the search doesn't parse yet; the rows follow the last search
    /// that did.
    pub search_error: Option<String>,
    /// The last search that parsed.
    good_query: String,
    pub picker_query: String,
    pub picker_cursor: usize,
    /// The first help row on screen.
    pub help_scroll: usize,
    /// How many rows the help has.
    pub help_len: usize,
    /// How the undo key is written, for the ` · u to undo` hint (`None`
    /// when undo has no key).
    pub undo_key: Option<String>,
    /// The terminal's width and height.
    pub size: (u16, u16),
    pub areas: Areas,
    pub today: Date,
    pub options: Options,
    /// The database's data version at the last reload.
    pub data_version: i64,
    /// The task list's lines, rebuilt when the rows, folding or grouping
    /// change (see [`App::rebuild_lines`]).
    lines: Vec<ListLine>,
    /// The task lines among them, as `(row, subtask)`.
    task_lines: Vec<(usize, Option<usize>)>,
}

impl App {
    /// The TUI at start: Today, focus on the list, loaded.
    ///
    /// # Errors
    ///
    /// Database errors.
    pub(crate) fn new(
        service: &mut TaskService,
        options: Options,
        size: (u16, u16),
    ) -> Result<Self> {
        let mut app = Self {
            view: View::Today,
            rows: Vec::new(),
            overview: Overview::default(),
            side_cursor: 0,
            list_cursor: 0,
            list_offset: 0,
            detail_scroll: 0,
            focus: Pane::List,
            folded: HashSet::new(),
            show_done: false,
            group: false,
            show_tags: false,
            sidebar_override: None,
            detail_override: None,
            mode: Mode::Normal,
            message: None,
            input: Input::default(),
            input_error: None,
            search: Input::default(),
            search_error: None,
            good_query: String::new(),
            picker_query: String::new(),
            picker_cursor: 0,
            help_scroll: 0,
            help_len: Keymap::default().help_lines().len(),
            undo_key: Keymap::default().key_name(Action::Undo),
            size,
            areas: Areas::default(),
            today: service.today(),
            options,
            data_version: 0,
            lines: Vec::new(),
            task_lines: Vec::new(),
        };
        app.layout();
        app.reload(service)?;
        Ok(app)
    }

    /// ` · u to undo` after a change, with the key undo has (nothing when
    /// it has none).
    pub(crate) fn undo_hint(&self) -> String {
        self.undo_key
            .as_ref()
            .map(|key| format!(" · {key} to undo"))
            .unwrap_or_default()
    }

    /// Whether the screen is below 40×10, where only a message shows.
    pub(crate) fn too_small(&self) -> bool {
        self.size.0 < MIN_SIZE.0 || self.size.1 < MIN_SIZE.1
    }

    /// Whether the sidebar shows: `[` decides, else the width.
    pub(crate) fn show_sidebar(&self) -> bool {
        self.sidebar_override
            .unwrap_or(self.options.sidebar && self.size.0 >= SIDEBAR_MIN_WIDTH)
    }

    /// Whether the detail pane shows: `]` decides, else the width.
    pub(crate) fn show_detail(&self) -> bool {
        self.detail_override
            .unwrap_or(match self.options.detail_pane {
                DetailPane::Always => true,
                DetailPane::Never => false,
                DetailPane::Auto => self.size.0 >= self.options.auto_detail_min_width,
            })
    }

    /// The visible panes, left to right.
    pub(crate) fn panes(&self) -> Vec<Pane> {
        let mut panes = Vec::with_capacity(3);
        if self.show_sidebar() {
            panes.push(Pane::Sidebar);
        }
        panes.push(Pane::List);
        if self.show_detail() {
            panes.push(Pane::Detail);
        }
        panes
    }

    /// Works out [`App::areas`] from the size and the visible panes, and
    /// moves the focus off a pane that is no longer shown.
    pub(crate) fn layout(&mut self) {
        let screen = Rect::new(0, 0, self.size.0, self.size.1);
        let joined = self.options.theme.joined();
        let status_height = if joined { 2 } else { 1 };
        let [main, status] =
            Layout::vertical([Constraint::Min(0), Constraint::Length(status_height)]).areas(screen);
        let panes = self.panes();
        // In u32: 32 × the width would overflow u16 from 2048 columns.
        let detail_width =
            u16::try_from((u32::from(self.size.0) * 32 / 100).clamp(30, 52)).unwrap_or(52);
        let constraints = panes.iter().map(|pane| match pane {
            Pane::Sidebar => Constraint::Length(SIDEBAR_WIDTH),
            Pane::List => Constraint::Min(20),
            Pane::Detail => Constraint::Length(detail_width),
        });
        let mut rects = Layout::horizontal(constraints).split(main).to_vec();
        if joined {
            // The joined look shares one border column between neighbours.
            for rect in rects.iter_mut().skip(1) {
                rect.x = rect.x.saturating_sub(1);
                rect.width += 1;
            }
        }
        let mut areas = Areas {
            status,
            ..Areas::default()
        };
        for (pane, rect) in panes.iter().zip(rects) {
            match pane {
                Pane::Sidebar => areas.sidebar = Some(rect),
                Pane::List => areas.list = rect,
                Pane::Detail => areas.detail = Some(rect),
            }
        }
        self.areas = areas;
        if !panes.contains(&self.focus) {
            self.focus = Pane::List;
        }
    }

    /// How many help rows fit on screen (the box may take the full height).
    pub(crate) fn help_visible(&self) -> usize {
        usize::from(self.size.1.saturating_sub(2)).min(self.help_len)
    }

    /// How many list lines fit inside the list pane's border.
    pub(crate) fn list_height(&self) -> usize {
        usize::from(self.areas.list.height.saturating_sub(2))
    }

    /// The picker's entries: the projects or tags with open tasks whose
    /// name contains the query (ignoring case), with their counts.
    pub(crate) fn picker_items(&self) -> Vec<(View, usize)> {
        let query = self.picker_query.to_lowercase();
        let hit = |name: &str| name.to_lowercase().contains(&query);
        match self.mode {
            Mode::Picker(PickKind::Project) => self
                .overview
                .projects
                .iter()
                .filter(|(p, _)| hit(p.name.as_str()))
                .map(|(p, n)| (View::Project(p.name.clone()), *n))
                .collect(),
            Mode::Picker(PickKind::Tag) => self
                .overview
                .tags
                .iter()
                .filter(|(t, _)| hit(t.as_str()))
                .map(|(t, n)| (View::Tag(t.clone()), *n))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// The filter for the view's rows: the search, with `is:all` when `.`
    /// adds the view's done tasks and the search doesn't say `is:` itself.
    #[cfg(test)]
    pub(crate) fn filter(&self) -> String {
        self.filter_for(self.search.text().trim())
    }

    /// [`App::filter`] for `query`.
    fn filter_for(&self, query: &str) -> String {
        let has_is = query.split_whitespace().any(|word| {
            word.get(..3)
                .is_some_and(|key| key.eq_ignore_ascii_case("is:"))
        });
        if self.adds_done() && !has_is {
            format!("{query} is:all").trim_start().to_string()
        } else {
            query.to_string()
        }
    }

    /// Whether `.` adds the view's own done tasks (`is:all`). In Today it
    /// adds the ones completed today instead, from the Done view.
    fn adds_done(&self) -> bool {
        self.show_done && !matches!(self.view, View::Done | View::Today)
    }

    /// The view's rows filtered by `query` (and the Done rows `.` adds in
    /// Today), and the sidebar's counts.
    fn load(
        &self,
        service: &mut TaskService,
        query: &str,
        today_done: bool,
    ) -> Result<(Vec<Vec<ViewRow>>, Overview)> {
        let filter = self.filter_for(query);
        let mut requests = vec![(self.view.clone(), filter.as_str())];
        if today_done {
            requests.push((View::Done, query));
        }
        service.views_with_overview(&requests)
    }

    /// Reads the view's rows and the sidebar's counts again. The selection
    /// stays on the same task, or moves to the nearest row if it is gone.
    ///
    /// # Errors
    ///
    /// Database errors.
    pub(crate) fn reload(&mut self, service: &mut TaskService) -> Result<()> {
        let selected = self.selected().map(|task| task.id);
        let side_view = match self.side_items().into_iter().nth(self.side_cursor) {
            Some(SideItem::View(view, _)) => Some(view),
            _ => None,
        };
        self.data_version = service.data_version()?;
        self.today = service.today();
        // `.` adds done tasks: in Today, every one completed today (from the
        // Done view); elsewhere, the view's own done tasks (`is:all`).
        let today_done = self.show_done && self.view == View::Today;
        let adds_done = self.adds_done();
        let query = self.search.text().trim().to_string();
        let (results, overview) = match self.load(service, &query, today_done) {
            Ok(found) => {
                self.good_query = query;
                self.search_error = None;
                found
            }
            // A search that doesn't parse yet filters with the last one
            // that did, so the rows and counts still follow every change.
            Err(err @ (Error::InvalidToken { .. } | Error::MultipleTokens { .. }))
                if !query.is_empty() =>
            {
                self.search_error = Some(err.to_string());
                let good = self.good_query.clone();
                self.load(service, &good, today_done)?
            }
            Err(err) => return Err(err),
        };
        let mut results = results.into_iter();
        let mut rows = results.next().unwrap_or_default();
        if let Some(done) = results.next() {
            let (tz, today) = (&self.options.tz, self.today);
            rows.extend(done.into_iter().filter(|row| {
                !row.context
                    && row
                        .task
                        .status
                        .completed_at()
                        .is_some_and(|at| at.to_zoned_datetime(tz.clone()).date() == today)
            }));
        } else if adds_done {
            // Open rows keep the view's order; done ones follow, newest first.
            let (open, mut done): (Vec<_>, Vec<_>) =
                rows.into_iter().partition(|row| !is_added_done(row));
            done.sort_by_key(|row| std::cmp::Reverse(row.task.status.completed_at()));
            rows = open.into_iter().chain(done).collect();
        }
        self.rows = rows;
        self.overview = overview;
        self.rebuild_lines();

        self.list_cursor = selected
            .and_then(|id| {
                self.task_lines
                    .iter()
                    .position(|&(row, sub)| self.task_at(row, sub).id == id)
            })
            .unwrap_or_else(|| {
                self.list_cursor
                    .min(self.task_lines.len().saturating_sub(1))
            });
        let items = self.side_items();
        self.side_cursor = side_view
            .and_then(|view| {
                items
                    .iter()
                    .position(|item| matches!(item, SideItem::View(v, _) if *v == view))
            })
            .unwrap_or_else(|| self.side_cursor.min(items.len().saturating_sub(1)));
        if matches!(items.get(self.side_cursor), Some(SideItem::Heading(_))) {
            self.side_cursor -= 1;
        }
        // The picker's list may have shrunk.
        self.picker_cursor = self
            .picker_cursor
            .min(self.picker_items().len().saturating_sub(1));
        Ok(())
    }

    /// The sidebar: the five views, then the projects and the tags with
    /// open tasks, each section under its heading when it has any.
    pub(crate) fn side_items(&self) -> Vec<SideItem> {
        let o = &self.overview;
        let mut items = vec![
            SideItem::View(View::Today, Some(o.today)),
            SideItem::View(View::Upcoming, Some(o.upcoming)),
            SideItem::View(View::Inbox, Some(o.inbox)),
            SideItem::View(View::All, Some(o.all)),
            SideItem::View(View::Done, None),
        ];
        if !o.projects.is_empty() {
            items.push(SideItem::Heading("Projects"));
            items.extend(
                o.projects
                    .iter()
                    .map(|(p, n)| SideItem::View(View::Project(p.name.clone()), Some(*n))),
            );
        }
        if !o.tags.is_empty() {
            items.push(SideItem::Heading("Tags"));
            items.extend(
                o.tags
                    .iter()
                    .map(|(t, n)| SideItem::View(View::Tag(t.clone()), Some(*n))),
            );
        }
        items
    }

    /// Whether `o` grouping applies (not inside a project's own view).
    pub(crate) fn grouped(&self) -> bool {
        self.group && !matches!(self.view, View::Project(_))
    }

    /// Works out the task list's lines again: headings (project groups,
    /// Upcoming days, the done tasks), the gaps before them, and the tasks
    /// with their subtasks unless folded. Call it after changing the rows,
    /// the folding or the grouping.
    pub(crate) fn rebuild_lines(&mut self) {
        let grouped = self.grouped();
        let keys: Vec<(bool, String)> = self.rows.iter().map(group_key).collect();
        let mut order: Vec<usize> = (0..self.rows.len()).collect();
        let mut sizes: HashMap<&(bool, String), usize> = HashMap::new();
        if grouped {
            order.sort_by(|&a, &b| keys[a].cmp(&keys[b]));
            for key in &keys {
                *sizes.entry(key).or_insert(0) += 1;
            }
        }
        let mut lines = Vec::new();
        let mut last: Option<String> = None;
        for &i in &order {
            let row = &self.rows[i];
            let heading = if grouped {
                let size = sizes.get(&keys[i]).copied().unwrap_or(0);
                Some(match &row.task.project {
                    Some(p) => (format!("{} ({size})", p.name), HeadingKind::Project),
                    None => (format!("no project ({size})"), HeadingKind::NoProject),
                })
            } else if is_added_done(row) && self.view != View::Done {
                Some(("done".to_string(), HeadingKind::Done))
            } else if self.view == View::Upcoming {
                upcoming_date(row).map(|date| {
                    let text = date_heading(date, self.today, &self.options.date_format);
                    (text, HeadingKind::Date)
                })
            } else {
                None
            };
            if let Some((text, kind)) = heading
                && last.as_ref() != Some(&text)
            {
                if !lines.is_empty() {
                    lines.push(ListLine::Blank);
                }
                last = Some(text.clone());
                lines.push(ListLine::Heading(text, kind));
            }
            lines.push(ListLine::Task { row: i, sub: None });
            if !self.folded.contains(&row.task.id) {
                lines.extend((0..row.subtasks.len()).map(|j| ListLine::Task {
                    row: i,
                    sub: Some(j),
                }));
            }
        }
        self.task_lines = lines
            .iter()
            .filter_map(|line| match line {
                ListLine::Task { row, sub } => Some((*row, *sub)),
                _ => None,
            })
            .collect();
        self.lines = lines;
    }

    /// The task list's lines (see [`App::rebuild_lines`]).
    pub(crate) fn lines(&self) -> &[ListLine] {
        &self.lines
    }

    /// The task lines in order, as `(row, subtask)`.
    pub(crate) fn task_lines(&self) -> &[(usize, Option<usize>)] {
        &self.task_lines
    }

    pub(crate) fn task_line_count(&self) -> usize {
        self.task_lines.len()
    }

    /// The task a line shows.
    pub(crate) fn task_at(&self, row: usize, sub: Option<usize>) -> &Task {
        let row = &self.rows[row];
        sub.map_or(&row.task, |j| &row.subtasks[j])
    }

    /// The task under the cursor.
    pub(crate) fn selected(&self) -> Option<&Task> {
        let (row, sub) = *self.task_lines.get(self.list_cursor)?;
        let row = self.rows.get(row)?;
        sub.map_or(Some(&row.task), |j| row.subtasks.get(j))
    }

    /// For the list's title: the open tasks matching the view (as the CLI
    /// summary counts them; in Done, the done ones), and the done rows `.`
    /// added.
    pub(crate) fn counts(&self) -> (usize, usize) {
        if self.view == View::Done || !self.show_done {
            return (matched_count(&self.rows), 0);
        }
        let open = self
            .rows
            .iter()
            .map(|row| {
                let own = usize::from(!row.context && !row.task.status.is_done());
                let subs = row
                    .subtasks
                    .iter()
                    .zip(&row.subtask_matched)
                    .filter(|(sub, matched)| **matched && !sub.status.is_done())
                    .count();
                own + subs
            })
            .sum();
        let done = self.rows.iter().filter(|row| is_added_done(row)).count();
        (open, done)
    }
}

/// A done task listed as a row of its own (not a context row).
fn is_added_done(row: &ViewRow) -> bool {
    !row.context && row.task.status.is_done()
}

/// Project groups sort by name ignoring case; tasks without one go last.
fn group_key(row: &ViewRow) -> (bool, String) {
    match &row.task.project {
        Some(p) => (false, p.name.as_str().to_lowercase()),
        None => (true, String::new()),
    }
}

/// Fixtures shared by the TUI's test modules.
#[cfg(test)]
pub(crate) mod fixture {
    use super::*;
    use crate::model::{ShortId, Status};
    use crate::service::test_support::*;

    pub(crate) fn options() -> Options {
        let look = Look {
            colored: true,
            truecolor: true,
        };
        Options::new(&Config::default(), look, TimeZone::UTC)
    }

    pub(crate) fn ids(list: &[u64]) -> Vec<ShortId> {
        list.iter().map(|&n| ShortId::new(n).unwrap()).collect()
    }

    /// Today is Fri 2026-10-09 (UTC).
    /// 1 overdue @work +backend p:h; 2 today @work with 3 (done) and 4 (Oct
    /// 15) under it; 5 inbox; 6 done today; 7 @home Oct 12; 8 @travel +trip
    /// Oct 11; 9 done yesterday, due Oct 01.
    pub(crate) fn fixture(s: &mut TaskService) {
        add(s, "Fix login bug @work +backend p:h due:2026-10-04");
        add(s, "Write tests @work due:today");
        add_under(s, "unit", 2).unwrap();
        add_under(s, "integration due:2026-10-15", 2).unwrap();
        add(s, "Buy milk");
        add(s, "Call the bank");
        add(s, "Pay rent @home due:2026-10-12");
        add(s, "Trip @travel +trip due:2026-10-11");
        add(s, "Old chore due:2026-10-01");
        s.complete(&ids(&[3, 6, 9]), false).unwrap();
        let mut old = by_short_id(s, 9).unwrap();
        old.status = Status::Done {
            completed_at: ts("2026-10-08T10:00:00Z"),
        };
        save(s, &old);
    }

    pub(crate) fn app(s: &mut TaskService) -> App {
        App::new(s, options(), (120, 30)).unwrap()
    }

    /// The short IDs of the task lines, in order.
    pub(crate) fn task_ids(app: &App) -> Vec<u64> {
        app.lines()
            .iter()
            .filter_map(|line| match line {
                ListLine::Task { row, sub } => {
                    let row = &app.rows[*row];
                    let task = sub.map_or(&row.task, |j| &row.subtasks[j]);
                    Some(task.short_id.get())
                }
                _ => None,
            })
            .collect()
    }

    pub(crate) fn headings(app: &App) -> Vec<String> {
        app.lines()
            .iter()
            .filter_map(|line| match line {
                ListLine::Heading(text, _) => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn open(app: &mut App, s: &mut TaskService, view: View) {
        app.view = view;
        app.list_cursor = 0;
        app.reload(s).unwrap();
    }

    pub(crate) fn select(app: &mut App, id: u64) {
        app.list_cursor = task_ids(app).iter().position(|&n| n == id).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::fixture::*;
    use super::*;
    use crate::model::Status;
    use crate::service::test_support::*;

    #[test]
    fn new_app_starts_with_empty_input_and_search() {
        let (_tmp, mut s) = service();
        let app = app(&mut s);
        assert_eq!(app.input, Input::default());
        assert_eq!(app.input_error, None);
        assert_eq!(app.search, Input::default());
        assert_eq!(app.search_error, None);
        assert_eq!(app.message, None);
    }

    #[test]
    fn errors_become_error_messages() {
        let err = crate::Error::NotAllowed {
            reason: "task 2 is a subtask".to_string(),
            hint: Some("its project follows its parent; use --no-parent first"),
        };
        let message = Message::error(&err);
        assert!(message.error);
        assert_eq!(message.text, "task 2 is a subtask");
        let message = Message::info("cancelled");
        assert!(!message.error);
        assert_eq!(message.text, "cancelled");
    }

    #[test]
    fn new_opens_today_with_focus_on_the_list() {
        let (_tmp, mut s) = service();
        fixture(&mut s);
        let app = app(&mut s);
        assert_eq!(app.view, View::Today);
        assert_eq!(app.focus, Pane::List);
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.list_cursor, 0);
        assert_eq!(task_ids(&app), [1, 2, 3, 4]);
        assert_eq!(app.selected().unwrap().short_id.get(), 1);
    }

    #[test]
    fn side_items_list_views_projects_and_tags() {
        let (_tmp, mut s) = service();
        fixture(&mut s);
        let app = app(&mut s);
        let o = s.overview().unwrap();
        let project = |n: &str| View::Project(crate::model::ProjectName::new(n).unwrap());
        let tag = |n: &str| View::Tag(crate::model::TagName::new(n).unwrap());
        let expected = vec![
            SideItem::View(View::Today, Some(o.today)),
            SideItem::View(View::Upcoming, Some(o.upcoming)),
            SideItem::View(View::Inbox, Some(o.inbox)),
            SideItem::View(View::All, Some(o.all)),
            SideItem::View(View::Done, None),
            SideItem::Heading("Projects"),
            SideItem::View(project("home"), Some(1)),
            SideItem::View(project("travel"), Some(1)),
            // 1, 2 and 2's open subtask 4.
            SideItem::View(project("work"), Some(3)),
            SideItem::Heading("Tags"),
            SideItem::View(tag("backend"), Some(1)),
            SideItem::View(tag("trip"), Some(1)),
        ];
        assert_eq!(app.side_items(), expected);
    }

    #[test]
    fn a_very_wide_terminal_lays_out() {
        let (_tmp, mut s) = service();
        let app = App::new(&mut s, options(), (3000, 50)).unwrap();
        assert_eq!(app.areas.detail.unwrap().width, 52);
    }

    #[test]
    fn side_items_skip_empty_sections() {
        let (_tmp, mut s) = service();
        let app = app(&mut s);
        assert_eq!(app.side_items().len(), 5);
        assert_eq!(app.task_line_count(), 0);
        assert!(app.selected().is_none());
    }

    #[test]
    fn show_done_adds_done_rows_after_open_ones_under_a_heading() {
        let (_tmp, mut s) = service();
        fixture(&mut s);
        let mut app = app(&mut s);
        app.show_done = true;
        open(&mut app, &mut s, View::Inbox);
        assert_eq!(task_ids(&app), [5, 6, 9]);
        assert_eq!(headings(&app), ["done"]);
        let lines = app.lines();
        assert!(matches!(lines[1], ListLine::Blank));
        assert_eq!(app.counts(), (1, 2));
    }

    #[test]
    fn show_done_in_today_adds_every_task_completed_today() {
        let (_tmp, mut s) = service();
        fixture(&mut s);
        let mut app = app(&mut s);
        app.show_done = true;
        app.reload(&mut s).unwrap();
        // 6 was completed today (it has no due date); 9 was completed
        // yesterday.
        assert_eq!(task_ids(&app), [1, 2, 3, 4, 6]);
        assert_eq!(headings(&app), ["done"]);
        let mut due_done = by_short_id(&mut s, 9).unwrap();
        due_done.status = Status::Done {
            completed_at: ts("2026-10-09T08:00:00Z"),
        };
        save(&mut s, &due_done);
        app.reload(&mut s).unwrap();
        // Newest first: 6 at 10:00, 9 at 08:00.
        assert_eq!(task_ids(&app), [1, 2, 3, 4, 6, 9]);
        assert_eq!(app.counts(), (2, 2));
    }

    #[test]
    fn show_done_in_today_skips_parents_of_old_done_subtasks() {
        let (_tmp, mut s) = service();
        fixture(&mut s);
        add(&mut s, "Side project");
        add_under(&mut s, "old part due:2026-10-01", 10).unwrap();
        s.complete(&ids(&[11]), false).unwrap();
        let mut old = by_short_id(&mut s, 11).unwrap();
        old.status = Status::Done {
            completed_at: ts("2026-10-05T10:00:00Z"),
        };
        save(&mut s, &old);
        let mut app = app(&mut s);
        app.show_done = true;
        app.reload(&mut s).unwrap();
        assert_eq!(task_ids(&app), [1, 2, 3, 4, 6]);
    }

    #[test]
    fn grouped_rows_have_project_headings_no_project_last() {
        let (_tmp, mut s) = service();
        fixture(&mut s);
        let mut app = app(&mut s);
        app.group = true;
        open(&mut app, &mut s, View::All);
        assert_eq!(
            headings(&app),
            ["home (1)", "travel (1)", "work (2)", "no project (1)"]
        );
        assert_eq!(task_ids(&app), [7, 8, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn grouping_is_off_inside_a_project() {
        let (_tmp, mut s) = service();
        fixture(&mut s);
        let mut app = app(&mut s);
        app.group = true;
        open(
            &mut app,
            &mut s,
            View::Project(crate::model::ProjectName::new("work").unwrap()),
        );
        assert!(!app.grouped());
        assert_eq!(headings(&app), Vec::<String>::new());
    }

    #[test]
    fn upcoming_has_date_headings() {
        let (_tmp, mut s) = service();
        fixture(&mut s);
        let mut app = app(&mut s);
        open(&mut app, &mut s, View::Upcoming);
        assert_eq!(headings(&app), ["Sun Oct 11", "Mon Oct 12", "Thu Oct 15"]);
        assert_eq!(task_ids(&app), [8, 7, 2, 4]);
    }

    #[test]
    fn folded_parent_hides_its_subtasks() {
        let (_tmp, mut s) = service();
        fixture(&mut s);
        let mut app = app(&mut s);
        let parent = by_short_id(&mut s, 2).unwrap();
        app.folded.insert(parent.id);
        app.rebuild_lines();
        assert_eq!(task_ids(&app), [1, 2]);
    }

    #[test]
    fn reload_keeps_the_selected_task() {
        let (_tmp, mut s) = service();
        fixture(&mut s);
        let mut app = app(&mut s);
        open(&mut app, &mut s, View::All);
        select(&mut app, 5);
        add(&mut s, "Urgent thing p:h due:today");
        app.reload(&mut s).unwrap();
        assert_eq!(app.selected().unwrap().short_id.get(), 5);
    }

    #[test]
    fn selection_moves_to_nearest_row_when_the_task_vanishes() {
        let (_tmp, mut s) = service();
        fixture(&mut s);
        let mut app = app(&mut s);
        open(&mut app, &mut s, View::All);
        assert_eq!(task_ids(&app), [1, 2, 3, 4, 8, 7, 5]);
        select(&mut app, 5);
        s.complete(&ids(&[5]), false).unwrap();
        app.reload(&mut s).unwrap();
        assert_eq!(app.list_cursor, app.task_line_count() - 1);
        assert_eq!(app.selected().unwrap().short_id.get(), 7);
    }

    #[test]
    fn counts_match_the_cli_summary() {
        let (_tmp, mut s) = service();
        fixture(&mut s);
        let app = app(&mut s);
        assert_eq!(app.counts(), (crate::service::matched_count(&app.rows), 0));
        assert_eq!(app.counts().0, 2);
    }

    // ---- layout settings (TUI PR 3) --------------------------------------

    fn sized(s: &mut TaskService, width: u16, change: impl FnOnce(&mut Options)) -> App {
        let mut options = options();
        change(&mut options);
        App::new(s, options, (width, 30)).unwrap()
    }

    #[test]
    fn sidebar_setting_hides_it() {
        let (_tmp, mut s) = service();
        let app = sized(&mut s, 120, |o| o.sidebar = false);
        assert!(!app.show_sidebar());
        assert_eq!(app.areas.sidebar, None);
        assert!(sized(&mut s, 120, |_| {}).show_sidebar());
        // Still hidden when narrow, whatever the setting.
        assert!(!sized(&mut s, 50, |_| {}).show_sidebar());
    }

    #[test]
    fn detail_pane_settings() {
        let (_tmp, mut s) = service();
        let always = sized(&mut s, 80, |o| o.detail_pane = DetailPane::Always);
        assert!(always.show_detail());
        assert!(always.areas.detail.is_some());
        let never = sized(&mut s, 200, |o| o.detail_pane = DetailPane::Never);
        assert!(!never.show_detail());
        let min_90 = |o: &mut Options| o.auto_detail_min_width = 90;
        assert!(sized(&mut s, 100, min_90).show_detail());
        assert!(!sized(&mut s, 80, min_90).show_detail());
        assert!(!sized(&mut s, 100, |_| {}).show_detail());
    }

    #[test]
    fn bracket_keys_still_toggle() {
        use crate::tui::action::Action;
        use crate::tui::update::update;
        let (_tmp, mut s) = service();
        let mut app = sized(&mut s, 200, |o| {
            o.detail_pane = DetailPane::Never;
            o.sidebar = false;
        });
        update(&mut app, Action::ToggleDetail, &mut s).unwrap();
        update(&mut app, Action::ToggleSidebar, &mut s).unwrap();
        assert!(app.show_detail() && app.show_sidebar());
    }

    #[test]
    fn options_follow_the_config() {
        let config = Config::parse(
            "[ui]\nsidebar = false\ndetail_pane = \"always\"\nauto_detail_min_width = 90\n\
             confirm_delete = \"never\"",
        )
        .unwrap();
        let look = Look {
            colored: true,
            truecolor: true,
        };
        let options = Options::new(&config, look, TimeZone::UTC);
        assert!(!options.sidebar);
        assert_eq!(options.detail_pane, DetailPane::Always);
        assert_eq!(options.auto_detail_min_width, 90);
        assert_eq!(options.confirm_delete, ConfirmDelete::Never);
    }
}
