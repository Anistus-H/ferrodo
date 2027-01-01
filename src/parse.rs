//! Parsers for single values inside a token: dates (`due:fri`) and
//! recurrence rules (`every:2w`).
//!
//! Each parser gets the value part of one token, already split on
//! whitespace, and returns `None` when the text is not valid. The token
//! grammar knows the whole token the user typed, so it turns `None` into an
//! error with the right hint.

mod date;
mod edit;
mod filter;
mod format;
mod quick_add;
mod recur;
mod token;

pub use date::parse_date;
pub use edit::{Change, EditChanges, parse_edit};
pub use filter::{DueMatch, FieldMatch, Filter, StatusMatch, parse_filter};
pub use format::{edit_line, format_draft, format_task};
pub use quick_add::{TaskDraft, parse_quick_add};
pub use recur::parse_rule;

pub(crate) use quick_add::{first_due, parse_line, title as parse_title};
pub(crate) use token::{NAME_HINT, PROJECT_NONE_HINT, RULE_HINT, tag_hint};

use jiff::civil::Weekday;

/// Reads a lowercase weekday name: short (`mon`), full (`monday`), or a
/// common abbreviation (`tues`, `weds`, `thur`, `thurs`). Only the short
/// form is ever written back.
pub(crate) fn weekday(name: &str) -> Option<Weekday> {
    let day = match name {
        "mon" | "monday" => Weekday::Monday,
        "tue" | "tues" | "tuesday" => Weekday::Tuesday,
        "wed" | "weds" | "wednesday" => Weekday::Wednesday,
        "thu" | "thur" | "thurs" | "thursday" => Weekday::Thursday,
        "fri" | "friday" => Weekday::Friday,
        "sat" | "saturday" => Weekday::Saturday,
        "sun" | "sunday" => Weekday::Sunday,
        _ => return None,
    };
    Some(day)
}

/// Reads a count from 1 to 999 written in ASCII digits only (leading zeros
/// allowed). Signs are rejected: `u16::from_str` alone would accept `+5`.
pub(crate) fn count(digits: &str) -> Option<u16> {
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u16 = digits.parse().ok()?;
    (1..=999).contains(&n).then_some(n)
}
