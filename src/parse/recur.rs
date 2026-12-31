//! Recurrence rules as the user types them: `week`, `2w`, `weekday`,
//! `Thu,monday`.

use crate::model::{Interval, RecurRule, Unit, WeekdaySet};

use super::{count, weekday};

/// Reads a recurrence rule. Matching ignores ASCII case.
///
/// | Input | Result |
/// |---|---|
/// | `day`, `week`, `month`, `year` | every 1 of that unit |
/// | `Nd`, `Nw`, `Nm`, `Ny` (N = 1–999) | every N units |
/// | `weekday`, `weekdays` | Monday to Friday |
/// | comma-separated day names (short, full, or `tues`/`weds`/`thur`/`thurs`), any order | those weekdays |
///
/// Repeated days count once, and a list of exactly Monday to Friday is the
/// same rule as `weekday`. Every canonical form ([`RecurRule`]'s `Display`)
/// reads back to the same rule.
#[must_use]
pub fn parse_rule(text: &str) -> Option<RecurRule> {
    let text = text.to_ascii_lowercase();
    let every = |count, unit| Interval::new(count, unit).map(RecurRule::Every);
    match text.as_str() {
        "day" => every(1, Unit::Day),
        "week" => every(1, Unit::Week),
        "month" => every(1, Unit::Month),
        "year" => every(1, Unit::Year),
        "weekday" | "weekdays" => Some(RecurRule::On(WeekdaySet::WEEKDAYS)),
        _ if text.starts_with(|c: char| c.is_ascii_digit()) => {
            let unit = match text.chars().last()? {
                'd' => Unit::Day,
                'w' => Unit::Week,
                'm' => Unit::Month,
                'y' => Unit::Year,
                _ => return None,
            };
            // The unit is an ASCII letter, so dropping one byte is safe.
            every(count(&text[..text.len() - 1])?, unit)
        }
        _ => {
            let days = text.split(',').map(weekday).collect::<Option<Vec<_>>>()?;
            WeekdaySet::from_days(days).map(RecurRule::On)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::Weekday;

    fn check(cases: &[(&str, &str)]) {
        for &(input, expected) in cases {
            let rule = parse_rule(input).map(|rule| rule.to_string());
            assert_eq!(rule.as_deref(), Some(expected), "{input:?}");
        }
    }

    #[test]
    fn abbreviations_in_rules() {
        check(&[
            ("weekdays", "weekday"),
            ("WEEKDAYS", "weekday"),
            ("tues,thurs", "tue,thu"),
            ("weds,thur", "wed,thu"),
            ("tues,thu", "tue,thu"),
        ]);
    }

    #[test]
    fn unit_words() {
        check(&[
            ("day", "1d"),
            ("week", "1w"),
            ("month", "1m"),
            ("year", "1y"),
            ("WEEK", "1w"),
        ]);
    }

    #[test]
    fn counted_units() {
        check(&[
            ("2w", "2w"),
            ("02w", "2w"),
            ("999d", "999d"),
            ("10M", "10m"),
            ("3Y", "3y"),
        ]);
    }

    #[test]
    fn weekday_word() {
        check(&[("weekday", "weekday"), ("WEEKDAY", "weekday")]);
    }

    #[test]
    fn day_lists() {
        check(&[
            ("Thu,monday", "mon,thu"),
            ("sun,sat", "sat,sun"),
            ("mon,mon", "mon"),
            ("fri,thu,wed,tue,mon", "weekday"),
            ("sun,sat,fri,thu,wed,tue,mon", "mon,tue,wed,thu,fri,sat,sun"),
            ("FRIDAY", "fri"),
        ]);
    }

    #[test]
    fn canonical_forms_round_trip() {
        for unit in [Unit::Day, Unit::Week, Unit::Month, Unit::Year] {
            for count in 1..=999 {
                let rule = RecurRule::Every(Interval::new(count, unit).unwrap());
                assert_eq!(parse_rule(&rule.to_string()), Some(rule), "{rule}");
            }
        }
        for bits in 1..=0b111_1111_u8 {
            let days = (0..7)
                .filter(|i| bits & (1 << i) != 0)
                .map(|i| Weekday::from_monday_zero_offset(i).unwrap());
            let rule = RecurRule::On(WeekdaySet::from_days(days).unwrap());
            assert_eq!(parse_rule(&rule.to_string()), Some(rule), "{rule}");
        }
    }

    #[test]
    fn rejects_everything_else() {
        let bad = [
            "",
            "0w",
            "1000w",
            "+2w",
            "2",
            "w",
            "2x",
            "2ww",
            "days",
            "mon,,thu",
            "mon,",
            ",mon",
            "mon, thu",
            " mon",
            "mon,weekday",
            "mon,2w",
            "week,mon",
            "today",
            "m\u{f6}n",
            "2w\u{e4}",
        ];
        for text in bad {
            assert_eq!(parse_rule(text), None, "{text:?}");
        }
    }
}
