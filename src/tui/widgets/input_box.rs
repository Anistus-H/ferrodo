//! The add / edit box: full width, just above the status bar, with the
//! reason under the text when the line was refused.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::popup;
use crate::cli::format;
use crate::cli::style::Role;
use crate::tui::app::{App, InputKind};

pub(super) fn render(app: &App, kind: InputKind, frame: &mut Frame, screen: Rect) {
    let theme = &app.options.theme;
    let height = if app.input_error.is_some() { 4 } else { 3 };
    let status = app.areas.status;
    let area = Rect {
        x: screen.x,
        y: status.y.saturating_sub(height).max(screen.y),
        width: screen.width,
        height: height.min(status.y.saturating_sub(screen.y)),
    };
    let room = usize::from(screen.width).saturating_sub(12);
    let title = match kind {
        InputKind::Add => "Add task".to_string(),
        InputKind::AddSubtask(parent) => {
            match app.rows.iter().find(|r| r.task.short_id == parent) {
                Some(row) => {
                    let title = format::cut(row.task.title.as_str(), room.saturating_sub(20));
                    format!("Add a subtask to \"{title}\"")
                }
                None => format!("Add a subtask to {parent}"),
            }
        }
        InputKind::Edit(id) => format!("Edit {id}"),
    };
    let block = popup(theme, frame, area, &title, "enter save · esc cancel");
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.height == 0 || inner.width < 2 {
        return;
    }
    let width = usize::from(inner.width);
    // A space before the text; the cursor needs a column of its own.
    let (text, column) = app.input.view(width - 1);
    let mut lines = vec![Line::raw(format!(" {text}"))];
    if let Some(error) = &app.input_error {
        let error = format::cut(error, width.saturating_sub(8));
        lines.push(Line::from(vec![
            Span::styled(" error: ", theme.role(Role::ErrorLabel)),
            Span::raw(error),
        ]));
    }
    frame.render_widget(Paragraph::new(lines), inner);
    frame.set_cursor_position((inner.x + 1 + column, inner.y));
}
