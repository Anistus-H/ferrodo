//! Where ferrodo gets the current time and today's date.
//!
//! Nothing in ferrodo calls the system clock directly. Code that needs "now"
//! or "today" asks a [`Clock`], so tests can pin the date with a
//! [`FixedClock`] and every date rule stays deterministic.
//!
//! "Today" is a civil date (no time, no timezone) in the user's local
//! timezone: due dates like `due:fri` are calendar days, not instants.

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime};

/// A source of the current instant and the current local date.
pub trait Clock {
    /// The current instant.
    fn now(&self) -> Timestamp;

    /// Today's date in this clock's timezone.
    fn today(&self) -> Date;
}

/// The real clock: the operating system's time and timezone.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        Timestamp::now()
    }

    fn today(&self) -> Date {
        // Uses the system timezone (the `TZ` variable, if set, wins).
        ZonedDateTime::now().date()
    }
}

/// A clock stopped at one instant, seen from one timezone.
///
/// Used by tests, and by the `fdo` binary when `FERRODO_NOW` is set.
#[derive(Debug, Clone)]
pub struct FixedClock {
    now: Timestamp,
    tz: TimeZone,
}

impl FixedClock {
    /// A clock that always reports `now`, with "today" taken in `tz`.
    #[must_use]
    pub fn new(now: Timestamp, tz: TimeZone) -> Self {
        Self { now, tz }
    }
}

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        self.now
    }

    fn today(&self) -> Date {
        self.now.to_zoned_datetime(self.tz.clone()).date()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::SignedDuration;
    use jiff::civil::date;

    fn ts(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    fn tz(name: &str) -> TimeZone {
        TimeZone::get(name).unwrap()
    }

    #[test]
    fn fixed_clock_returns_the_given_instant() {
        let clock = FixedClock::new(ts("2026-10-09T20:00:00Z"), TimeZone::UTC);
        assert_eq!(clock.now(), ts("2026-10-09T20:00:00Z"));
    }

    #[test]
    fn today_is_the_date_in_the_clocks_timezone() {
        // 20:00 UTC is already 01:30 the next day in India (UTC+05:30).
        let instant = ts("2026-10-09T20:00:00Z");
        assert_eq!(
            FixedClock::new(instant, TimeZone::UTC).today(),
            date(2026, 10, 9)
        );
        assert_eq!(
            FixedClock::new(instant, tz("Asia/Kolkata")).today(),
            date(2026, 10, 10)
        );
    }

    #[test]
    fn today_can_be_the_previous_day_west_of_utc() {
        // 02:00 UTC is still 22:00 the evening before in New York (UTC-04:00).
        let clock = FixedClock::new(ts("2026-10-10T02:00:00Z"), tz("America/New_York"));
        assert_eq!(clock.today(), date(2026, 10, 9));
    }

    #[test]
    fn system_clock_is_close_to_real_time() {
        let reported = SystemClock.now();
        let elapsed = Timestamp::now().duration_since(reported);
        assert!(
            elapsed >= SignedDuration::ZERO && elapsed < SignedDuration::from_secs(1),
            "system clock is off by {elapsed:?}"
        );
    }
}
