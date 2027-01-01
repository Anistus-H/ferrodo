//! The status bar: the mode, the cursor position, the last message, and
//! the toggles that are on.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};

use crate::cli::style::Role;
use crate::tui::action::Action;
use crate::tui::app::{App, InputKind, Mode};
use crate::tui::keymap::Keymap;

pub(super) fn render(app: &App, keymap: &Keymap, frame: &mut Frame, area: Rect) {
    let theme = &app.options.theme;
    let count = app.task_line_count();
    let position = if count == 0 {
        "0/0".to_string()
    } else {
        format!("{}/{}", app.list_cursor + 1, count)
    };
    let (mode, mode_color) = mode(app);
    let toggles: Vec<&str> = [
        (app.show_done, "done"),
        (app.group, "by project"),
        (app.show_tags, "tags"),
    ]
    .into_iter()
    .filter_map(|(on, name)| on.then_some(name))
    .collect();

    let block_style = |bg| {
        if theme.modern && theme.colored {
            Style::new().bg(bg)
        } else {
            Style::new().add_modifier(Modifier::REVERSED)
        }
    };
    // Its own bar, or the bottom of the joined look's frame.
    let boxed = !theme.joined();
    let (inner, mut left, right) = if boxed {
        if theme.colored {
            let base = Style::new().bg(theme.surface).fg(theme.text);
            frame.render_widget(Block::new().style(base), area);
        }
        let mode_style = block_style(mode_color)
            .fg(theme.on_accent)
            .add_modifier(Modifier::BOLD);
        let left = vec![
            Span::styled(
                format!(" {mode} "),
                if theme.colored {
                    mode_style
                } else {
                    block_style(mode_color)
                },
            ),
            Span::styled(
                format!(" {position} "),
                if theme.colored {
                    Style::new().bg(theme.sel)
                } else {
                    Style::new()
                },
            ),
            Span::raw("  "),
        ];
        let mut right = Vec::new();
        for name in toggles {
            let style = if theme.colored {
                Style::new().bg(theme.sel).fg(theme.cyan)
            } else {
                Style::new()
            };
            right.push(Span::styled(format!(" {name} "), style));
            right.push(Span::raw(" "));
        }
        right.extend(help_hint(app, keymap, true));
        (area, left, right)
    } else {
        let block = Block::new().borders(Borders::LEFT | Borders::RIGHT | Borders::BOTTOM);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let left = vec![Span::styled(format!(" {position}  "), theme.muted())];
        let mut right = Vec::new();
        if !toggles.is_empty() {
            let text = format!("showing {}   ", toggles.join(" · "));
            right.push(Span::styled(text, theme.role(Role::HintLabel)));
        }
        right.extend(help_hint(app, keymap, false));
        let mode_style = Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD);
        right.push(Span::styled(format!(" {mode} "), mode_style));
        (inner, left, right)
    };
    let right_width =
        u16::try_from(right.iter().map(Span::width).sum::<usize>()).unwrap_or(u16::MAX);
    let [l, r] =
        Layout::horizontal([Constraint::Min(0), Constraint::Length(right_width)]).areas(inner);
    let prefix = left.iter().map(Span::width).sum::<usize>();
    if app.mode == Mode::Search {
        let room = usize::from(l.width).saturating_sub(prefix + 1);
        let (text, column) = app.search.view(room);
        left.push(Span::styled(format!("/{text}"), theme.fg(theme.yellow)));
        if let Some(error) = &app.search_error {
            left.push(Span::styled(format!("  {error}"), theme.muted()));
        }
        let x = u16::try_from(prefix + 1).unwrap_or(u16::MAX);
        frame.set_cursor_position((l.x.saturating_add(x).saturating_add(column), l.y));
    } else {
        left.extend(message(app, keymap));
    }
    frame.render_widget(Paragraph::new(Line::from(left)), l);
    frame.render_widget(Paragraph::new(Line::from(right)), r);
}

/// The mode's name and colour.
fn mode(app: &App) -> (&'static str, Color) {
    let theme = &app.options.theme;
    match app.mode {
        Mode::Normal => ("NORMAL", theme.accent),
        Mode::Help => ("HELP", theme.cyan),
        Mode::Picker(_) => ("GO TO", theme.blue),
        Mode::Input(InputKind::Edit(_)) => ("EDIT", theme.cyan),
        Mode::Input(_) => ("ADD", theme.green),
        Mode::Search => ("SEARCH", theme.yellow),
        Mode::Confirm(_) => ("CONFIRM", theme.red),
    }
}

/// The message (an error after a red `error:`), or the first key of a
/// sequence being typed.
fn message(app: &App, keymap: &Keymap) -> Vec<Span<'static>> {
    match &app.message {
        Some(message) if message.error => vec![
            Span::styled("error: ", app.options.theme.role(Role::ErrorLabel)),
            Span::raw(message.text.clone()),
        ],
        Some(message) => vec![Span::raw(message.text.clone())],
        None => keymap
            .pending()
            .map(|key| vec![Span::raw(format!("{key}…"))])
            .unwrap_or_default(),
    }
}

/// `? help`, with the key help is bound to now; nothing when it has none.
fn help_hint(app: &App, keymap: &Keymap, boxed: bool) -> Option<Span<'static>> {
    let key = keymap.key_name(Action::Help)?;
    let text = if boxed {
        format!(" {key} help ")
    } else {
        format!("{key} help  ")
    };
    Some(Span::styled(text, app.options.theme.muted()))
}
