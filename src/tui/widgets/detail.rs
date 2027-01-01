//! The detail pane: every field of the selected task, then its notes.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Padding, Paragraph, Wrap};

use super::bold;
use crate::cli::format;
use crate::cli::output::{due_in_detail, escape_controls, repeat_words};
use crate::cli::style::Role;
use crate::model::Priority;
use crate::tui::app::App;
use crate::tui::theme::Theme;

pub(super) fn render(app: &App, frame: &mut Frame, area: Rect, block: Block) {
    let paragraph = Paragraph::new(lines(app))
        .block(block.padding(Padding::horizontal(1)))
        .wrap(Wrap { trim: false })
        .scroll((app.detail_scroll, 0));
    frame.render_widget(paragraph, area);
}

/// How far the detail can scroll: its wrapped lines past what the pane
/// shows (0 when it is hidden or everything fits).
pub(crate) fn max_scroll(app: &App) -> u16 {
    let Some(area) = app.areas.detail else {
        return 0;
    };
    // Borders, and a column of padding on each side.
    let width = area.width.saturating_sub(4);
    if width == 0 {
        return 0;
    }
    let count = Paragraph::new(lines(app))
        .wrap(Wrap { trim: false })
        .line_count(width);
    u16::try_from(count)
        .unwrap_or(u16::MAX)
        .saturating_sub(area.height.saturating_sub(2))
}

/// Every field of the selected task, then its notes; nothing when no task
/// is selected.
fn lines(app: &App) -> Vec<Line<'static>> {
    let Some(&(row, sub)) = app.task_lines().get(app.list_cursor) else {
        return Vec::new();
    };
    let theme = &app.options.theme;
    let parent = &app.rows[row];
    let task = app.task_at(row, sub);
    let (today, date_format) = (app.today, app.options.date_format.as_str());
    let done = task.status.is_done();
    let field = |name: &str, value: String, style: Style| {
        Line::from(vec![
            Span::styled(format!("{name:<10}"), theme.role(Role::Label)),
            Span::styled(value, style),
        ])
    };

    let mut lines = vec![
        Line::from(Span::styled(task.title.as_str().to_string(), bold())),
        Line::raw(""),
        field("ID", task.short_id.to_string(), Style::new()),
    ];
    if sub.is_some() {
        let text = format!("{} ({})", parent.task.title.as_str(), parent.task.short_id);
        lines.push(field("Subtask of", text, Style::new()));
    }
    if let Some(p) = &task.project {
        lines.push(field(
            "Project",
            p.name.as_str().to_string(),
            theme.role(Role::Project),
        ));
    }
    if !task.tags.is_empty() {
        let tags: Vec<String> = task
            .tags
            .iter()
            .map(|t| format!("+{}", t.as_str()))
            .collect();
        lines.push(field("Tags", tags.join(" "), theme.role(Role::Tag)));
    }
    if let Some(due) = task.schedule.due() {
        let style = match (done, due.cmp(&today)) {
            (false, std::cmp::Ordering::Less) => theme.role(Role::Overdue),
            (false, std::cmp::Ordering::Equal) => theme.role(Role::DueToday),
            _ => Style::new(),
        };
        lines.push(field(
            "Due",
            due_in_detail(due, today, done, date_format),
            style,
        ));
    }
    if let Some(priority) = task.priority {
        let role = match priority {
            Priority::High => Role::PriorityHigh,
            Priority::Med => Role::PriorityMed,
            Priority::Low => Role::PriorityLow,
        };
        lines.push(field(
            "Priority",
            priority.name().to_string(),
            theme.role(role),
        ));
    }
    if let Some(recurrence) = task.schedule.recurrence() {
        lines.push(field(
            "Repeats",
            repeat_words(recurrence.rule),
            Style::new(),
        ));
    }
    if let Some(at) = task.status.completed_at() {
        let date = at.to_zoned_datetime(app.options.tz.clone()).date();
        lines.push(field(
            "Done",
            format::done_on(date, today, date_format),
            Style::new(),
        ));
    }
    if sub.is_none() && parent.subtask_counts.1 > 0 {
        let (d, t) = parent.subtask_counts;
        lines.push(field("Subtasks", format!("{d} of {t} done"), Style::new()));
    }
    lines.extend(notes(theme, task.notes.as_deref()));
    lines
}

/// A blank line, `Notes`, then the notes (escaped, tabs as spaces), or a
/// hint when there are none.
fn notes(theme: &Theme, notes: Option<&str>) -> Vec<Line<'static>> {
    let mut lines = vec![
        Line::raw(""),
        Line::from(Span::styled("Notes", theme.role(Role::Label))),
    ];
    match notes {
        Some(notes) if !notes.trim().is_empty() => {
            // Tabs would move the terminal's cursor; other controls are
            // escaped as `fdo show` does.
            lines.extend(
                notes
                    .lines()
                    .map(|line| Line::raw(escape_controls(&line.replace('\t', "    ")))),
            );
        }
        _ => lines.push(Line::from(Span::styled(
            "none · n to write some",
            theme.muted(),
        ))),
    }
    lines
}
