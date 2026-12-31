//! Where ferrodo gets the current time and today's date.
//!
//! Nothing in ferrodo calls the system clock directly. Code that needs "now"
//! or "today" asks a [`Clock`], so tests can pin the date with a
//! [`FixedClock`] and every date rule stays deterministic.
//!
//! "Today" is a civil date (no time, no timezone) in the user's local
//! timezone: due dates like `due:fri` are calendar days, not instants.

use std::ffi::OsString;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{RoundMode, Timestamp, TimestampRound, Unit, ZonedDateTime};

use crate::{Error, Result};

/// Hidden environment variable that pins the clock (for tests).
const NOW_VAR: &str = "FERRODO_NOW";

/// The hint shown when [`NOW_VAR`] cannot be parsed.
const NOW_EXPECTED: &str = "use an RFC 3339 timestamp, e.g. 2026-10-09T10:00:00Z";

/// A source of the current instant and the current local date.
///
/// `Debug + Send + Sync` are required so a `Box<dyn Clock>` can sit inside
/// structs that derive `Debug` and be shared with other threads.
pub trait Clock: std::fmt::Debug + Send + Sync {
    /// The current instant.
    fn now(&self) -> Timestamp;

    /// Today's date in this clock's timezone.
    fn today(&self) -> Date;

    /// "Now" and "today" from one reading of the clock, with `now` truncated
    /// to milliseconds (the precision timestamps are stored with). Each
    /// command takes one moment, so its "now" and "today" can never fall on
    /// different sides of midnight.
    fn moment(&self) -> Moment;
}

/// One reading of a [`Clock`]: the instant and the local date at it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    /// The current instant, truncated to milliseconds.
    pub now: Timestamp,
    /// The local civil date at `now`.
    pub today: Date,
}

/// Drops the sub-millisecond part of a timestamp.
pub(crate) fn truncate_to_millis(t: Timestamp) -> Timestamp {
    let millis = TimestampRound::new()
        .smallest(Unit::Millisecond)
        .mode(RoundMode::Trunc);
    // Truncating to a coarser unit cannot overflow.
    t.round(millis).unwrap_or(t)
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
    fn moment(&self) -> Moment {
        let zoned = ZonedDateTime::now();
        Moment {
            now: truncate_to_millis(zoned.timestamp()),
            today: zoned.date(),
        }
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
    fn moment(&self) -> Moment {
        Moment {
            now: truncate_to_millis(self.now),
            today: self.today(),
        }
    }
}

/// The clock the `fdo` binary should use.
///
/// Normally this is the [`SystemClock`]. If the hidden `FERRODO_NOW`
/// variable holds an RFC 3339 timestamp (e.g. `2026-10-09T10:00:00Z`), the
/// clock is fixed at that instant, with "today" taken in the system
/// timezone. An empty value counts as unset.
///
/// The value is read with jiff's timestamp parser, which also accepts some
/// forms beyond strict RFC 3339 (such as a space instead of `T`). A trailing
/// `[zone]` annotation is ignored: to change "today", set `TZ` instead.
///
/// # Errors
///
/// [`Error::InvalidEnv`] if `FERRODO_NOW` is set but is not a valid timestamp.
pub fn from_env() -> Result<Box<dyn Clock>> {
    from_value(std::env::var_os(NOW_VAR))
}

/// [`from_env`] with the variable's value passed in, so tests don't have to
/// change the process environment.
fn from_value(value: Option<OsString>) -> Result<Box<dyn Clock>> {
    let Some(value) = value.filter(|v| !v.is_empty()) else {
        return Ok(Box::new(SystemClock));
    };
    let parsed = value.to_str().and_then(|s| s.parse::<Timestamp>().ok());
    match parsed {
        Some(now) => Ok(Box::new(FixedClock::new(now, TimeZone::system()))),
        None => Err(Error::InvalidEnv {
            var: NOW_VAR,
            value: value.to_string_lossy().into_owned(),
            expected: NOW_EXPECTED,
        }),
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

    /// A timezone from a POSIX TZ rule, so tests don't need the system's
    /// timezone database (build sandboxes often have none). Note the POSIX
    /// sign is inverted: `IST-5:30` means UTC+05:30.
    fn tz(posix_rule: &str) -> TimeZone {
        TimeZone::posix(posix_rule).unwrap()
    }

    /// India: UTC+05:30 all year.
    const KOLKATA: &str = "IST-5:30";
    /// US Eastern: UTC-05:00, UTC-04:00 in summer (same rules as `America/New_York`).
    const NEW_YORK: &str = "EST5EDT,M3.2.0,M11.1.0";

    #[test]
    fn moment_truncates_now_to_milliseconds() {
        let clock = FixedClock::new(ts("2026-10-09T10:00:00.123456Z"), TimeZone::UTC);
        assert_eq!(
            clock.moment(),
            Moment {
                now: ts("2026-10-09T10:00:00.123Z"),
                today: date(2026, 10, 9),
            }
        );
    }

    #[test]
    fn moment_takes_today_from_the_same_instant() {
        // UTC-05:00 all year: 05:00 UTC is local midnight.
        let before = FixedClock::new(ts("2026-10-10T04:59:59.999Z"), tz("EST5"));
        let after = FixedClock::new(ts("2026-10-10T05:00:00.000Z"), tz("EST5"));
        assert_eq!(before.moment().today, date(2026, 10, 9));
        assert_eq!(after.moment().today, date(2026, 10, 10));
    }

    #[test]
    fn system_moment_is_now_in_whole_milliseconds() {
        let moment = SystemClock.moment();
        assert_eq!(moment.now.subsec_nanosecond() % 1_000_000, 0);
        let drift = Timestamp::now().duration_since(moment.now);
        assert!(drift.abs() < SignedDuration::from_secs(5), "{drift:?}");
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
            FixedClock::new(instant, tz(KOLKATA)).today(),
            date(2026, 10, 10)
        );
    }

    #[test]
    fn today_can_be_the_previous_day_west_of_utc() {
        // 02:00 UTC is still 22:00 the evening before in New York (UTC-04:00).
        let clock = FixedClock::new(ts("2026-10-10T02:00:00Z"), tz(NEW_YORK));
        assert_eq!(clock.today(), date(2026, 10, 9));
    }

    fn assert_close_to_real_time(clock: &dyn Clock) {
        let reported = clock.now();
        let elapsed = Timestamp::now().duration_since(reported);
        assert!(
            elapsed >= SignedDuration::ZERO && elapsed < SignedDuration::from_secs(1),
            "clock is off from real time by {elapsed:?}"
        );
    }

    #[test]
    fn boxed_clocks_can_be_debugged_and_shared_across_threads() {
        // Compiles only if every `Box<dyn Clock>` is Debug + Send + Sync,
        // so structs holding one can derive Debug and move between threads.
        fn assert_bounds<T: std::fmt::Debug + Send + Sync + ?Sized>(_: &T) {}
        let clock: Box<dyn Clock> = Box::new(SystemClock);
        assert_bounds(&clock);
        assert_eq!(format!("{clock:?}"), "SystemClock");
    }

    #[test]
    fn system_clock_is_close_to_real_time() {
        assert_close_to_real_time(&SystemClock);
    }

    // ---- FERRODO_NOW --------------------------------------------------------

    /// The variable as `std::env::var_os` would return it when set to `s`.
    #[expect(
        clippy::unnecessary_wraps,
        reason = "mirrors the Option that std::env::var_os returns"
    )]
    fn value(s: &str) -> Option<OsString> {
        Some(s.into())
    }

    /// Runs `from_value` and returns the `(var, value)` of the `InvalidEnv`
    /// error it must produce; panics on success or on any other error.
    fn rejected(input: Option<OsString>) -> (&'static str, String) {
        let Err(err) = from_value(input) else {
            panic!("expected the value to be rejected");
        };
        assert_eq!(err.exit_code(), 1);
        let Error::InvalidEnv { var, value, .. } = err else {
            panic!("expected InvalidEnv, got {err:?}");
        };
        (var, value)
    }

    #[test]
    fn unset_uses_the_system_clock() {
        assert_close_to_real_time(from_value(None).unwrap().as_ref());
    }

    #[test]
    fn empty_value_uses_the_system_clock() {
        assert_close_to_real_time(from_value(value("")).unwrap().as_ref());
    }

    #[test]
    fn rfc3339_value_fixes_the_clock() {
        let clock = from_value(value("2026-10-09T10:00:00Z")).unwrap();
        assert_eq!(clock.now(), ts("2026-10-09T10:00:00Z"));
    }

    #[test]
    fn offset_is_respected() {
        let clock = from_value(value("2026-10-09T23:30:00-05:00")).unwrap();
        assert_eq!(clock.now(), ts("2026-10-10T04:30:00Z"));
    }

    #[test]
    fn garbage_is_rejected_with_a_hint() {
        assert_eq!(
            rejected(value("yesterday")),
            ("FERRODO_NOW", "yesterday".to_string())
        );
        let Err(err) = from_value(value("yesterday")) else {
            panic!("expected the value to be rejected");
        };
        assert!(
            err.report()
                .ends_with("\nhint: use an RFC 3339 timestamp, e.g. 2026-10-09T10:00:00Z"),
            "{}",
            err.report()
        );
    }

    #[test]
    fn date_only_is_rejected() {
        assert_eq!(rejected(value("2026-10-09")).1, "2026-10-09");
    }

    #[test]
    fn missing_offset_is_rejected() {
        assert_eq!(
            rejected(value("2026-10-09T10:00:00")).1,
            "2026-10-09T10:00:00"
        );
    }

    #[test]
    fn whitespace_is_not_trimmed() {
        assert_eq!(
            rejected(value(" 2026-10-09T10:00:00Z")).1,
            " 2026-10-09T10:00:00Z"
        );
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_is_rejected_and_shown_lossily() {
        use std::os::unix::ffi::OsStringExt;
        let bytes = OsString::from_vec(vec![b'f', 0xff]);
        assert_eq!(rejected(Some(bytes)).1, "f\u{FFFD}");
    }
}
