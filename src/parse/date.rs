//! Date expressions: `today`, `tom`, `fri`, `+3d`, `2026-10-20`.

use jiff::ToSpan;
use jiff::civil::Date;

use super::{count, weekday};

/// Reads a date expression relative to `today`. Matching ignores ASCII case.
///
/// | Input | Result |
/// |---|---|
/// | `today`, `tod` | `today` |
/// | `tomorrow`, `tom` | the day after `today` |
/// | `mon`…`sun`, `monday`…`sunday`, `tues`, `weds`, `thur`, `thurs` | the next date with that weekday, strictly after `today` |
/// | `+Nd`, `+Nw`, `+Nm`, `+Ny` (N = 1–999) | `today` plus the span; months and years clamp to the month end |
/// | `YYYY-MM-DD` | that date, which must exist |
///
/// Returns `None` for anything else, including a result past year 9999.
#[must_use]
pub fn parse_date(text: &str, today: Date) -> Option<Date> {
    let text = text.to_ascii_lowercase();
    match text.as_str() {
        "today" | "tod" => return Some(today),
        "tomorrow" | "tom" => return today.checked_add(1.day()).ok(),
        _ => {}
    }
    if let Some(day) = weekday(&text) {
        // `nth_weekday(1, ..)` is the first such day strictly after `today`.
        return today.nth_weekday(1, day).ok();
    }
    if let Some(span) = text.strip_prefix('+') {
        return relative(span, today);
    }
    calendar_date(&text)
}

/// `Nd`, `Nw`, `Nm` or `Ny` added to `today`. jiff clamps month and year
/// arithmetic to the end of the month (Jan 31 + 1 month = Feb 28/29).
fn relative(span: &str, today: Date) -> Option<Date> {
    let unit = span.chars().last()?;
    let n = i64::from(count(&span[..span.len() - unit.len_utf8()])?);
    let span = match unit {
        'd' => n.days(),
        'w' => n.weeks(),
        'm' => n.months(),
        'y' => n.years(),
        _ => return None,
    };
    today.checked_add(span).ok()
}

/// Strict `YYYY-MM-DD`. jiff's own parser also accepts forms like
/// `20261020` and `+002026-10-20`, so the shape is checked by hand.
fn calendar_date(text: &str) -> Option<Date> {
    let bytes = text.as_bytes();
    let shape_ok = bytes.len() == 10
        && bytes.iter().enumerate().all(|(i, &b)| match i {
            4 | 7 => b == b'-',
            _ => b.is_ascii_digit(),
        });
    if !shape_ok {
        return None;
    }
    let number = |range: std::ops::Range<usize>| text[range].parse::<i16>().ok();
    let year = number(0..4)?;
    let month = i8::try_from(number(5..7)?).ok()?;
    let day = i8::try_from(number(8..10)?).ok()?;
    Date::new(year, month, day).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::ToSpan;

    fn d(s: &str) -> Date {
        s.parse().unwrap()
    }

    /// A Friday.
    fn today() -> Date {
        d("2026-10-09")
    }

    fn check(cases: &[(&str, &str)], today: Date) {
        for &(input, expected) in cases {
            assert_eq!(parse_date(input, today), Some(d(expected)), "{input:?}");
        }
    }

    #[test]
    fn today_and_tomorrow() {
        check(
            &[
                ("today", "2026-10-09"),
                ("tod", "2026-10-09"),
                ("TODAY", "2026-10-09"),
                ("Tod", "2026-10-09"),
                ("tomorrow", "2026-10-10"),
                ("tom", "2026-10-10"),
                ("TOM", "2026-10-10"),
            ],
            today(),
        );
    }

    #[test]
    fn abbreviated_weekdays() {
        check(
            &[
                ("tues", "2026-10-13"),
                ("TUES", "2026-10-13"),
                ("weds", "2026-10-14"),
                ("thur", "2026-10-15"),
                ("thurs", "2026-10-15"),
                ("Thurs", "2026-10-15"),
            ],
            today(),
        );
    }

    #[test]
    fn weekdays_are_strictly_after_today() {
        check(
            &[
                ("fri", "2026-10-16"),
                ("friday", "2026-10-16"),
                ("FRI", "2026-10-16"),
                ("sat", "2026-10-10"),
                ("thu", "2026-10-15"),
                ("thursday", "2026-10-15"),
                ("mon", "2026-10-12"),
                ("Sunday", "2026-10-11"),
            ],
            today(),
        );
    }

    #[test]
    fn relative_spans() {
        check(
            &[
                ("+1d", "2026-10-10"),
                ("+2w", "2026-10-23"),
                ("+1m", "2026-11-09"),
                ("+1y", "2027-10-09"),
                ("+03d", "2026-10-12"),
                ("+999y", "3025-10-09"),
                ("+1D", "2026-10-10"),
            ],
            today(),
        );
    }

    #[test]
    fn months_and_years_clamp_to_the_month_end() {
        check(&[("+1m", "2026-02-28")], d("2026-01-31"));
        check(&[("+1m", "2028-02-29")], d("2028-01-31"));
        check(&[("+1y", "2029-02-28")], d("2028-02-29"));
    }

    #[test]
    fn every_count_for_every_unit() {
        let today = today();
        for n in 1..=999_i64 {
            let cases = [
                ('d', n.days()),
                ('w', n.weeks()),
                ('m', n.months()),
                ('y', n.years()),
            ];
            for (unit, span) in cases {
                let expected = today.checked_add(span).unwrap();
                assert_eq!(
                    parse_date(&format!("+{n}{unit}"), today),
                    Some(expected),
                    "+{n}{unit}"
                );
            }
        }
    }

    #[test]
    fn calendar_dates() {
        for date in ["2026-10-20", "2028-02-29", "0001-01-01", "9999-12-31"] {
            assert_eq!(parse_date(date, today()), Some(d(date)), "{date:?}");
        }
    }

    #[test]
    fn rejects_everything_else() {
        let bad = [
            "",
            "+",
            "+d",
            "+5",
            "+5x",
            "+0d",
            "+1000d",
            "++5d",
            "+-5d",
            "5d",
            "fr",
            "frid",
            "2026-02-30",
            "2026-13-01",
            "2026-2-3",
            "20261020",
            "+002026-10-20",
            "2026-10-20T00:00",
            "2026-1\u{ff10}-01",
            "none",
            "+5\u{e4}",
            "fr\u{fc}",
            " fri",
            "fri ",
            "+ 5d",
        ];
        for text in bad {
            assert_eq!(parse_date(text, today()), None, "{text:?}");
        }
    }

    #[test]
    fn overflow_past_year_9999_is_none() {
        assert_eq!(parse_date("+1y", d("9999-01-01")), None);
        for text in ["tom", "fri", "+1d", "+1m"] {
            assert_eq!(parse_date(text, d("9999-12-31")), None, "{text:?}");
        }
    }
}
