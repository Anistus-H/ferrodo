//! The task list: headings, tasks and their subtasks, with the project,
//! tags and due date in columns on the right.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};

use super::{bold, fill};
use crate::cli::format;
use crate::cli::style::Role;
use crate::model::{Priority, Task};
use crate::service::View;
use crate::tui::app::{App, HeadingKind, ListLine};
use crate::tui::theme::Theme;

/// The narrowest a title may get before tags, then the project, are left
/// out of the rows.
const MIN_TITLE: usize = 16;
/// The widest the project and tags columns get.
const MAX_PROJECT: usize = 14;
const MAX_TAGS: usize = 24;

/// The widths of the right-hand columns (0 = not shown).
struct Cols {
    project: usize,
    tags: usize,
    due: usize,
}

pub(super) fn render(app: &App, frame: &mut Frame, area: Rect, block: Block, focused: bool) {
    let theme = &app.options.theme;
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if app.rows.is_empty() {
        let text = if app.search.text().trim().is_empty() {
            " no tasks here"
        } else {
            " no tasks match the search"
        };
        let empty = Span::styled(text, theme.muted());
        frame.render_widget(Paragraph::new(empty), inner);
        return;
    }
    let width = usize::from(inner.width);
    let lines = app.lines();
    let cols = columns(app, width);
    let cursor = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| matches!(line, ListLine::Task { .. }))
        .nth(app.list_cursor)
        .map(|(i, _)| i);
    let shown: Vec<Line> = lines
        .iter()
        .enumerate()
        .skip(app.list_offset)
        .take(usize::from(inner.height))
        .map(|(i, line)| match line {
            ListLine::Blank => Line::raw(""),
            ListLine::Heading(text, kind) => heading(theme, text, *kind),
            ListLine::Task { row, sub } => {
                let selected = cursor == Some(i);
                let line = task_line(app, *row, *sub, &cols, width, selected, focused);
                match (selected, focused, theme.modern) {
                    (true, true, _) => line.style(theme.selection()),
                    (true, false, false) => line.style(bold()),
                    _ => line,
                }
            }
        })
        .collect();
    frame.render_widget(Paragraph::new(shown), inner);
}

fn heading(theme: &Theme, text: &str, kind: HeadingKind) -> Line<'static> {
    let style = match kind {
        HeadingKind::Date => bold(),
        HeadingKind::Project => theme.role(Role::Project).add_modifier(Modifier::BOLD),
        HeadingKind::NoProject | HeadingKind::Done => theme.muted().add_modifier(Modifier::BOLD),
    };
    Line::from(Span::styled(format!(" {text}"), style))
}

/// The column widths for this list, leaving out tags and then the
/// project when the title would get narrower than [`MIN_TITLE`].
fn columns(app: &App, width: usize) -> Cols {
    let tasks = app.task_lines();
    let due = tasks
        .iter()
        .map(|&(row, sub)| format::width(&right_label(app, row, sub).0))
        .max()
        .unwrap_or(0);
    let mut project = if matches!(app.view, View::Project(_)) || app.grouped() {
        0
    } else {
        tasks
            .iter()
            .filter(|(_, sub)| sub.is_none())
            .filter_map(|&(row, _)| app.rows[row].task.project.as_ref())
            .map(|p| format::width(p.name.as_str()))
            .max()
            .unwrap_or(0)
            .min(MAX_PROJECT)
    };
    let mut tags = if app.show_tags {
        tasks
            .iter()
            .map(|&(row, sub)| format::width(&tags_text(app, app.task_at(row, sub))))
            .max()
            .unwrap_or(0)
            .min(MAX_TAGS)
    } else {
        0
    };
    // Marker, priority, space, tree, checkbox, and a short progress.
    let prefix = if app.options.theme.modern { 7 } else { 11 } + 6;
    let gap = |w: usize| if w > 0 { w + 2 } else { 0 };
    let room = |p: usize, t: usize| width.saturating_sub(prefix + due + gap(p) + gap(t));
    if tags > 0 && room(project, tags) < MIN_TITLE {
        tags = 0;
    }
    if project > 0 && room(project, tags) < MIN_TITLE {
        project = 0;
    }
    Cols { project, tags, due }
}

/// A task's tags as `+a +b`, leaving out the tag whose view is open.
fn tags_text(app: &App, task: &Task) -> String {
    task.tags
        .iter()
        .filter(|tag| app.view != View::Tag((*tag).clone()))
        .map(|tag| format!("+{}", tag.as_str()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The right-most column: the due date (coloured), or the completion date
/// for done rows. Empty for done subtasks, and for Upcoming's rows, whose
/// heading says the day.
fn right_label(app: &App, row: usize, sub: Option<usize>) -> (String, Style) {
    let theme = &app.options.theme;
    let task = app.task_at(row, sub);
    let (today, date_format) = (app.today, app.options.date_format.as_str());
    let done = task.status.is_done();
    if app.view == View::Done || (done && sub.is_none()) {
        let at = task.status.completed_at();
        let text = at.map(|at| {
            let date = at.to_zoned_datetime(app.options.tz.clone()).date();
            format::done_on(date, today, date_format)
        });
        return (text.unwrap_or_default(), theme.muted());
    }
    if done || (app.view == View::Upcoming && !app.grouped() && sub.is_none()) {
        return (String::new(), Style::new());
    }
    match task.schedule.due() {
        Some(due) => {
            let (text, role) = format::due(due, today, date_format);
            let context = sub.is_none() && app.rows[row].context;
            (
                text,
                if context {
                    theme.muted()
                } else {
                    theme.role(role)
                },
            )
        }
        None => (String::new(), Style::new()),
    }
}

/// `●` / `!!!` and its role.
fn priority_mark(theme: &Theme, priority: Option<Priority>) -> (&'static str, Role) {
    match (priority, theme.modern) {
        (Some(Priority::High), true) => ("●", Role::PriorityHigh),
        (Some(Priority::Med), true) => ("●", Role::PriorityMed),
        (Some(Priority::Low), true) => ("●", Role::PriorityLow),
        (None, true) => (" ", Role::Plain),
        (Some(Priority::High), false) => ("!!!", Role::PriorityHigh),
        (Some(Priority::Med), false) => (" !!", Role::PriorityMed),
        (Some(Priority::Low), false) => ("  !", Role::PriorityLow),
        (None, false) => ("   ", Role::Plain),
    }
}

/// `text` left-aligned in `width` columns.
fn pad_right(text: &str, width: usize) -> String {
    let text = format::cut(text, width);
    let pad = width.saturating_sub(format::width(&text));
    format!("{text}{}", " ".repeat(pad))
}

/// One task row: marker, priority, tree, checkbox, title and extras, then
/// the columns.
fn task_line(
    app: &App,
    row: usize,
    sub: Option<usize>,
    cols: &Cols,
    width: usize,
    selected: bool,
    focused: bool,
) -> Line<'static> {
    let theme = &app.options.theme;
    let parent = &app.rows[row];
    let task = app.task_at(row, sub);
    let done = task.status.is_done();
    let context = sub.is_none() && parent.context;
    let faded = context || done;
    let base = if faded { theme.muted() } else { Style::new() };

    let mut left = vec![if theme.modern && selected {
        let style = if focused {
            theme.accent_style()
        } else {
            theme.muted()
        };
        Span::styled("▌", style)
    } else {
        Span::raw(" ")
    }];
    let (mark, role) = priority_mark(theme, task.priority);
    left.push(Span::styled(
        mark,
        if faded {
            theme.muted()
        } else {
            theme.role(role)
        },
    ));
    left.push(Span::raw(" "));
    if let Some(j) = sub {
        let branch = if j + 1 == parent.subtasks.len() {
            "└ "
        } else {
            "├ "
        };
        left.push(Span::styled(branch, theme.muted()));
    }
    left.push(match (theme.modern, done) {
        (true, true) => Span::styled(
            "✓ ",
            if context {
                theme.muted()
            } else {
                theme.role(Role::Success)
            },
        ),
        (true, false) => Span::styled("○ ", base),
        (false, true) => Span::styled("[x] ", base),
        (false, false) => Span::styled("[ ] ", base),
    });

    let extra = extras(app, row, sub);

    let right = columns_part(app, row, sub, cols, faded);
    let used: usize = left.iter().map(Span::width).sum();
    let right_width: usize = right.iter().map(Span::width).sum();
    let extra_width = format::width(&extra);
    let room = width.saturating_sub(used + extra_width + right_width + 1);
    let title = format::cut(task.title.as_str(), room);
    let title_style = if done {
        theme.role(Role::DoneTitle)
    } else {
        base
    };
    let pad = width.saturating_sub(used + format::width(&title) + extra_width + right_width);
    left.push(Span::styled(title, title_style));
    left.push(Span::styled(extra, theme.muted()));
    left.push(Span::raw(" ".repeat(pad)));
    left.extend(right);
    fill(left, width)
}

/// ` 1/2 ▸ ↻`: subtask progress (and folded), and repeating.
fn extras(app: &App, row: usize, sub: Option<usize>) -> String {
    let parent = &app.rows[row];
    let task = app.task_at(row, sub);
    let mut extra = String::new();
    if sub.is_none() && parent.subtask_counts.1 > 0 {
        let (d, t) = parent.subtask_counts;
        extra = format!(" {d}/{t}");
        if app.folded.contains(&task.id) {
            extra.push_str(" ▸");
        }
    }
    if task.schedule.recurrence().is_some() {
        extra.push_str(" ↻");
    }
    extra
}

/// The right-hand columns of a row: project, tags, then the date.
fn columns_part(
    app: &App,
    row: usize,
    sub: Option<usize>,
    cols: &Cols,
    faded: bool,
) -> Vec<Span<'static>> {
    let theme = &app.options.theme;
    let task = app.task_at(row, sub);
    let mut right = Vec::new();
    if cols.project > 0 {
        let name = match (&task.project, sub) {
            (Some(p), None) => p.name.as_str().to_string(),
            _ => String::new(),
        };
        let style = if faded {
            theme.muted()
        } else {
            theme.role(Role::Project)
        };
        right.push(Span::styled(pad_right(&name, cols.project), style));
        if cols.tags > 0 || cols.due > 0 {
            right.push(Span::raw("  "));
        }
    }
    if cols.tags > 0 {
        let style = if faded {
            theme.muted()
        } else {
            theme.role(Role::Tag)
        };
        right.push(Span::styled(
            pad_right(&tags_text(app, task), cols.tags),
            style,
        ));
        if cols.due > 0 {
            right.push(Span::raw("  "));
        }
    }
    let (due, due_style) = right_label(app, row, sub);
    let due_pad = cols.due.saturating_sub(format::width(&due));
    right.push(Span::raw(" ".repeat(due_pad)));
    right.push(Span::styled(due, due_style));
    right.push(Span::raw(" "));

    right
}
