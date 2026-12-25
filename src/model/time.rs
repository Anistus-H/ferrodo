//! How timestamps are written as text, by the store and in JSON.

use jiff::{RoundMode, Timestamp, TimestampRound, Unit};

/// A timestamp as ferrodo writes it: RFC 3339 UTC, truncated to exactly
/// three fractional digits (`2026-10-06T09:15:02.123Z`).
#[must_use]
pub fn timestamp_text(t: Timestamp) -> String {
    let millis = TimestampRound::new()
        .smallest(Unit::Millisecond)
        .mode(RoundMode::Trunc);
    // Truncating to a coarser unit cannot overflow.
    let t = t.round(millis).unwrap_or(t);
    t.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_are_truncated_to_milliseconds() {
        let t = |s: &str| s.parse::<Timestamp>().unwrap();
        assert_eq!(
            timestamp_text(t("2026-10-09T10:00:00.123999999Z")),
            "2026-10-09T10:00:00.123Z"
        );
        assert_eq!(
            timestamp_text(t("2026-10-09T10:00:00Z")),
            "2026-10-09T10:00:00.000Z"
        );
    }
}
