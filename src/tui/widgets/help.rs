//! The `?` overlay: the current keys, read from the key table.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::{bold, centered, popup};
use crate::cli::format;
use crate::tui::keymap::Keymap;
use crate::tui::theme::Theme;

/// The keys column's width.
const KEYS_WIDTH: usize = 16;

pub(super) fn render(theme: &Theme, keymap: &Keymap, frame: &mut Frame, screen: Rect) {
    let rows = keymap.help_rows();
    let height = u16::try_from(rows.len() + 2).unwrap_or(u16::MAX);
    let area = centered(screen, 54, height);
    let block = popup(theme, frame, area, "Keys", "esc to close");
    let lines: Vec<Line> = rows
        .into_iter()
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
