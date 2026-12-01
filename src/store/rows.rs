//! How model values are written as SQLite text, and read back.
//!
//! Timestamps are RFC 3339 UTC with exactly three fractional digits
//! (`2026-10-06T09:15:02.123Z`), dates are `YYYY-MM-DD`, IDs are ULID text.
//! Reading is strict: a value this code would not have written becomes
//! [`Error::BadRow`] naming the table, row and column.

use jiff::civil::Date;
use jiff::{RoundMode, Timestamp, TimestampRound, Unit};

use crate::error::{Error, Result};
use crate::model::{
    Priority, ProjectId, ProjectName, RecurRule, Recurrence, Schedule, Status, TagId, TagName,
    TaskId, Title,
};

/// A timestamp as stored: UTC, truncated to milliseconds.
pub(super) fn timestamp_text(t: Timestamp) -> String {
    let millis = TimestampRound::new()
        .smallest(Unit::Millisecond)
        .mode(RoundMode::Trunc);
    // Truncating to a coarser unit cannot overflow.
    let t = t.round(millis).unwrap_or(t);
    t.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// Reads a timestamp in exactly the form [`timestamp_text`] writes
/// (`YYYY-MM-DDTHH:MM:SS.sssZ`, UTC), so anything else is refused.
///
/// Checking the fixed shape and building the value from its numbers is much
/// cheaper than parsing and formatting it again, which matters when loading
/// thousands of tasks.
fn stored_timestamp(text: &str) -> Option<Timestamp> {
    let b = text.as_bytes();
    let shape_ok = b.len() == 24
        && b[4] == b'-'
        && b[7] == b'-'
        && b[10] == b'T'
        && b[13] == b':'
        && b[16] == b':'
        && b[19] == b'.'
        && b[23] == b'Z';
    if !shape_ok {
        return None;
    }
    let number = |from: usize, to: usize| digits(&b[from..to]);
    let small = |from, to| number(from, to).and_then(|n| i8::try_from(n).ok());
    let datetime = jiff::civil::DateTime::new(
        i16::try_from(number(0, 4)?).ok()?,
        small(5, 7)?,
        small(8, 10)?,
        small(11, 13)?,
        small(14, 16)?,
        small(17, 19)?,
        number(20, 23)? * 1_000_000,
    )
    .ok()?;
    jiff::tz::TimeZone::UTC.to_timestamp(datetime).ok()
}

/// Reads a date in exactly the form [`date_text`] writes (`YYYY-MM-DD`),
/// checking the fixed shape instead of parsing and formatting it again.
fn stored_date(text: &str) -> Option<Date> {
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let year = digits(&b[0..4])?;
    let month = digits(&b[5..7])?;
    let day = digits(&b[8..10])?;
    Date::new(
        i16::try_from(year).ok()?,
        i8::try_from(month).ok()?,
        i8::try_from(day).ok()?,
    )
    .ok()
}

/// The number written by ASCII digits only.
fn digits(bytes: &[u8]) -> Option<i32> {
    bytes.iter().try_fold(0_i32, |n, &c| {
        c.is_ascii_digit().then(|| n * 10 + i32::from(c - b'0'))
    })
}

/// A date as stored.
pub(super) fn date_text(d: Date) -> String {
    d.to_string()
}

/// Where a value comes from, so a bad one can be reported precisely.
#[derive(Debug, Clone, Copy)]
pub(super) struct Field<'a> {
    /// The table, e.g. `"tasks"`.
    pub table: &'static str,
    /// The row's primary key.
    pub key: &'a str,
}

impl Field<'_> {
    fn bad(self, column: &'static str) -> Error {
        Error::BadRow {
            table: self.table,
            key: self.key.to_string(),
            column,
        }
    }

    /// Reads a timestamp; only the exact stored form is accepted.
    pub fn timestamp(self, column: &'static str, text: &str) -> Result<Timestamp> {
        stored_timestamp(text).ok_or_else(|| self.bad(column))
    }

    /// Reads a `YYYY-MM-DD` date; only the exact stored form is accepted.
    pub fn date(self, column: &'static str, text: &str) -> Result<Date> {
        stored_date(text).ok_or_else(|| self.bad(column))
    }

    /// Reads a stored priority level: 0 is none, 1–3 are low to high.
    pub fn priority(self, column: &'static str, level: i64) -> Result<Option<Priority>> {
        if level == 0 {
            return Ok(None);
        }
        u8::try_from(level)
            .ok()
            .and_then(Priority::from_level)
            .map(Some)
            .ok_or_else(|| self.bad(column))
    }

    /// Reads `status` and `completed_at`, which must agree.
    pub fn status(self, status: &str, completed_at: Option<&str>) -> Result<Status> {
        match (status, completed_at) {
            ("open", None) => Ok(Status::Open),
            ("done", Some(at)) => Ok(Status::Done {
                completed_at: self.timestamp("completed_at", at)?,
            }),
            _ => Err(self.bad("status")),
        }
    }

    /// Reads `due_date`, `recur_rule` and `recur_anchor` into a schedule.
    pub fn schedule(
        self,
        due: Option<&str>,
        rule: Option<&str>,
        anchor: Option<&str>,
    ) -> Result<Schedule> {
        let due = due.map(|text| self.date("due_date", text)).transpose()?;
        match (due, rule, anchor) {
            (None, None, None) => Ok(Schedule::Unscheduled),
            (Some(due), None, None) => Ok(Schedule::Due(due)),
            (Some(due), Some(rule), Some(anchor)) => Ok(Schedule::Recurring {
                due,
                recurrence: Recurrence {
                    rule: RecurRule::from_canonical(rule).ok_or_else(|| self.bad("recur_rule"))?,
                    anchor: self.date("recur_anchor", anchor)?,
                },
            }),
            (None, Some(_), _) => Err(self.bad("due_date")),
            (Some(_), Some(_), None) => Err(self.bad("recur_anchor")),
            (_, None, Some(_)) => Err(self.bad("recur_rule")),
        }
    }

    pub fn task_id(self, column: &'static str, text: &str) -> Result<TaskId> {
        TaskId::parse(text).ok_or_else(|| self.bad(column))
    }

    pub fn project_id(self, column: &'static str, text: &str) -> Result<ProjectId> {
        ProjectId::parse(text).ok_or_else(|| self.bad(column))
    }

    pub fn tag_id(self, column: &'static str, text: &str) -> Result<TagId> {
        TagId::parse(text).ok_or_else(|| self.bad(column))
    }

    pub fn project_name(self, column: &'static str, text: &str) -> Result<ProjectName> {
        ProjectName::new(text).ok_or_else(|| self.bad(column))
    }

    pub fn tag_name(self, column: &'static str, text: &str) -> Result<TagName> {
        TagName::new(text).ok_or_else(|| self.bad(column))
    }

    pub fn title(self, column: &'static str, text: &str) -> Result<Title> {
        Title::new(text).ok_or_else(|| self.bad(column))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse_rule;

    const KEY: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";

    fn field() -> Field<'static> {
        Field {
            table: "tasks",
            key: KEY,
        }
    }

    fn ts(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    fn d(s: &str) -> Date {
        s.parse().unwrap()
    }

    fn bad_column<T: std::fmt::Debug>(result: Result<T>) -> &'static str {
        match result {
            Err(Error::BadRow { table, key, column }) => {
                assert_eq!((table, key.as_str()), ("tasks", KEY));
                column
            }
            other => panic!("expected BadRow, got {other:?}"),
        }
    }

    #[test]
    fn timestamps_have_exactly_three_fraction_digits() {
        assert_eq!(
            timestamp_text(ts("2026-10-06T09:15:02.123Z")),
            "2026-10-06T09:15:02.123Z"
        );
        assert_eq!(
            timestamp_text(ts("2026-10-06T09:15:02Z")),
            "2026-10-06T09:15:02.000Z"
        );
        assert_eq!(
            timestamp_text(ts("2026-10-06T09:15:02.123999Z")),
            "2026-10-06T09:15:02.123Z"
        );
        assert_eq!(
            timestamp_text(ts("2026-10-06T11:15:02.5+02:00")),
            "2026-10-06T09:15:02.500Z"
        );
    }

    #[test]
    fn timestamps_round_trip() {
        for text in [
            "1970-01-01T00:00:00.000Z",
            "2026-10-06T09:15:02.123Z",
            // jiff's latest timestamp is 9999-12-30T22:00:00Z.
            "9999-12-30T21:59:59.999Z",
        ] {
            let parsed = field().timestamp("created_at", text).unwrap();
            assert_eq!(timestamp_text(parsed), text);
        }
        assert_eq!(
            bad_column(field().timestamp("created_at", "yesterday")),
            "created_at"
        );
        assert_eq!(
            bad_column(field().timestamp("created_at", "")),
            "created_at"
        );
        // Only the exact stored form is accepted.
        for text in [
            "2026-10-06T09:15:02Z",
            "2026-10-06T09:15:02.1234Z",
            "2026-10-06T09:15:02.12Z",
            "2026-10-06 09:15:02.123Z",
            "2026-10-06t09:15:02.123z",
            "2026-10-06T09:15:02.123+00:00",
            "+2026-10-06T09:15:02.123Z",
            "2026-13-01T00:00:00.000Z",
            "2026-02-30T00:00:00.000Z",
            "2026-10-06T24:00:00.000Z",
            "2026-10-06T23:59:60.000Z",
            "2026-1a-06T09:15:02.123Z",
            "9999-12-31T23:59:59.999Z",
        ] {
            assert_eq!(
                bad_column(field().timestamp("created_at", text)),
                "created_at",
                "{text}"
            );
        }
    }

    #[test]
    fn every_written_timestamp_reads_back() {
        // From year 5 to 9999 in uneven steps, with varied milliseconds.
        let mut t = ts("0005-03-01T00:00:00.000Z");
        let end = ts("9999-12-30T21:59:59.999Z");
        let step = jiff::SignedDuration::new(86_400 * 997 + 3_671, 123_000_000);
        while t < end {
            let text = timestamp_text(t);
            assert_eq!(stored_timestamp(&text), Some(t), "{text}");
            let Ok(next) = t.checked_add(step) else { break };
            t = next;
        }
        assert_eq!(stored_timestamp(&timestamp_text(end)), Some(end));
    }

    #[test]
    fn dates_round_trip_strictly() {
        for text in ["2026-10-20", "0005-03-01", "9999-12-31"] {
            assert_eq!(date_text(field().date("due_date", text).unwrap()), text);
        }
        for text in [
            "2026-2-3",
            "tomorrow",
            "20261020",
            "2026-02-30",
            "",
            "2026-10-2a",
            "+2026-10-20",
            "2026/10/20",
            "2026-13-01",
            "2026-10-00",
            " 2026-10-20",
            "2026-10-20T00:00",
        ] {
            assert_eq!(
                bad_column(field().date("due_date", text)),
                "due_date",
                "{text:?}"
            );
        }
    }

    #[test]
    fn priorities() {
        assert_eq!(field().priority("priority", 0).unwrap(), None);
        assert_eq!(
            field().priority("priority", 1).unwrap(),
            Some(Priority::Low)
        );
        assert_eq!(
            field().priority("priority", 2).unwrap(),
            Some(Priority::Med)
        );
        assert_eq!(
            field().priority("priority", 3).unwrap(),
            Some(Priority::High)
        );
        for level in [4, -1, 300] {
            assert_eq!(bad_column(field().priority("priority", level)), "priority");
        }
    }

    #[test]
    fn statuses() {
        let at = "2026-10-06T09:15:02.123Z";
        assert_eq!(field().status("open", None).unwrap(), Status::Open);
        assert_eq!(
            field().status("done", Some(at)).unwrap(),
            Status::Done {
                completed_at: ts(at)
            }
        );
        assert_eq!(bad_column(field().status("done", None)), "status");
        assert_eq!(bad_column(field().status("open", Some(at))), "status");
        assert_eq!(bad_column(field().status("closed", None)), "status");
        assert_eq!(
            bad_column(field().status("done", Some("later"))),
            "completed_at"
        );
    }

    #[test]
    fn schedules() {
        assert_eq!(
            field().schedule(None, None, None).unwrap(),
            Schedule::Unscheduled
        );
        assert_eq!(
            field().schedule(Some("2026-10-20"), None, None).unwrap(),
            Schedule::Due(d("2026-10-20"))
        );
        assert_eq!(
            field()
                .schedule(Some("2026-10-20"), Some("2w"), Some("2026-10-06"))
                .unwrap(),
            Schedule::Recurring {
                due: d("2026-10-20"),
                recurrence: Recurrence {
                    rule: parse_rule("2w").unwrap(),
                    anchor: d("2026-10-06"),
                },
            }
        );
        assert_eq!(
            bad_column(field().schedule(Some("2026-10-20"), Some("2w"), None)),
            "recur_anchor"
        );
        assert_eq!(
            bad_column(field().schedule(None, Some("2w"), Some("2026-10-06"))),
            "due_date"
        );
        assert_eq!(
            bad_column(field().schedule(Some("2026-10-20"), None, Some("2026-10-06"))),
            "recur_rule"
        );
        assert_eq!(
            bad_column(field().schedule(
                Some("2026-10-20"),
                Some("every 2 weeks"),
                Some("2026-10-06")
            )),
            "recur_rule"
        );
        assert_eq!(
            bad_column(field().schedule(Some("soon"), None, None)),
            "due_date"
        );
    }

    #[test]
    fn ids_and_names() {
        assert_eq!(bad_column(field().task_id("id", "not-a-ulid")), "id");
        assert_eq!(
            bad_column(field().project_id("project_id", "")),
            "project_id"
        );
        assert_eq!(bad_column(field().tag_id("tag_id", "x")), "tag_id");
        assert_eq!(bad_column(field().project_name("name", "@bad")), "name");
        assert_eq!(bad_column(field().tag_name("name", "none")), "name");
        assert_eq!(bad_column(field().title("title", "  ")), "title");
        assert_eq!(
            field().title("title", "Fix bug").unwrap().as_str(),
            "Fix bug"
        );
    }
}
