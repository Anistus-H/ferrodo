//! The confirmation before deleting a task with subtasks or completing one
//! with open subtasks: `y` or `enter` yes, `n` or `esc` no.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Padding, Paragraph, Wrap};

use super::{bold, centered, popup};
use crate::tui::app::{App, ConfirmKind};

pub(super) fn render(app: &App, kind: ConfirmKind, frame: &mut Frame, screen: Rect) {
    let theme = &app.options.theme;
    let id = match kind {
        ConfirmKind::Delete(id) | ConfirmKind::CompleteParent(id) => id,
    };
    let row = app.rows.iter().find(|row| row.task.short_id == id);
    // A subtask (with `confirm_delete = "always"`) is found under its parent.
    let task = row.map(|row| &row.task).or_else(|| {
        app.rows
            .iter()
            .flat_map(|row| &row.subtasks)
            .find(|task| task.short_id == id)
    });
    let title = task.map_or_else(
        || format!("task {id}"),
        |task| format!("\"{}\"", task.title),
    );
    let (done, total) = row.map_or((0, 0), |row| row.subtask_counts);
    let subtasks = |n: usize| if n == 1 { "subtask" } else { "subtasks" };
    let (heading, question) = match kind {
        ConfirmKind::Delete(_) if total == 0 => ("Delete", format!("Delete {title}?")),
        ConfirmKind::Delete(_) => (
            "Delete",
            format!("Delete {title} and its {total} {}?", subtasks(total)),
        ),
        ConfirmKind::CompleteParent(_) => {
            let open = total - done;
            (
                "Complete",
                format!("Complete {title} and its {open} open {}?", subtasks(open)),
            )
        }
    };
    let area = centered(screen, 56, 8);
    let block = popup(theme, frame, area, heading, "").padding(Padding::horizontal(1));
    let text = vec![
        Line::raw(""),
        Line::raw(question),
        Line::raw(""),
        Line::from(vec![
            Span::styled("y", bold()),
            Span::styled(" yes   ", theme.muted()),
            Span::styled("n", bold()),
            Span::styled(" no", theme.muted()),
        ]),
    ];
    frame.render_widget(
        Paragraph::new(text).block(block).wrap(Wrap { trim: false }),
        area,
    );
}
