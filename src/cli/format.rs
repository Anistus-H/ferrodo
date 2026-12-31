//! How single values look in listings: dates, priorities, tags, and titles
//! cut to a width.

use std::collections::BTreeSet;

use jiff::civil::Date;
use jiff::fmt::strtime;
use unicode_width::UnicodeWidthStr;

use super::style::Role;
use crate::config::DEFAULT_DATE_FORMAT;
use crate::model::{Priority, TagName};

/// A due date as listed: `today` (yellow), `tomorrow`, else the date in
/// `format` (see [`date`]); red when overdue.
pub(crate) fn due(date: Date, today: Date, format: &str) -> (String, Role) {
    if date == today {
        ("today".to_string(), Role::DueToday)
    } else if date < today {
        (self::date(date, today, format), Role::Overdue)
    } else if today.tomorrow().is_ok_and(|tomorrow| date == tomorrow) {
        ("tomorrow".to_string(), Role::Plain)
    } else {
        (self::date(date, today, format), Role::Plain)
    }
}

/// A completion date as listed: `today`, `yesterday`, else the date in
/// `format` (see [`date`]).
pub(crate) fn done_on(date: Date, today: Date, format: &str) -> String {
    if date == today {
        "today".to_string()
    } else if today.yesterday().is_ok_and(|yesterday| date == yesterday) {
        "yesterday".to_string()
    } else {
        self::date(date, today, format)
    }
}

/// `date` in the strftime `format` (`ui.date_format`, `%b %d` by default:
/// `Oct 04`). When the year isn't `today`'s and the format shows no year,
/// ` %Y` is added (`Jan 05 2027`).
pub(crate) fn date(date: Date, today: Date, format: &str) -> String {
    let other_year = date.year() != today.year();
    let text = |format: &str| {
        if other_year && !has_year(format) {
            strtime::format(format!("{format} %Y"), date)
        } else {
            strtime::format(format, date)
        }
    };
    // The config check has tried the format already; this is a safety net.
    text(format)
        .or_else(|_| text(DEFAULT_DATE_FORMAT))
        .unwrap_or_else(|_| date.to_string())
}

/// Whether the strftime `format` shows the year: one of `%Y %y %C %G %g %D
/// %F %x`.
fn has_year(format: &str) -> bool {
    shows(format, "YyCGgDFx")
}

/// Whether the strftime `format` has one of the `conversions` (letters
/// after `%`, past any flags and width: `%-y`, `%_4Y`). `%%` is a literal
/// `%`.
pub(crate) fn shows(format: &str, conversions: &str) -> bool {
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            continue;
        }
        let mut conversion = chars.next();
        while conversion.is_some_and(|c| "-_0^#".contains(c) || c.is_ascii_digit()) {
            conversion = chars.next();
        }
        if conversion.is_some_and(|c| conversions.contains(c)) {
            return true;
        }
    }
    false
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
        let due = |s| due(d(s), today, "%b %d");
        assert_eq!(due("2026-10-09"), ("today".to_string(), Role::DueToday));
        assert_eq!(due("2026-10-10"), ("tomorrow".to_string(), Role::Plain));
        assert_eq!(due("2026-10-08"), ("Oct 08".to_string(), Role::Overdue));
        assert_eq!(
            due("2025-12-31"),
            ("Dec 31 2025".to_string(), Role::Overdue)
        );
        assert_eq!(due("2026-10-20"), ("Oct 20".to_string(), Role::Plain));
        assert_eq!(due("2027-01-05"), ("Jan 05 2027".to_string(), Role::Plain));
    }

    #[test]
    fn custom_date_format() {
        let today = d(TODAY);
        assert_eq!(date(d("2026-10-04"), today, "%d/%m"), "04/10");
        // Another year: the year is added unless the format has one.
        assert_eq!(date(d("2027-10-04"), today, "%d/%m"), "04/10 2027");
        assert_eq!(date(d("2027-10-04"), today, "%d.%m.%Y"), "04.10.2027");
        assert_eq!(date(d("2027-10-04"), today, "%-d %b %y"), "4 Oct 27");
        assert_eq!(date(d("2027-10-04"), today, "%F"), "2027-10-04");
        assert_eq!(date(d("2027-10-04"), today, "%_4Y-%m"), "2027-10");
        // `%%Y` is a literal "%Y", not a year.
        assert_eq!(date(d("2027-10-04"), today, "%%Y %d"), "%Y 04 2027");
        assert_eq!(
            due(d("2026-10-20"), today, "%d/%m"),
            ("20/10".to_string(), Role::Plain)
        );
        assert_eq!(done_on(d("2026-10-01"), today, "%d/%m"), "01/10");
    }

    #[test]
    fn done_words() {
        let today = d(TODAY);
        assert_eq!(done_on(d("2026-10-09"), today, "%b %d"), "today");
        assert_eq!(done_on(d("2026-10-08"), today, "%b %d"), "yesterday");
        assert_eq!(done_on(d("2026-10-01"), today, "%b %d"), "Oct 01");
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
