//! The sidebar: the views, then the projects and the tags with counts.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};

use super::{bold, fill, view_name};
use crate::cli::format;
use crate::cli::style::Role;
use crate::service::View;
use crate::tui::app::{App, SideItem};

pub(super) fn render(app: &App, frame: &mut Frame, area: Rect, block: Block, focused: bool) {
    let theme = &app.options.theme;
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let width = usize::from(inner.width);
    let height = usize::from(inner.height);
    let offset = (app.side_cursor + 1).saturating_sub(height);
    let lines: Vec<Line> = app
        .side_items()
        .into_iter()
        .enumerate()
        .skip(offset)
        .take(height)
        .map(|(i, item)| {
            let line = match item {
                SideItem::Heading(heading) => {
                    let (text, style) = if theme.modern {
                        (
                            heading.to_uppercase(),
                            theme.muted().add_modifier(Modifier::BOLD),
                        )
                    } else {
                        (heading.to_string(), bold())
                    };
                    fill(vec![Span::styled(format!(" {text}"), style)], width)
                }
                SideItem::View(view, count) => view_line(app, &view, count, width),
            };
            if focused && i == app.side_cursor {
                line.style(theme.selection())
            } else {
                line
            }
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
}

/// ` ▌ Today          4 `: the open view marked, projects blue, tags
/// magenta, the count dim and right-aligned.
fn view_line(app: &App, view: &View, count: Option<usize>, width: usize) -> Line<'static> {
    let theme = &app.options.theme;
    let active = *view == app.view;
    let marker = match (active, theme.modern) {
        (true, true) => "▌ ",
        (true, false) => "> ",
        (false, _) => "  ",
    };
    let label = match view {
        View::Project(p) => p.as_str().to_string(),
        other => view_name(other),
    };
    let style = if active {
        theme.accent_style()
    } else {
        match view {
            View::Project(_) => theme.role(Role::Project),
            View::Tag(_) => theme.role(Role::Tag),
            _ => Style::new(),
        }
    };
    let count = count.map(|n| n.to_string()).unwrap_or_default();
    let label = format::cut(&label, width.saturating_sub(4 + count.len()));
    let pad = width.saturating_sub(3 + format::width(&label) + count.len() + 1);
    fill(
        vec![
            Span::raw(" "),
            Span::styled(marker, theme.accent_style()),
            Span::styled(label, style),
            Span::raw(" ".repeat(pad)),
            Span::styled(count, theme.muted()),
        ],
        width,
    )
}
