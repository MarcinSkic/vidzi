//! Time handling (D6): every timestamp is stored and sent as UTC RFC 3339 text with
//! milliseconds and `Z` — `2026-12-01T12:15:01.192Z`. Fixed width, so text order = time order.

use chrono::{
    DateTime, Duration, LocalResult, NaiveDateTime, Offset, SecondsFormat, TimeZone, Utc,
};

/// The one way a timestamp is turned into text (DB columns, filter parameters, JSON).
pub fn format_utc(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Reads RFC 3339 text (any offset) back as UTC.
pub fn parse_utc(text: &str) -> Result<DateTime<Utc>, chrono::ParseError> {
    Ok(DateTime::parse_from_rfc3339(text)?.with_timezone(&Utc))
}

/// How a local wall-clock time was turned into an instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalTimeKind {
    /// The normal case: exactly one instant.
    Exact,
    /// Autumn DST change: the hour happened twice; the earlier instant was taken.
    Ambiguous,
    /// Spring DST change: the time never existed; shifted forward by the gap (02:30 → 03:30).
    Skipped,
}

/// Local wall-clock time (as VLC Tracker, the old version, stored dates, or as the user
/// types a filter) → UTC, in the computer's time zone.
pub fn local_to_utc(local: NaiveDateTime) -> (DateTime<Utc>, LocalTimeKind) {
    local_to_utc_in(&chrono::Local, local)
}

/// [`local_to_utc`] for any time zone — generic (`Tz: TimeZone`) so tests can use a fixed
/// zone instead of whatever zone the machine is in.
pub fn local_to_utc_in<Tz: TimeZone>(
    tz: &Tz,
    local: NaiveDateTime,
) -> (DateTime<Utc>, LocalTimeKind) {
    match tz.from_local_datetime(&local) {
        LocalResult::Single(value) => (value.with_timezone(&Utc), LocalTimeKind::Exact),
        LocalResult::Ambiguous(earliest, _latest) => {
            (earliest.with_timezone(&Utc), LocalTimeKind::Ambiguous)
        }
        LocalResult::None => {
            // Read the time with the offset in force just before the gap: 02:30 at +01:00
            // is 01:30 UTC, which the clock shows as 03:30 after the change. DST gaps are
            // at most a few hours, so 6 hours earlier is safely before it.
            let before_gap = tz
                .offset_from_utc_datetime(&(local - Duration::hours(6)))
                .fix();
            let utc = local - before_gap;
            (Utc.from_utc_datetime(&utc), LocalTimeKind::Skipped)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use chrono_tz::Europe::Warsaw;

    fn naive(text: &str) -> NaiveDateTime {
        text.parse().unwrap()
    }

    fn utc(text: &str) -> DateTime<Utc> {
        parse_utc(text).unwrap()
    }

    #[test]
    fn formats_with_fixed_milliseconds_and_z() {
        let value = Utc.from_utc_datetime(&naive("2026-12-01T12:15:01.1925713"));
        assert_eq!(format_utc(value), "2026-12-01T12:15:01.192Z");
        let whole = Utc.from_utc_datetime(&naive("2026-12-01T12:15:01"));
        assert_eq!(format_utc(whole), "2026-12-01T12:15:01.000Z");
    }

    #[test]
    fn parse_accepts_any_offset_and_round_trips() {
        assert_eq!(
            utc("2026-12-01T13:15:01.192+01:00"),
            utc("2026-12-01T12:15:01.192Z")
        );
        let text = "2026-12-01T12:15:01.192Z";
        assert_eq!(format_utc(parse_utc(text).unwrap()), text);
    }

    #[test]
    fn text_order_is_time_order() {
        let times = [
            "0001-01-01T00:00:00",
            "2025-09-21T09:59:59.999",
            "2025-09-21T10:00:00",
            "2025-09-21T10:00:00.001",
            "2026-12-01T23:59:59.5",
        ];
        let formatted: Vec<String> = times
            .iter()
            .map(|text| format_utc(Utc.from_utc_datetime(&naive(text))))
            .collect();
        let mut sorted = formatted.clone();
        sorted.sort();
        assert_eq!(formatted, sorted);
    }

    #[test]
    fn winter_and_summer_time() {
        // CET = UTC+1, CEST = UTC+2
        assert_eq!(
            local_to_utc_in(&Warsaw, naive("2026-01-15T12:00:00")),
            (utc("2026-01-15T11:00:00Z"), LocalTimeKind::Exact)
        );
        assert_eq!(
            local_to_utc_in(&Warsaw, naive("2026-07-15T12:00:00")),
            (utc("2026-07-15T10:00:00Z"), LocalTimeKind::Exact)
        );
    }

    #[test]
    fn autumn_ambiguous_hour_takes_the_earlier_instant() {
        // 2026-10-25: 03:00 CEST → 02:00 CET, so 02:30 happens twice.
        assert_eq!(
            local_to_utc_in(&Warsaw, naive("2026-10-25T02:30:00")),
            (utc("2026-10-25T00:30:00Z"), LocalTimeKind::Ambiguous)
        );
    }

    #[test]
    fn spring_missing_hour_is_shifted_forward() {
        // 2026-03-29: 02:00 CET → 03:00 CEST, so 02:30 never happens; it becomes 03:30 CEST.
        let (value, kind) = local_to_utc_in(&Warsaw, naive("2026-03-29T02:30:00"));
        assert_eq!(kind, LocalTimeKind::Skipped);
        assert_eq!(value, utc("2026-03-29T01:30:00Z"));
        assert_eq!(
            value.with_timezone(&Warsaw).naive_local(),
            NaiveDate::from_ymd_opt(2026, 3, 29)
                .unwrap()
                .and_hms_opt(3, 30, 0)
                .unwrap()
        );
    }
}
