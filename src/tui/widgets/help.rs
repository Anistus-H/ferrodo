//! The `?` overlay: the current keys, read from the key table. It scrolls
//! with the movement keys when the terminal is too short for all of it.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::{bold, centered, popup};
use crate::cli::format;
use crate::tui::app::App;
use crate::tui::keymap::Keymap;

/// The keys column's width.
const KEYS_WIDTH: usize = 16;

pub(super) fn render(app: &App, keymap: &Keymap, frame: &mut Frame, screen: Rect) {
    let theme = &app.options.theme;
    let rows = keymap.help_rows();
    let height = u16::try_from(rows.len() + 2).unwrap_or(u16::MAX);
    let area = centered(screen, 54, height);
    let visible = usize::from(area.height.saturating_sub(2));
    let most = rows.len().saturating_sub(visible);
    let scroll = app.help_scroll.min(most);
    let mut block = popup(theme, frame, area, "Keys", "esc to close");
    if scroll > 0 {
        block = block.title(Line::from(Span::styled(" ↑ more ", theme.muted())).right_aligned());
    }
    if scroll < most {
        block =
            block.title_bottom(Line::from(Span::styled(" ↓ more ", theme.muted())).left_aligned());
    }
    let lines: Vec<Line> = rows
        .into_iter()
        .skip(scroll)
        .take(visible)
        .map(|(keys, what)| {
            let pad = KEYS_WIDTH.saturating_sub(format::width(&keys));
            Line::from(vec![
                Span::styled(format!("  {keys}{}", " ".repeat(pad)), bold()),
                Span::raw(what),
            ])
        })
        .collect();
    frame.render_widget(Paragraph::new(lines).block(block), area);
}
