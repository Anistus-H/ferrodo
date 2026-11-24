//! Identifiers: ULIDs for rows, short numbers for people.
//!
//! Each kind of row gets its own ID type, so a [`ProjectId`] can never be
//! passed where a [`TaskId`] is expected. All three are ULIDs: 128 bits,
//! written as 26 uppercase characters, whose first 48 bits are the creation
//! time in milliseconds.

use std::fmt;
use std::num::NonZeroU64;

use jiff::Timestamp;
use ulid::Ulid;

/// Defines a ULID-based ID type. The three ID types are identical apart from
/// their name, so they are written once here.
macro_rules! ulid_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(Ulid);

        impl $name {
            /// Builds an ID from a creation time and a random value.
            ///
            /// The time part is `now` in milliseconds; a time before 1970
            /// is stored as 0. Only the low 80 bits of `random` are used.
            /// The same inputs always give the same ID.
            #[must_use]
            pub fn from_parts(now: Timestamp, random: u128) -> Self {
                Self(Ulid::from_parts(millis_since_epoch(now), random))
            }

            /// A new ID created at `now`, with a random part from the
            /// operating system's random number generator.
            #[must_use]
            pub fn generate(now: Timestamp) -> Self {
                Self::from_parts(now, Ulid::generate().random())
            }

            /// Reads an ID from its 26-character text form. Lowercase is
            /// accepted; anything else that is not a valid ULID gives `None`,
            /// including values above `7ZZZZZZZZZZZZZZZZZZZZZZZZZ` (the
            /// largest 128-bit value).
            #[must_use]
            pub fn parse(text: &str) -> Option<Self> {
                // The `ulid` crate drops bits that don't fit instead of
                // rejecting them, so check the first character ourselves.
                if text.as_bytes().first().is_some_and(|&b| b > b'7') {
                    return None;
                }
                Ulid::from_string(text).ok().map(Self)
            }

            /// The underlying ULID.
            #[must_use]
            pub fn ulid(self) -> Ulid {
                self.0
            }
        }

        /// The 26-character uppercase form, as stored in the database.
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.0, f)
            }
        }
    };
}

ulid_id! {
    /// Identifies a task row.
    TaskId
}

ulid_id! {
    /// Identifies a project row.
    ProjectId
}

ulid_id! {
    /// Identifies a tag row.
    TagId
}

/// Milliseconds since the Unix epoch, or 0 for earlier times (a ULID cannot
/// hold a negative time).
fn millis_since_epoch(now: Timestamp) -> u64 {
    u64::try_from(now.as_millisecond()).unwrap_or(0)
}

/// The short number people type to refer to a task (`fdo done 12`).
///
/// Short IDs start at 1 and are never reused. They are always shown as a
/// bare number, never `#12`, because `#` starts a comment in shells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ShortId(NonZeroU64);

impl ShortId {
    /// A short ID with value `n`; `None` if `n` is 0.
    #[must_use]
    pub fn new(n: u64) -> Option<Self> {
        NonZeroU64::new(n).map(Self)
    }

    /// The number itself.
    #[must_use]
    pub fn get(self) -> u64 {
        self.0.get()
    }
}

impl fmt::Display for ShortId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::Timestamp;

    fn ts(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    #[test]
    fn from_parts_puts_now_in_the_time_part() {
        let now = ts("2026-10-09T10:00:00.123Z");
        assert_eq!(
            TaskId::from_parts(now, 0).ulid().timestamp_ms(),
            u64::try_from(now.as_millisecond()).unwrap()
        );
    }

    #[test]
    fn from_parts_is_deterministic() {
        let now = ts("2026-10-09T10:00:00Z");
        assert_eq!(TaskId::from_parts(now, 42), TaskId::from_parts(now, 42));
    }

    #[test]
    fn pre_1970_time_clamps_to_zero() {
        assert_eq!(
            TaskId::from_parts(ts("1960-01-01T00:00:00Z"), 7),
            TaskId::from_parts(Timestamp::UNIX_EPOCH, 7)
        );
    }

    #[test]
    fn generate_gives_distinct_ids() {
        let now = ts("2026-10-09T10:00:00Z");
        assert_ne!(TaskId::generate(now), TaskId::generate(now));
    }

    #[test]
    fn display_then_parse_round_trips() {
        let id = TaskId::generate(ts("2026-10-09T10:00:00Z"));
        let text = id.to_string();
        assert_eq!(text.len(), 26);
        assert!(
            text.chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()),
            "{text}"
        );
        assert_eq!(TaskId::parse(&text), Some(id));
    }

    #[test]
    fn parse_rejects_bad_text() {
        for bad in [
            "",
            "01D39ZY06FGSCTVN4T2V9PKHF",   // 25 chars
            "01D39ZY06FGSCTVN4T2V9PKHFZZ", // 27 chars
            "01D39ZY06FGSCTVN4T2V9PKHF!",
        ] {
            assert_eq!(TaskId::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn parse_rejects_values_above_128_bits() {
        // 26 base-32 characters hold 130 bits; a ULID is 128, so the first
        // character can be at most '7'. Larger values must not wrap around
        // onto a different ID.
        assert_eq!(TaskId::parse("80000000000000000000000000"), None);
        assert_eq!(TaskId::parse("ZZZZZZZZZZZZZZZZZZZZZZZZZZ"), None);
        let max = TaskId::parse("7ZZZZZZZZZZZZZZZZZZZZZZZZZ").unwrap();
        assert_eq!(max.to_string(), "7ZZZZZZZZZZZZZZZZZZZZZZZZZ");
    }

    #[test]
    fn parse_accepts_lowercase() {
        let upper = TaskId::parse("01D39ZY06FGSCTVN4T2V9PKHFZ");
        assert!(upper.is_some());
        assert_eq!(TaskId::parse("01d39zy06fgsctvn4t2v9pkhfz"), upper);
    }

    #[test]
    fn every_row_kind_has_its_own_id_type() {
        let now = ts("2026-10-09T10:00:00Z");
        let project = ProjectId::from_parts(now, 1);
        let tag = TagId::from_parts(now, 1);
        assert_eq!(ProjectId::parse(&project.to_string()), Some(project));
        assert_eq!(TagId::parse(&tag.to_string()), Some(tag));
    }

    #[test]
    fn short_id_rejects_zero() {
        assert_eq!(ShortId::new(0), None);
        assert_eq!(ShortId::new(12).unwrap().get(), 12);
    }

    #[test]
    fn short_id_displays_bare() {
        assert_eq!(ShortId::new(12).unwrap().to_string(), "12");
    }
}
