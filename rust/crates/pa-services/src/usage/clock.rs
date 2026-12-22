//! Time for the usage page: ISO strings, and day windows in LOCAL time
//! (`usageWindow.ts`). std has no local time zone, so `chrono`'s `Local` (the
//! OS clock and zone, no tz database) supplies the offset.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{
    DateTime, Duration, Local, LocalResult, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc,
};

/// The clock a reader uses for cache ages and `generatedAt` (epoch ms); tests inject their own.
pub(crate) type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// `new Date(0).toISOString()`, for an instant chrono cannot print.
const EPOCH_ISO: &str = "1970-01-01T00:00:00.000Z";
/// The largest instant a JS `Date` holds, in ms.
const MAX_DATE_MS: f64 = 8.64e15;

/// The wall clock.
pub(crate) fn system_clock() -> Clock {
    Arc::new(now_ms)
}

/// Epoch ms now.
pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0)
}

/// `isoFromEpochMs`: undefined (`None`) when the value is absent or not a date.
#[expect(
    clippy::cast_possible_truncation,
    reason = "guarded: the value is finite and within the JS Date range"
)]
pub(crate) fn iso_from_epoch_ms(ms: Option<f64>) -> Option<String> {
    let ms = ms.filter(|value| value.is_finite() && value.abs() <= MAX_DATE_MS)?;
    let at = DateTime::<Utc>::from_timestamp_millis(ms.trunc() as i64)?;
    // JS prints years outside 0..=9999 with six digits and a sign; the page never sees them.
    (0..=9999)
        .contains(&chrono::Datelike::year(&at))
        .then(|| at.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
}

/// `new Date(ms).toISOString()`.
#[expect(
    clippy::cast_precision_loss,
    reason = "epoch ms of any real date is far below 2^53"
)]
pub(crate) fn iso_from_ms(ms: i64) -> String {
    iso_from_epoch_ms(Some(ms as f64)).unwrap_or_else(|| EPOCH_ISO.to_owned())
}

fn local_at(ms: i64) -> Option<DateTime<Local>> {
    Local.timestamp_millis_opt(ms).single()
}

/// Local midnight of `date`. A midnight the clocks skipped moves to the first instant after the
/// gap and a repeated one takes its first pass, as `new Date(y, m, d)` does.
fn local_midnight(date: NaiveDate) -> Option<DateTime<Local>> {
    let mut at: NaiveDateTime = date.and_time(NaiveTime::MIN);
    for _ in 0..4 {
        match Local.from_local_datetime(&at) {
            LocalResult::Single(found) | LocalResult::Ambiguous(found, _) => return Some(found),
            LocalResult::None => at += Duration::minutes(30),
        }
    }
    None
}

/// `windowStartMs`: local midnight `days - 1` days before the local day of `now_ms`.
pub(crate) fn window_start_ms(days: i64, now_ms: i64) -> i64 {
    let start = local_at(now_ms)
        .and_then(|now| {
            now.date_naive()
                .checked_sub_signed(Duration::days(days - 1))
        })
        .and_then(local_midnight);
    start.map_or(now_ms, |at| at.timestamp_millis())
}

/// `localDayKey`: the local calendar day of an instant as `YYYY-MM-DD`.
pub(crate) fn local_day_key(ms: i64) -> String {
    local_at(ms).map_or_else(
        || EPOCH_ISO[..10].to_owned(),
        |at| at.format("%Y-%m-%d").to_string(),
    )
}

/// `localDayStartMs`: local midnight of the day an instant falls on.
pub(crate) fn local_day_start_ms(ms: i64) -> i64 {
    window_start_ms(1, ms)
}

/// `Date.parse` of a transcript timestamp: RFC 3339, or a date-time without a zone (local time).
pub(crate) fn parse_timestamp_ms(text: &str) -> Option<i64> {
    if let Ok(at) = DateTime::parse_from_rfc3339(text) {
        return Some(at.timestamp_millis());
    }
    let naive = NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%.f").ok()?;
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|at| at.timestamp_millis())
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_790_914_741_315;

    #[test]
    fn iso_should_print_milliseconds_in_utc() {
        assert_eq!(iso_from_ms(1_700_000_000_123), "2023-11-14T22:13:20.123Z");
    }

    #[test]
    fn iso_should_be_none_for_an_absent_value() {
        assert_eq!(iso_from_epoch_ms(None), None);
    }

    #[test]
    fn iso_should_be_none_for_a_value_beyond_the_date_range() {
        assert_eq!(iso_from_epoch_ms(Some(8.64e15 + 1.0)), None);
    }

    #[test]
    fn iso_should_truncate_a_fractional_millisecond() {
        assert_eq!(
            iso_from_epoch_ms(Some(1_700_000_000_123.9)).as_deref(),
            Some("2023-11-14T22:13:20.123Z")
        );
    }

    #[test]
    fn local_day_key_should_have_the_date_shape() {
        let key = local_day_key(T0);
        let parts: Vec<&str> = key.split('-').collect();
        assert_eq!(parts.iter().map(|p| p.len()).collect::<Vec<_>>(), [4, 2, 2]);
    }

    #[test]
    fn window_of_one_day_should_start_on_the_local_day_of_now() {
        let start = window_start_ms(1, T0);
        assert_eq!(local_day_key(start), local_day_key(T0));
    }

    #[test]
    fn window_start_should_not_be_after_now() {
        assert!(window_start_ms(1, T0) <= T0);
    }

    #[test]
    fn window_start_should_be_less_than_a_day_before_now() {
        assert!(T0 - window_start_ms(1, T0) < 25 * 3_600_000);
    }

    #[test]
    fn window_of_seven_days_should_start_six_local_days_earlier() {
        let today = local_at(T0).map(|at| at.date_naive());
        let start = local_at(window_start_ms(7, T0)).map(|at| at.date_naive());
        assert_eq!(
            start,
            today.and_then(|day| day.checked_sub_signed(Duration::days(6)))
        );
    }

    #[test]
    fn day_start_should_be_stable_when_applied_twice() {
        let once = local_day_start_ms(T0);
        assert_eq!(local_day_start_ms(once), once);
    }

    #[test]
    fn timestamp_should_read_an_iso_instant_in_utc() {
        assert_eq!(
            parse_timestamp_ms("2026-01-05T12:00:00.000Z"),
            Some(1_767_614_400_000)
        );
    }

    #[test]
    fn timestamp_should_honour_an_offset() {
        assert_eq!(
            parse_timestamp_ms("2026-01-05T13:00:00+01:00"),
            Some(1_767_614_400_000)
        );
    }

    #[test]
    fn timestamp_should_be_none_for_text() {
        assert_eq!(parse_timestamp_ms("yesterday"), None);
    }

    #[test]
    fn timestamp_should_be_none_for_an_empty_string() {
        assert_eq!(parse_timestamp_ms(""), None);
    }
}
