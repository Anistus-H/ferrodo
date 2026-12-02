//! The recurrence engine: when a recurring task is next due.
//!
//! A [`Recurrence`] defines a series of dates counted from its anchor
//! (k = 0, 1, 2, …), so the dates never drift:
//!
//! - `Nd` / `Nw`: the anchor plus k·N days or weeks;
//! - `Nm` / `Ny`: the anchor plus k·N months or years, with the day clamped
//!   to the end of a shorter month (an anchor of Jan 31 gives Feb 28, then
//!   Mar 31);
//! - `weekday` / `mon,thu`: every date on or after the anchor whose weekday
//!   is in the set.
//!
//! Dates are computed directly, never by stepping through the series, so an
//! old anchor costs nothing.

use jiff::civil::Date;
use jiff::{Span, ToSpan};

use crate::model::{Interval, RecurRule, Recurrence, Unit, WeekdaySet};

/// The first date of the series that is later than both `due` (the
/// occurrence just completed) and `today`, so missed occurrences are
/// skipped instead of piling up. `None` if that date would be after
/// 9999-12-31.
#[must_use]
pub fn next_due(recurrence: Recurrence, due: Date, today: Date) -> Option<Date> {
    let after = due.max(today);
    match recurrence.rule {
        RecurRule::Every(interval) => next_by_interval(recurrence.anchor, interval, after),
        RecurRule::On(days) => next_on_days(recurrence.anchor, days, after),
    }
}

/// The first date on or after the anchor, and later than `after`, whose
/// weekday is in the set: always within the next seven days.
fn next_on_days(anchor: Date, days: WeekdaySet, after: Date) -> Option<Date> {
    let start = anchor.max(after.tomorrow().ok()?);
    (0..7_i64)
        .map_while(|n| start.checked_add(n.days()).ok())
        .find(|date| days.contains(date.weekday()))
}

/// The first date of an interval series that is later than `after`.
fn next_by_interval(anchor: Date, interval: Interval, after: Date) -> Option<Date> {
    if after < anchor {
        return Some(anchor);
    }
    let count = i64::from(interval.count());
    match interval.unit() {
        Unit::Day => next_by_days(anchor, count, after),
        Unit::Week => next_by_days(anchor, count * 7, after),
        Unit::Month => next_by_months(anchor, count, after),
        Unit::Year => next_by_months(anchor, count * 12, after),
    }
}

/// Every `step` days from the anchor (`after` is not before the anchor).
fn next_by_days(anchor: Date, step: i64, after: Date) -> Option<Date> {
    let elapsed = i64::from((after - anchor).get_days());
    let k = elapsed / step + 1;
    let days = Span::new().try_days(k.checked_mul(step)?).ok()?;
    anchor.checked_add(days).ok()
}

/// Every `step` months from the anchor, each date computed from the anchor
/// so a clamped day (Jan 31 → Feb 28) doesn't carry over (`after` is not
/// before the anchor).
fn next_by_months(anchor: Date, step: i64, after: Date) -> Option<Date> {
    let months = |date: Date| i64::from(date.year()) * 12 + i64::from(date.month());
    // The last k whose month is not after `after`'s month; the next one is
    // in a later month, so it is the answer if this one is not.
    let k = (months(after) - months(anchor)) / step;
    let at = |k: i64| {
        let months = Span::new().try_months(k.checked_mul(step)?).ok()?;
        anchor.checked_add(months).ok()
    };
    match at(k)? {
        date if date > after => Some(date),
        _ => at(k + 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::Weekday::{
        self, Friday, Monday, Saturday, Sunday, Thursday, Tuesday, Wednesday,
    };
    use proptest::prelude::*;

    fn d(s: &str) -> Date {
        s.parse().unwrap()
    }

    fn every(count: u16, unit: Unit, anchor: &str) -> Recurrence {
        Recurrence {
            rule: RecurRule::Every(Interval::new(count, unit).unwrap()),
            anchor: d(anchor),
        }
    }

    fn on(days: &[Weekday], anchor: &str) -> Recurrence {
        Recurrence {
            rule: RecurRule::On(WeekdaySet::from_days(days.iter().copied()).unwrap()),
            anchor: d(anchor),
        }
    }

    fn weekdays(anchor: &str) -> Recurrence {
        Recurrence {
            rule: RecurRule::On(WeekdaySet::WEEKDAYS),
            anchor: d(anchor),
        }
    }

    fn next(recurrence: Recurrence, due: &str, today: &str) -> Option<Date> {
        next_due(recurrence, d(due), d(today))
    }

    /// The dates after `start`, each one completed early (today = the
    /// anchor), so every result is the next date of the series.
    fn chain(recurrence: Recurrence, start: &str, count: usize) -> Vec<Date> {
        let mut due = d(start);
        (0..count)
            .map(|_| {
                due = next_due(recurrence, due, recurrence.anchor).unwrap();
                due
            })
            .collect()
    }

    fn dates(list: &[&str]) -> Vec<Date> {
        list.iter().map(|s| d(s)).collect()
    }

    #[test]
    fn daily() {
        let rec = every(1, Unit::Day, "2026-10-01");
        assert_eq!(next(rec, "2026-10-09", "2026-10-09"), Some(d("2026-10-10")));
    }

    #[test]
    fn weekly_on_time_early_and_late() {
        let rec = every(1, Unit::Week, "2026-10-02");
        assert_eq!(next(rec, "2026-10-09", "2026-10-09"), Some(d("2026-10-16")));
        assert_eq!(next(rec, "2026-10-09", "2026-10-07"), Some(d("2026-10-16")));
        // Three weeks late: the missed ones are skipped.
        assert_eq!(next(rec, "2026-10-09", "2026-10-30"), Some(d("2026-11-06")));
        assert_eq!(next(rec, "2026-10-09", "2026-10-31"), Some(d("2026-11-06")));
    }

    #[test]
    fn two_weeks() {
        let rec = every(2, Unit::Week, "2026-10-02");
        assert_eq!(next(rec, "2026-10-02", "2026-10-09"), Some(d("2026-10-16")));
        assert_eq!(next(rec, "2026-10-02", "2026-10-16"), Some(d("2026-10-30")));
    }

    #[test]
    fn month_end_over_13_months() {
        let rec = every(1, Unit::Month, "2026-01-31");
        assert_eq!(
            chain(rec, "2026-01-31", 13),
            dates(&[
                "2026-02-28",
                "2026-03-31",
                "2026-04-30",
                "2026-05-31",
                "2026-06-30",
                "2026-07-31",
                "2026-08-31",
                "2026-09-30",
                "2026-10-31",
                "2026-11-30",
                "2026-12-31",
                "2027-01-31",
                "2027-02-28",
            ])
        );
    }

    #[test]
    fn quarterly_from_the_30th() {
        let rec = every(3, Unit::Month, "2026-11-30");
        assert_eq!(
            chain(rec, "2026-11-30", 2),
            dates(&["2027-02-28", "2027-05-30"])
        );
    }

    #[test]
    fn leap_day_yearly() {
        let rec = every(1, Unit::Year, "2028-02-29");
        assert_eq!(
            chain(rec, "2028-02-29", 4),
            dates(&["2029-02-28", "2030-02-28", "2031-02-28", "2032-02-29"])
        );
    }

    #[test]
    fn a_due_date_before_the_anchor() {
        let rec = every(1, Unit::Week, "2026-10-09");
        assert_eq!(next(rec, "2026-10-01", "2026-10-01"), Some(d("2026-10-09")));
    }

    #[test]
    fn an_off_series_due_date() {
        // Edited to a Sunday; the series stays on Fridays.
        let rec = every(1, Unit::Week, "2026-10-02");
        assert_eq!(next(rec, "2026-10-11", "2026-10-10"), Some(d("2026-10-16")));
    }

    #[test]
    fn an_ancient_anchor_is_computed_directly() {
        let daily = every(1, Unit::Day, "0001-01-01");
        assert_eq!(
            next(daily, "2026-10-09", "2026-10-09"),
            Some(d("2026-10-10"))
        );
        let yearly = every(1, Unit::Year, "0001-03-01");
        assert_eq!(
            next(yearly, "2026-10-09", "2026-10-09"),
            Some(d("2027-03-01"))
        );
    }

    #[test]
    fn the_series_ends_at_year_9999() {
        let cases = [
            (every(1, Unit::Day, "9999-12-31"), "9999-12-31"),
            (every(1, Unit::Year, "9999-06-01"), "9999-06-01"),
            // 9000 + 999 years is 9999-01-01, still valid; 9001 is not.
            (every(999, Unit::Year, "9001-01-01"), "9001-01-01"),
            (every(999, Unit::Month, "9950-01-01"), "9950-01-01"),
        ];
        for (rec, due) in cases {
            assert_eq!(next(rec, due, due), None, "{rec:?}");
        }
        // 9999-12-31 is a Friday: no weekday comes after it.
        assert_eq!(
            next(weekdays("9999-12-01"), "9999-12-31", "9999-12-31"),
            None
        );
        assert_eq!(
            next(on(&[Sunday], "9999-12-01"), "9999-12-27", "9999-12-27"),
            None
        );
        let long = every(999, Unit::Day, "2026-10-09");
        assert_eq!(
            next(long, "2026-10-09", "2026-10-09"),
            Some(d("2029-07-04"))
        );
    }

    #[test]
    fn dates_far_outside_the_app_s_range_never_panic() {
        // Only years 0000–9999 are ever stored, but any `Date` is accepted:
        // spans past jiff's limits give `None` instead of panicking.
        let far = "-009999-01-01"; // Date::MIN
        for rec in [
            every(999, Unit::Day, far),
            every(999, Unit::Week, far),
            every(1, Unit::Month, far),
            every(1, Unit::Year, far),
            every(999, Unit::Year, far),
        ] {
            for due in ["9999-01-01", "9999-12-01"] {
                let next = next(rec, due, due);
                assert!(next.is_none_or(|date| date > d(due)), "{rec:?} {due}");
            }
        }
    }

    #[test]
    fn weekday_skips_the_weekend() {
        let rec = weekdays("2026-10-05");
        assert_eq!(next(rec, "2026-10-09", "2026-10-09"), Some(d("2026-10-12")));
        assert_eq!(next(rec, "2026-10-08", "2026-10-07"), Some(d("2026-10-09")));
    }

    #[test]
    fn mon_thu() {
        let rec = on(&[Monday, Thursday], "2026-10-05");
        assert_eq!(next(rec, "2026-10-12", "2026-10-12"), Some(d("2026-10-15")));
        assert_eq!(next(rec, "2026-10-15", "2026-10-15"), Some(d("2026-10-19")));
    }

    #[test]
    fn an_anchor_not_in_the_set() {
        // A Wednesday anchor for a Monday/Thursday task.
        let rec = on(&[Monday, Thursday], "2026-10-07");
        assert_eq!(next(rec, "2026-10-07", "2026-10-06"), Some(d("2026-10-08")));
    }

    #[test]
    fn a_due_date_before_the_anchor_with_weekdays() {
        let rec = on(&[Monday, Thursday], "2026-10-07");
        assert_eq!(next(rec, "2026-10-01", "2026-10-01"), Some(d("2026-10-08")));
    }

    #[test]
    fn weekday_three_weeks_late() {
        let rec = weekdays("2026-10-05");
        assert_eq!(next(rec, "2026-10-09", "2026-10-31"), Some(d("2026-11-02")));
    }

    /// The obvious, slow answer: walk the series from the anchor.
    fn stepped(recurrence: Recurrence, due: Date, today: Date) -> Option<Date> {
        let after = due.max(today);
        let anchor = recurrence.anchor;
        match recurrence.rule {
            RecurRule::Every(interval) => {
                let n = i64::from(interval.count());
                (0_i64..)
                    .map(|k| match interval.unit() {
                        Unit::Day => anchor.checked_add((k * n).days()),
                        Unit::Week => anchor.checked_add((k * n * 7).days()),
                        Unit::Month => anchor.checked_add((k * n).months()),
                        Unit::Year => anchor.checked_add((k * n * 12).months()),
                    })
                    .map_while(Result::ok)
                    .find(|date| *date > after)
            }
            RecurRule::On(days) => std::iter::successors(Some(anchor), |date| date.tomorrow().ok())
                .find(|date| *date > after && days.contains(date.weekday())),
        }
    }

    fn rules() -> impl Strategy<Value = RecurRule> {
        let unit = prop_oneof![
            Just(Unit::Day),
            Just(Unit::Week),
            Just(Unit::Month),
            Just(Unit::Year),
        ];
        let all = [
            Monday, Tuesday, Wednesday, Thursday, Friday, Saturday, Sunday,
        ];
        prop_oneof![
            (1_u16..=40, unit).prop_map(|(n, u)| RecurRule::Every(Interval::new(n, u).unwrap())),
            (1_u8..=127).prop_map(move |bits| {
                let days = (0..7).filter(|i| bits & (1 << i) != 0).map(|i| all[i]);
                RecurRule::On(WeekdaySet::from_days(days).unwrap())
            }),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn matches_stepping_from_the_anchor(
            rule in rules(),
            anchor in 0_i64..=36_889,
            due in 0_i64..=800,
            today in -30_i64..=1200,
        ) {
            let anchor = d("2000-01-01").checked_add(anchor.days()).unwrap();
            let recurrence = Recurrence { rule, anchor };
            let due = anchor.checked_add(due.days()).unwrap();
            let today = anchor.checked_add(today.days()).unwrap();
            prop_assert_eq!(
                next_due(recurrence, due, today),
                stepped(recurrence, due, today),
                "{:?} due {} today {}", recurrence, due, today
            );
        }
    }
}
