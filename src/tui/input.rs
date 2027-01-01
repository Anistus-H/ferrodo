//! A one-line text field: the add and edit boxes and the search line.
//!
//! The keys are fixed (not in `[keys]`): `enter` submits, `esc` cancels,
//! `←` `→` `home` `end` `ctrl-a` `ctrl-e` move, `ctrl-w` deletes the word
//! before the cursor, `ctrl-u` deletes to the start, `backspace` and
//! `delete` delete a character, and any other printable character is typed.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use unicode_width::UnicodeWidthChar;

/// The text and the cursor, counted in characters.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Input {
    text: String,
    cursor: usize,
}

/// What a key did to the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InputEvent {
    /// The text changed.
    Changed,
    /// Only the cursor moved (or would have).
    Moved,
    /// `enter`
    Submit,
    /// `esc`
    Cancel,
    /// The key means nothing here.
    Ignored,
}

impl Input {
    /// A field holding `text`, with the cursor at the end.
    pub(crate) fn new(text: &str) -> Self {
        Self {
            text: text.to_string(),
            cursor: text.chars().count(),
        }
    }

    /// The text.
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// Applies a key.
    pub(crate) fn handle(&mut self, key: KeyEvent) -> InputEvent {
        if key.kind == KeyEventKind::Release {
            return InputEvent::Ignored;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let len = self.text.chars().count();
        match key.code {
            KeyCode::Enter => InputEvent::Submit,
            KeyCode::Esc => InputEvent::Cancel,
            KeyCode::Left => self.move_to(self.cursor.saturating_sub(1)),
            KeyCode::Right => self.move_to((self.cursor + 1).min(len)),
            KeyCode::Home => self.move_to(0),
            KeyCode::End => self.move_to(len),
            KeyCode::Char('a') if ctrl => self.move_to(0),
            KeyCode::Char('e') if ctrl => self.move_to(len),
            KeyCode::Char('w') if ctrl => {
                let before: Vec<char> = self.text.chars().take(self.cursor).collect();
                let spaces = before
                    .iter()
                    .rev()
                    .take_while(|c| c.is_whitespace())
                    .count();
                let word = before[..before.len() - spaces]
                    .iter()
                    .rev()
                    .take_while(|c| !c.is_whitespace())
                    .count();
                self.delete(self.cursor - spaces - word, self.cursor)
            }
            KeyCode::Char('u') if ctrl => self.delete(0, self.cursor),
            KeyCode::Backspace => self.delete(self.cursor.saturating_sub(1), self.cursor),
            KeyCode::Delete => self.delete(self.cursor, (self.cursor + 1).min(len)),
            KeyCode::Char(c) if !ctrl && !alt => {
                let at = self.byte(self.cursor);
                self.text.insert(at, c);
                self.cursor += 1;
                InputEvent::Changed
            }
            _ => InputEvent::Ignored,
        }
    }

    /// Inserts pasted text at the cursor, on one line.
    /// Line breaks and tabs become spaces; other control characters are
    /// dropped.
    pub(crate) fn insert(&mut self, text: &str) -> InputEvent {
        let text: String = text
            .chars()
            .filter_map(|c| match c {
                '\n' | '\r' | '\t' => Some(' '),
                c if c.is_control() => None,
                c => Some(c),
            })
            .collect();
        if text.is_empty() {
            return InputEvent::Ignored;
        }
        let at = self.byte(self.cursor);
        self.text.insert_str(at, &text);
        self.cursor += text.chars().count();
        InputEvent::Changed
    }

    /// The part of the text that fits in `width` columns, scrolled so the
    /// cursor stays inside, and the cursor's column in it.
    pub(crate) fn view(&self, width: usize) -> (String, u16) {
        let chars: Vec<char> = self.text.chars().collect();
        // The cursor needs a column of its own, so the text before it gets
        // at most `width - 1`.
        let room = width.saturating_sub(1);
        let mut start = 0;
        let mut before: usize = chars[..self.cursor].iter().map(|&c| char_width(c)).sum();
        while before > room && start < self.cursor {
            before -= char_width(chars[start]);
            start += 1;
        }
        let mut used = 0;
        let visible: String = chars[start..]
            .iter()
            .take_while(|&&c| {
                used += char_width(c);
                used <= width
            })
            .collect();
        (visible, u16::try_from(before).unwrap_or(u16::MAX))
    }

    fn move_to(&mut self, cursor: usize) -> InputEvent {
        self.cursor = cursor;
        InputEvent::Moved
    }

    /// Deletes the characters `from..to`, leaving the cursor at `from`.
    fn delete(&mut self, from: usize, to: usize) -> InputEvent {
        if from == to {
            return InputEvent::Ignored;
        }
        let range = self.byte(from)..self.byte(to);
        self.text.replace_range(range, "");
        self.cursor = from;
        InputEvent::Changed
    }

    /// The byte offset of character `index`.
    fn byte(&self, index: usize) -> usize {
        self.text
            .char_indices()
            .nth(index)
            .map_or(self.text.len(), |(at, _)| at)
    }
}

fn char_width(c: char) -> usize {
    UnicodeWidthChar::width(c).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    fn typed(text: &str) -> Input {
        let mut input = Input::default();
        for c in text.chars() {
            assert_eq!(input.handle(key(KeyCode::Char(c))), InputEvent::Changed);
        }
        input
    }

    /// The text with `|` at the cursor.
    fn shown(input: &Input) -> String {
        let mut text: Vec<char> = input.text().chars().collect();
        text.insert(input.cursor, '|');
        text.into_iter().collect()
    }

    #[test]
    fn new_puts_the_cursor_at_the_end() {
        assert_eq!(shown(&Input::new("due:today ")), "due:today |");
        assert_eq!(shown(&Input::default()), "|");
    }

    #[test]
    fn typing_inserts_at_the_cursor() {
        let mut input = typed("fix bug");
        for _ in 0..3 {
            input.handle(key(KeyCode::Left));
        }
        for c in "login ".chars() {
            input.handle(key(KeyCode::Char(c)));
        }
        assert_eq!(shown(&input), "fix login |bug");
        let shifted = KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT);
        assert_eq!(input.handle(shifted), InputEvent::Changed);
        assert_eq!(input.text(), "fix login Abug");
    }

    #[test]
    fn arrows_home_end_move() {
        let mut input = typed("abc");
        assert_eq!(input.handle(key(KeyCode::Left)), InputEvent::Moved);
        assert_eq!(shown(&input), "ab|c");
        input.handle(key(KeyCode::Home));
        assert_eq!(shown(&input), "|abc");
        input.handle(key(KeyCode::Left));
        assert_eq!(shown(&input), "|abc");
        input.handle(key(KeyCode::Right));
        assert_eq!(shown(&input), "a|bc");
        input.handle(key(KeyCode::End));
        input.handle(key(KeyCode::Right));
        assert_eq!(shown(&input), "abc|");
    }

    #[test]
    fn ctrl_a_ctrl_e_move() {
        let mut input = typed("abc");
        assert_eq!(input.handle(ctrl('a')), InputEvent::Moved);
        assert_eq!(shown(&input), "|abc");
        assert_eq!(input.handle(ctrl('e')), InputEvent::Moved);
        assert_eq!(shown(&input), "abc|");
    }

    #[test]
    fn backspace_and_delete() {
        let mut input = typed("abcd");
        input.handle(key(KeyCode::Left));
        input.handle(key(KeyCode::Left));
        assert_eq!(input.handle(key(KeyCode::Backspace)), InputEvent::Changed);
        assert_eq!(shown(&input), "a|cd");
        assert_eq!(input.handle(key(KeyCode::Delete)), InputEvent::Changed);
        assert_eq!(shown(&input), "a|d");
        input.handle(key(KeyCode::Home));
        assert_eq!(input.handle(key(KeyCode::Backspace)), InputEvent::Ignored);
        input.handle(key(KeyCode::End));
        assert_eq!(input.handle(key(KeyCode::Delete)), InputEvent::Ignored);
        assert_eq!(shown(&input), "ad|");
    }

    #[test]
    fn ctrl_w_deletes_the_word_before() {
        let mut input = typed("fix login bug");
        assert_eq!(input.handle(ctrl('w')), InputEvent::Changed);
        assert_eq!(shown(&input), "fix login |");
        input.handle(ctrl('w'));
        assert_eq!(shown(&input), "fix |");
        let mut input = typed("fix login bug");
        for _ in 0..4 {
            input.handle(key(KeyCode::Left));
        }
        input.handle(ctrl('w'));
        assert_eq!(shown(&input), "fix | bug");
    }

    #[test]
    fn ctrl_u_deletes_to_the_start() {
        let mut input = typed("fix login bug");
        for _ in 0..3 {
            input.handle(key(KeyCode::Left));
        }
        assert_eq!(input.handle(ctrl('u')), InputEvent::Changed);
        assert_eq!(shown(&input), "|bug");
        assert_eq!(input.handle(ctrl('u')), InputEvent::Ignored);
    }

    #[test]
    fn enter_submits_esc_cancels() {
        let mut input = typed("x");
        assert_eq!(input.handle(key(KeyCode::Enter)), InputEvent::Submit);
        assert_eq!(input.handle(key(KeyCode::Esc)), InputEvent::Cancel);
        assert_eq!(input.text(), "x");
    }

    #[test]
    fn ctrl_letters_are_ignored_not_typed() {
        let mut input = typed("x");
        assert_eq!(input.handle(ctrl('x')), InputEvent::Ignored);
        let alt = KeyEvent::new(KeyCode::Char('b'), KeyModifiers::ALT);
        assert_eq!(input.handle(alt), InputEvent::Ignored);
        assert_eq!(input.handle(key(KeyCode::F(2))), InputEvent::Ignored);
        let mut release = key(KeyCode::Char('y'));
        release.kind = KeyEventKind::Release;
        assert_eq!(input.handle(release), InputEvent::Ignored);
        assert_eq!(shown(&input), "x|");
    }

    #[test]
    fn paste_inserts_at_the_cursor_on_one_line() {
        let mut input = Input::new("a b");
        input.handle(key(KeyCode::Left));
        assert_eq!(input.insert("x\ny\tz\r\n\u{7}"), InputEvent::Changed);
        assert_eq!(shown(&input), "a x y z  |b");
        assert_eq!(input.insert(""), InputEvent::Ignored);
        assert_eq!(input.insert("\u{7}"), InputEvent::Ignored);
    }

    #[test]
    fn wide_characters_place_the_cursor_by_width() {
        let mut input = typed("修复 bug");
        for _ in 0..4 {
            input.handle(key(KeyCode::Left));
        }
        assert_eq!(shown(&input), "修复| bug");
        assert_eq!(input.view(40), ("修复 bug".to_string(), 4));
        input.handle(key(KeyCode::Backspace));
        assert_eq!(shown(&input), "修| bug");
    }

    #[test]
    fn long_text_scrolls_to_keep_the_cursor_visible() {
        let text: String = ('a'..='z').chain('A'..='Z').chain('0'..='7').collect();
        assert_eq!(text.chars().count(), 60);
        let mut input = Input::new(&text);
        let (visible, column) = input.view(20);
        assert!(text.ends_with(&visible), "{visible}");
        assert!(column <= 19, "{column}");
        assert_eq!(usize::from(column), visible.chars().count());
        input.handle(key(KeyCode::Home));
        let (visible, column) = input.view(20);
        assert_eq!(visible, &text[..20]);
        assert_eq!(column, 0);
    }

    #[test]
    fn a_wide_character_is_never_cut_in_half() {
        let mut input = Input::new("ab修复修复");
        let (visible, column) = input.view(5);
        assert_eq!((visible.as_str(), column), ("修复", 4));
        input.handle(key(KeyCode::Home));
        assert_eq!(input.view(5), ("ab修".to_string(), 0));
    }
}
