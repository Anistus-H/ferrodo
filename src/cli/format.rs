//! How single values look in listings: dates, priorities, tags, and titles
//! cut to a width.

use std::collections::BTreeSet;

use jiff::civil::Date;
use unicode_width::UnicodeWidthStr;

use super::table::Paint;
use crate::model::{Priority, TagName};

/// A due date as listed: `today` (yellow), `tomorrow`, else the date
/// (`Oct 04`, with the year when it isn't this year); red when overdue.
pub(crate) fn due(date: Date, today: Date) -> (String, Paint) {
    if date == today {
        ("today".to_string(), Paint::Yellow)
    } else if date < today {
        (self::date(date, today), Paint::Red)
    } else if today.tomorrow().is_ok_and(|tomorrow| date == tomorrow) {
        ("tomorrow".to_string(), Paint::Plain)
    } else {
        (self::date(date, today), Paint::Plain)
    }
}

/// A completion date as listed: `today`, `yesterday`, else the date.
pub(crate) fn done_on(date: Date, today: Date) -> String {
    if date == today {
        "today".to_string()
    } else if today.yesterday().is_ok_and(|yesterday| date == yesterday) {
        "yesterday".to_string()
    } else {
        self::date(date, today)
    }
}

/// `Oct 04`, or `Jan 05 2027` when the year isn't `today`'s.
pub(crate) fn date(date: Date, today: Date) -> String {
    let format = if date.year() == today.year() {
        "%b %d"
    } else {
        "%b %d %Y"
    };
    date.strftime(format).to_string()
}

/// `!!!` high, `!!` med, `!` low, nothing for none.
pub(crate) fn priority(priority: Option<Priority>) -> &'static str {
    match priority {
        Some(Priority::High) => "!!!",
        Some(Priority::Med) => "!!",
        Some(Priority::Low) => "!",
        None => "",
    }
}

/// `+a +b`.
pub(crate) fn tags(tags: &BTreeSet<TagName>) -> String {
    tags.iter()
        .map(|tag| format!("+{}", tag.as_str()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether `c` is a control or invisible formatting character (other than
/// newline and tab) that could move the cursor, recolor the terminal or
/// hide text, so stored text shows it escaped.
pub(crate) fn is_hidden(c: char) -> bool {
    (c.is_control() && c != '\n' && c != '\t')
        || matches!(
            c,
            '\u{2028}' | '\u{2029}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
                | '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{061C}' | '\u{2060}' | '\u{FEFF}'
        )
}

/// The terminal columns `text` takes (wide characters take two).
pub(crate) fn width(text: &str) -> usize {
    text.width()
}

/// `text` cut to at most `max` terminal columns, ending in `…` when cut.
/// Never splits a character. Prefixes are measured whole, with [`width`],
/// so emoji sequences (`⚠️`, `👨‍👩‍👧`) are counted the way the table pads them.
pub(crate) fn cut(text: &str, max: usize) -> String {
    if width(text) <= max {
        return text.to_string();
    }
    let Some(room) = max.checked_sub(1) else {
        return String::new();
    };
    // Titles are short, so measuring each prefix is cheap enough.
    let end = text
        .char_indices()
        .map(|(at, c)| at + c.len_utf8())
        .take_while(|&end| width(&text[..end]) <= room)
        .last()
        .unwrap_or(0);
    let mut kept = text[..end].to_string();
    kept.push('…');
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Date {
        s.parse().unwrap()
    }

    const TODAY: &str = "2026-10-09";

    #[test]
    fn due_words() {
        let today = d(TODAY);
        let due = |s| due(d(s), today);
        assert_eq!(due("2026-10-09"), ("today".to_string(), Paint::Yellow));
        assert_eq!(due("2026-10-10"), ("tomorrow".to_string(), Paint::Plain));
        assert_eq!(due("2026-10-08"), ("Oct 08".to_string(), Paint::Red));
        assert_eq!(due("2025-12-31"), ("Dec 31 2025".to_string(), Paint::Red));
        assert_eq!(due("2026-10-20"), ("Oct 20".to_string(), Paint::Plain));
        assert_eq!(due("2027-01-05"), ("Jan 05 2027".to_string(), Paint::Plain));
    }

    #[test]
    fn done_words() {
        let today = d(TODAY);
        assert_eq!(done_on(d("2026-10-09"), today), "today");
        assert_eq!(done_on(d("2026-10-08"), today), "yesterday");
        assert_eq!(done_on(d("2026-10-01"), today), "Oct 01");
    }

    #[test]
    fn priorities_and_tags() {
        assert_eq!(priority(Some(Priority::High)), "!!!");
        assert_eq!(priority(Some(Priority::Med)), "!!");
        assert_eq!(priority(Some(Priority::Low)), "!");
        assert_eq!(priority(None), "");
        let tags_of = |names: &[&str]| {
            names
                .iter()
                .map(|n| TagName::new(n).unwrap())
                .collect::<BTreeSet<_>>()
        };
        assert_eq!(tags(&tags_of(&["b", "a"])), "+a +b");
        assert_eq!(tags(&tags_of(&[])), "");
    }

    #[test]
    fn cut_by_display_width() {
        assert_eq!(cut("short", 10), "short");
        assert_eq!(cut("exactly10!", 10), "exactly10!");
        assert_eq!(cut("eleven chars", 10), "eleven ch…");
        // Wide characters take two columns and are never split.
        assert_eq!(cut("日本語のタスク", 8), "日本語…");
        assert_eq!(width(&cut("日本語のタスク", 8)), 7);
        assert_eq!(cut("👍 done well", 6), "👍 do…");
        assert_eq!(cut("abc", 0), "");
        assert_eq!(cut("abc", 1), "…");
    }

    #[test]
    fn cut_never_overflows_with_emoji_sequences() {
        // VS16 emoji take 2 columns as a whole but 1 per character; ZWJ
        // families take 2 as a whole but 6 per character. The cut must use
        // the same measure as the padding.
        for text in [
            "⚠️⚠️⚠️⚠️⚠️⚠️⚠️⚠️⚠️⚠️ check the alarms",
            "❤️ ☺️x 1️⃣ ✔️ done",
            "👨‍👩‍👧 family 👨‍👩‍👧 dinner 👍🏽",
        ] {
            for max in 1..=width(text) {
                let kept = cut(text, max);
                assert!(width(&kept) <= max, "{text:?} at {max}: {kept:?}");
            }
        }
        assert_eq!(cut("⚠️⚠️⚠️ x", 5), "⚠️⚠️…");
    }
}
