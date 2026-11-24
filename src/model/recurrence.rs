//! Recurrence rules (`every:2w`, `every:weekday`, `every:mon,thu`).
//!
//! A rule has one canonical text form, which is what the database stores:
//! `1d`, `2w`, `1m`, `1y`, `weekday`, or lowercase three-letter day names
//! joined by commas, Monday first (`mon,thu`). [`RecurRule`]'s `Display`
//! writes it and [`RecurRule::from_canonical`] reads it back. Friendlier
//! input (`every:week`, `every:Thu,Mon`) is the task parser's job.

use std::fmt;

use jiff::civil::Date;
use jiff::civil::Weekday::{self, Friday, Monday, Saturday, Sunday, Thursday, Tuesday, Wednesday};

/// The largest repeat count, as in `every:999d`.
const MAX_COUNT: u16 = 999;

/// The days of the week, Monday first. A day's index is its bit in a
/// [`WeekdaySet`].
const DAYS: [Weekday; 7] = [
    Monday, Tuesday, Wednesday, Thursday, Friday, Saturday, Sunday,
];

/// The calendar unit of an [`Interval`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Unit {
    /// `d`
    Day,
    /// `w`
    Week,
    /// `m`
    Month,
    /// `y`
    Year,
}

impl Unit {
    /// The letter used in the canonical form.
    fn letter(self) -> char {
        match self {
            Self::Day => 'd',
            Self::Week => 'w',
            Self::Month => 'm',
            Self::Year => 'y',
        }
    }

    /// The unit written as `letter` in the canonical form.
    fn from_letter(letter: char) -> Option<Self> {
        match letter {
            'd' => Some(Self::Day),
            'w' => Some(Self::Week),
            'm' => Some(Self::Month),
            'y' => Some(Self::Year),
            _ => None,
        }
    }
}

/// "Every N units", with N from 1 to 999.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Interval {
    count: u16,
    unit: Unit,
}

impl Interval {
    /// Every `count` `unit`s; `None` unless `count` is 1 to 999.
    #[must_use]
    pub fn new(count: u16, unit: Unit) -> Option<Self> {
        (1..=MAX_COUNT)
            .contains(&count)
            .then_some(Self { count, unit })
    }

    /// How many units between occurrences.
    #[must_use]
    pub fn count(self) -> u16 {
        self.count
    }

    /// The calendar unit.
    #[must_use]
    pub fn unit(self) -> Unit {
        self.unit
    }
}

/// A non-empty set of days of the week.
///
/// Stored as 7 bits, one per day (bit 0 is Monday).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WeekdaySet(u8);

impl WeekdaySet {
    /// Monday to Friday, written `weekday` in the canonical form.
    pub const WEEKDAYS: Self = Self(0b001_1111);

    /// The set of the given days (duplicates are fine); `None` if there are
    /// no days at all.
    #[must_use]
    pub fn from_days(days: impl IntoIterator<Item = Weekday>) -> Option<Self> {
        let bits = days.into_iter().fold(0, |bits, day| bits | bit(day));
        (bits != 0).then_some(Self(bits))
    }

    /// Whether `day` is in the set.
    #[must_use]
    pub fn contains(self, day: Weekday) -> bool {
        self.0 & bit(day) != 0
    }

    /// The days in the set, Monday first.
    pub fn iter(self) -> impl Iterator<Item = Weekday> {
        DAYS.into_iter().filter(move |&day| self.contains(day))
    }
}

/// The bit that stands for `day` in a [`WeekdaySet`].
fn bit(day: Weekday) -> u8 {
    1 << day.to_monday_zero_offset()
}

/// The three-letter lowercase name of `day`.
fn short_name(day: Weekday) -> &'static str {
    match day {
        Monday => "mon",
        Tuesday => "tue",
        Wednesday => "wed",
        Thursday => "thu",
        Friday => "fri",
        Saturday => "sat",
        Sunday => "sun",
    }
}

/// The day whose three-letter lowercase name is `name`.
fn from_short_name(name: &str) -> Option<Weekday> {
    DAYS.into_iter().find(|&day| short_name(day) == name)
}

/// When a recurring task repeats.
///
/// Every rule has exactly one canonical text form, which is what the
/// database stores. `Display` writes it and [`RecurRule::from_canonical`]
/// reads it back:
///
/// | Rule | Canonical form |
/// |---|---|
/// | every N days, weeks, months, years (N = 1–999) | `1d`, `2w`, `1m`, `999y` |
/// | Monday to Friday | `weekday` |
/// | other day sets | lowercase three-letter names, Monday first: `mon,thu` |
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RecurRule {
    /// Every N days, weeks, months or years (`every:2w`).
    Every(Interval),
    /// On certain days of the week (`every:weekday`, `every:mon,thu`).
    On(WeekdaySet),
}

impl RecurRule {
    /// Reads a rule in exactly the canonical form that `Display` writes.
    ///
    /// Anything else gives `None`: uppercase, spaces, leading zeros, days out
    /// of order or repeated, and `mon,tue,wed,thu,fri` (whose canonical form
    /// is `weekday`).
    #[must_use]
    pub fn from_canonical(text: &str) -> Option<Self> {
        if text == "weekday" {
            return Some(Self::On(WeekdaySet::WEEKDAYS));
        }
        if text.starts_with(|c: char| c.is_ascii_digit()) {
            parse_interval(text).map(Self::Every)
        } else {
            parse_day_list(text).map(Self::On)
        }
    }
}

/// Parses `<count><unit letter>`, e.g. `2w`.
fn parse_interval(text: &str) -> Option<Interval> {
    let letter = text.chars().last()?;
    let digits = &text[..text.len() - letter.len_utf8()];
    let canonical_number = !digits.is_empty()
        && !digits.starts_with('0')
        && digits.chars().all(|c| c.is_ascii_digit());
    if !canonical_number {
        return None;
    }
    Interval::new(digits.parse().ok()?, Unit::from_letter(letter)?)
}

/// Parses comma-separated day names in strictly increasing order, e.g.
/// `mon,thu`.
fn parse_day_list(text: &str) -> Option<WeekdaySet> {
    let mut bits = 0;
    let mut previous: Option<u8> = None;
    for name in text.split(',') {
        let day_bit = bit(from_short_name(name)?);
        if previous.is_some_and(|prev| day_bit <= prev) {
            return None; // out of order or repeated
        }
        previous = Some(day_bit);
        bits |= day_bit;
    }
    let set = WeekdaySet(bits);
    // Mon–Fri has its own canonical form, `weekday`.
    (set != WeekdaySet::WEEKDAYS).then_some(set)
}

/// Writes the canonical form (see [`RecurRule`]).
impl fmt::Display for RecurRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Every(interval) => write!(f, "{}{}", interval.count, interval.unit.letter()),
            Self::On(set) if *set == WeekdaySet::WEEKDAYS => f.write_str("weekday"),
            Self::On(set) => {
                for (i, day) in set.iter().enumerate() {
                    if i > 0 {
                        f.write_str(",")?;
                    }
                    f.write_str(short_name(day))?;
                }
                Ok(())
            }
        }
    }
}

/// A recurrence rule and the date its series is computed from.
///
/// The anchor is the task's due date when the rule was set, so later dates
/// don't drift (a monthly task anchored on Jan 31 lands on Feb 28, then
/// Mar 31).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Recurrence {
    /// When the task repeats.
    pub rule: RecurRule,
    /// The date the series is computed from.
    pub anchor: Date,
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::Weekday::{Friday, Monday, Thursday, Tuesday, Wednesday};

    const UNITS: [Unit; 4] = [Unit::Day, Unit::Week, Unit::Month, Unit::Year];

    fn every(count: u16, unit: Unit) -> RecurRule {
        RecurRule::Every(Interval::new(count, unit).unwrap())
    }

    fn on(days: &[Weekday]) -> RecurRule {
        RecurRule::On(WeekdaySet::from_days(days.iter().copied()).unwrap())
    }

    /// The set whose bit `i` (Monday = 0) is set exactly when bit `i` of
    /// `bits` is set.
    fn set_from_bits(bits: u8) -> WeekdaySet {
        let days = (0..7)
            .filter(|i| bits & (1 << i) != 0)
            .map(|i| Weekday::from_monday_zero_offset(i).unwrap());
        WeekdaySet::from_days(days).unwrap()
    }

    #[test]
    fn interval_bounds() {
        assert_eq!(Interval::new(0, Unit::Day), None);
        assert!(Interval::new(1, Unit::Day).is_some());
        assert!(Interval::new(999, Unit::Year).is_some());
        assert_eq!(Interval::new(1000, Unit::Day), None);
    }

    #[test]
    fn interval_getters() {
        let interval = Interval::new(2, Unit::Week).unwrap();
        assert_eq!(interval.count(), 2);
        assert_eq!(interval.unit(), Unit::Week);
    }

    #[test]
    fn empty_weekday_set_is_rejected() {
        assert_eq!(WeekdaySet::from_days([]), None);
    }

    #[test]
    fn weekday_set_iterates_monday_first() {
        let set = WeekdaySet::from_days([Thursday, Monday]).unwrap();
        assert_eq!(set.iter().collect::<Vec<_>>(), [Monday, Thursday]);
        assert!(set.contains(Thursday));
        assert!(!set.contains(Friday));
    }

    #[test]
    fn weekdays_constant_is_monday_to_friday() {
        assert_eq!(
            WeekdaySet::WEEKDAYS.iter().collect::<Vec<_>>(),
            [Monday, Tuesday, Wednesday, Thursday, Friday]
        );
    }

    #[test]
    fn display_is_the_canonical_form() {
        let all_seven = set_from_bits(0b111_1111);
        for (rule, text) in [
            (every(1, Unit::Day), "1d"),
            (every(2, Unit::Week), "2w"),
            (every(1, Unit::Month), "1m"),
            (every(999, Unit::Year), "999y"),
            (RecurRule::On(WeekdaySet::WEEKDAYS), "weekday"),
            (on(&[Thursday, Monday]), "mon,thu"),
            (RecurRule::On(all_seven), "mon,tue,wed,thu,fri,sat,sun"),
            (
                on(&[Friday, Thursday, Wednesday, Tuesday, Monday]),
                "weekday",
            ),
        ] {
            assert_eq!(rule.to_string(), text);
        }
    }

    #[test]
    fn from_canonical_rejects_non_canonical_text() {
        for text in [
            "",
            "0d",
            "1000d",
            "01d",
            "2W",
            "d",
            "1x",
            "1dd",
            " 1d",
            "1d ",
            "thu,mon",
            "mon,,thu",
            "mon,mon",
            "monday",
            "Mon",
            "mon, thu",
            "mon,tue,wed,thu,fri",
            "weekdays",
            ",mon",
            "mon,",
        ] {
            assert_eq!(RecurRule::from_canonical(text), None, "{text:?}");
        }
    }

    #[test]
    fn every_valid_rule_round_trips() {
        let intervals = UNITS
            .into_iter()
            .flat_map(|unit| (1..=999).map(move |count| every(count, unit)));
        let weekday_sets = (1..=0b111_1111).map(|bits| RecurRule::On(set_from_bits(bits)));

        let mut checked = 0;
        for rule in intervals.chain(weekday_sets) {
            assert_eq!(
                RecurRule::from_canonical(&rule.to_string()),
                Some(rule),
                "{rule}"
            );
            checked += 1;
        }
        assert_eq!(checked, 999 * 4 + 127);
    }
}
