//! A small table writer for listings: columns sized to their content, only
//! the flexible column (the title) cut to fit the terminal, optional ANSI
//! colors, and heading lines between rows.

use super::style::{self, Role};

/// One cell: its text and color.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Cell {
    pub text: String,
    pub paint: Role,
}

impl Cell {
    /// An uncolored cell.
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            paint: Role::Plain,
        }
    }

    /// A colored cell.
    pub fn painted(text: impl Into<String>, paint: Role) -> Self {
        Self {
            text: text.into(),
            paint,
        }
    }
}

/// A table line: a row of cells, or a heading printed as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Line {
    Row(Vec<Cell>),
    Heading(String),
}

/// A table to print.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Table {
    /// The column headers.
    pub headers: Vec<&'static str>,
    /// Which columns are right-aligned.
    pub right: Vec<bool>,
    /// The column cut to fit the width (the title).
    pub flex: usize,
    /// The lines, in order.
    pub lines: Vec<Line>,
}

use super::format;

/// The fewest columns the flexible column keeps, however narrow the terminal.
const MIN_FLEX: usize = 10;

impl Table {
    /// The printed lines. With a `width`, the flexible column is cut so the
    /// lines fit (but keeps at least 10 columns); without one nothing is cut.
    /// A table with no rows prints nothing, not even its header.
    pub fn render(&self, width: Option<usize>, color: bool) -> Vec<String> {
        let rows = || {
            self.lines.iter().filter_map(|line| match line {
                Line::Row(cells) => Some(cells),
                Line::Heading(_) => None,
            })
        };
        if rows().next().is_none() {
            return Vec::new();
        }
        let mut widths: Vec<usize> = self.headers.iter().map(|h| format::width(h)).collect();
        for cells in rows() {
            for (column, cell) in cells.iter().enumerate() {
                widths[column] = widths[column].max(format::width(&cell.text));
            }
        }
        if let Some(width) = width {
            // One leading space and two between columns.
            let total = 1 + widths.iter().sum::<usize>() + 2 * (widths.len() - 1);
            let over = total.saturating_sub(width);
            let flex = widths[self.flex];
            widths[self.flex] = flex.saturating_sub(over).max(MIN_FLEX.min(flex));
        }

        let header = self
            .headers
            .iter()
            .map(|h| Cell::plain(*h))
            .collect::<Vec<_>>();
        // The header is one bold span: its padding is plain text inside it.
        let header = self.row(&header, &widths, false);
        let header = match header.strip_prefix(' ') {
            Some(rest) => format!(" {}", style::paint(rest, Role::Header, color)),
            None => header,
        };
        let mut lines = vec![header];
        for line in &self.lines {
            lines.push(match line {
                Line::Row(cells) => self.row(cells, &widths, color),
                Line::Heading(text) => text.clone(),
            });
        }
        lines
    }

    /// One row: each cell cut (the flexible one) and padded to its column.
    fn row(&self, cells: &[Cell], widths: &[usize], color: bool) -> String {
        let mut line = String::from(" ");
        for (column, cell) in cells.iter().enumerate() {
            if column > 0 {
                line.push_str("  ");
            }
            let text = if column == self.flex {
                format::cut(&cell.text, widths[column])
            } else {
                cell.text.clone()
            };
            let pad = " ".repeat(widths[column].saturating_sub(format::width(&text)));
            let shown = style::paint(&text, cell.paint, color);
            if self.right[column] {
                line.push_str(&pad);
                line.push_str(&shown);
            } else {
                line.push_str(&shown);
                line.push_str(&pad);
            }
        }
        line.trim_end().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(rows: &[&[&str]]) -> Table {
        Table {
            headers: vec!["ID", "TITLE", "PROJECT"],
            right: vec![true, false, false],
            flex: 1,
            lines: rows
                .iter()
                .map(|cells| Line::Row(cells.iter().map(|&c| Cell::plain(c)).collect()))
                .collect(),
        }
    }

    /// `line` without its ANSI color codes.
    fn plain(line: &str) -> String {
        let mut out = String::new();
        let mut chars = line.chars();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                chars.by_ref().find(|&c| c == 'm');
            } else {
                out.push(c);
            }
        }
        out
    }

    #[test]
    fn header_is_bold_with_color() {
        let t = table(&[&["1", "Buy milk", "home"]]);
        let lines = t.render(None, true);
        assert_eq!(lines[0], " \x1b[1mID  TITLE     PROJECT\x1b[0m");
        assert_eq!(t.render(None, false)[0], " ID  TITLE     PROJECT");
    }

    #[test]
    fn colored_rows_cut_like_plain_rows() {
        let mut t = table(&[&["1", "A rather long task title here", "work"]]);
        if let Line::Row(cells) = &mut t.lines[0] {
            cells[1].paint = Role::DoneTitle;
            cells[2].paint = Role::Project;
        }
        let colored: Vec<String> = t.render(Some(30), true).iter().map(|l| plain(l)).collect();
        assert_eq!(colored, t.render(Some(30), false));
    }

    #[test]
    fn columns_line_up() {
        let t = table(&[
            &["1", "Buy milk", "home"],
            &["12", "Fix the login bug", "work"],
            &["7", "Call mum", ""],
        ]);
        assert_eq!(
            t.render(None, false),
            [
                " ID  TITLE              PROJECT",
                "  1  Buy milk           home",
                " 12  Fix the login bug  work",
                "  7  Call mum",
            ]
        );
    }

    #[test]
    fn the_title_is_cut_to_fit() {
        let t = table(&[&["1", "A rather long task title here", "work"]]);
        // Natural width 1 + 2 + 2 + 29 + 2 + 7 = 43; at 40 the title gets 26.
        assert_eq!(
            t.render(Some(40), false),
            [
                " ID  TITLE                       PROJECT",
                "  1  A rather long task title …  work",
            ]
        );
        // Without a width (piped), nothing is cut.
        assert_eq!(
            t.render(None, false)[1],
            "  1  A rather long task title here  work"
        );
    }

    #[test]
    fn wide_titles_are_cut_by_display_width() {
        // 日本語のタスク takes 14 columns, 👍 done 7; the title gets 10.
        let t = table(&[&["1", "日本語のタスク", "work"], &["2", "👍 done", "home"]]);
        assert_eq!(
            t.render(Some(1 + 2 + 2 + 10 + 2 + 7), false),
            [
                " ID  TITLE       PROJECT",
                "  1  日本語の…   work",
                "  2  👍 done     home",
            ]
        );
    }

    #[test]
    fn emoji_sequences_keep_the_columns_aligned() {
        let t = table(&[
            &["1", "⚠️⚠️⚠️⚠️⚠️⚠️⚠️⚠️⚠️⚠️ check the alarms", "work"],
            &["2", "👨‍👩‍👧 family dinner at home", "home"],
        ]);
        for width in [30, 40] {
            let lines = t.render(Some(width), false);
            assert!(
                lines.iter().all(|l| format::width(l) <= width),
                "{width}: {lines:#?}"
            );
            // PROJECT starts at the same column on every line.
            let column = |l: &str| format::width(&l[..l.rfind("  ").unwrap()]);
            assert_eq!(column(&lines[1]), column(&lines[0]), "{lines:#?}");
            assert_eq!(column(&lines[2]), column(&lines[0]), "{lines:#?}");
        }
    }

    #[test]
    fn a_narrow_terminal_keeps_ten_title_columns() {
        let t = table(&[&["1", "A title that is long", "a-very-long-project-name"]]);
        let lines = t.render(Some(30), false);
        assert_eq!(lines[1], "  1  A title t…  a-very-long-project-name");
    }

    #[test]
    fn color_codes() {
        let t = Table {
            headers: vec!["DUE", "TITLE"],
            right: vec![false, false],
            flex: 1,
            lines: vec![Line::Row(vec![
                Cell::painted("Oct 08", Role::Overdue),
                Cell::painted("late", Role::Context),
            ])],
        };
        assert_eq!(
            t.render(None, true)[1],
            " \x1b[31mOct 08\x1b[0m  \x1b[2mlate\x1b[0m"
        );
        assert!(t.render(None, false).iter().all(|l| !l.contains('\x1b')));
    }

    #[test]
    fn headings_and_empty_tables() {
        let mut t = table(&[&["1", "a", "x"]]);
        t.lines
            .insert(0, Line::Heading("Sat Oct 10 (tomorrow)".to_string()));
        assert_eq!(
            t.render(None, false),
            [
                " ID  TITLE  PROJECT",
                "Sat Oct 10 (tomorrow)",
                "  1  a      x"
            ]
        );
        let mut empty = table(&[]);
        empty.lines.push(Line::Heading("Mon Oct 12".to_string()));
        assert_eq!(empty.render(None, false), Vec::<String>::new());
    }
}
