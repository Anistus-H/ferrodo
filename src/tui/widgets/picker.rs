//! The `@` / `+` picker: type to narrow the projects or tags, `enter` to
//! open one.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::{centered, fill, popup};
use crate::cli::format;
use crate::cli::style::Role;
use crate::service::View;
use crate::tui::app::{App, PickKind};
use crate::tui::input::Input;

/// The most entries shown at once; the list scrolls past that.
const MAX_SHOWN: usize = 10;

pub(super) fn render(app: &App, kind: PickKind, frame: &mut Frame, screen: Rect) {
    let theme = &app.options.theme;
    let items = app.picker_items();
    let (title, sigil, role, none) = match kind {
        PickKind::Project => ("Go to project", "@", Role::Project, "no project matches"),
        PickKind::Tag => ("Go to tag", "+", Role::Tag, "no tag matches"),
    };
    let shown = items.len().clamp(1, MAX_SHOWN);
    let height = u16::try_from(shown + 4).unwrap_or(u16::MAX);
    let area = centered(screen, 40, height);
    let block = popup(theme, frame, area, title, "enter open · esc cancel");
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.height < 3 {
        return;
    }
    let width = usize::from(inner.width);

    // A query longer than the box shows its end, where the typing is.
    let (shown_query, typed) = Input::new(&app.picker_query).view(width.saturating_sub(2));
    let query = Line::from(vec![
        Span::raw(" "),
        Span::styled(sigil, theme.role(role)),
        Span::raw(shown_query),
    ]);
    frame.render_widget(Paragraph::new(query), Rect { height: 1, ..inner });
    frame.set_cursor_position((inner.x + 2 + typed, inner.y));

    let list = Rect {
        y: inner.y + 2,
        height: inner.height - 2,
        ..inner
    };
    if items.is_empty() {
        frame.render_widget(
            Paragraph::new(Span::styled(format!(" {none}"), theme.muted())),
            list,
        );
        return;
    }
    // On a short terminal the box is cut, so scroll by the rows really shown.
    let visible = shown.min(usize::from(list.height)).max(1);
    let offset = (app.picker_cursor + 1).saturating_sub(visible);
    let lines: Vec<Line> = items
        .iter()
        .enumerate()
        .skip(offset)
        .take(visible)
        .map(|(i, (view, count))| {
            let label = match view {
                View::Project(p) => p.as_str().to_string(),
                View::Tag(t) => format!("+{}", t.as_str()),
                _ => String::new(),
            };
            let count = count.to_string();
            let label = format::cut(&label, width.saturating_sub(count.len() + 3));
            let pad = width.saturating_sub(1 + format::width(&label) + count.len() + 1);
            let line = fill(
                vec![
                    Span::raw(" "),
                    Span::styled(label, theme.role(role)),
                    Span::raw(" ".repeat(pad)),
                    Span::styled(count, theme.muted()),
                ],
                width,
            );
            if i == app.picker_cursor {
                line.style(theme.selection())
            } else {
                line
            }
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), list);
}
