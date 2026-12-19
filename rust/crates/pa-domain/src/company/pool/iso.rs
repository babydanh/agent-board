//! `Date.parse` for the ISO timestamps the board writes.

/// Milliseconds since the epoch of an ISO 8601 timestamp, or `None` where Node's `Date.parse`
/// would be NaN (see the module Decision for the accepted subset): `YYYY-MM-DD` (UTC) or
/// `YYYY-MM-DDTHH:MM[:SS[.f+]]` followed by `Z` or `±HH:MM`.
#[must_use]
pub fn parse_iso_millis(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    let year = digits(bytes, 0, 4)?;
    let month = field(bytes, 4, b'-')?;
    let day = field(bytes, 7, b'-')?;
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    let date_ms = days_from_civil(year, month, day) * 86_400_000;
    if bytes.len() == 10 {
        return Some(date_ms);
    }
    let (time_ms, rest) = time_of_day(bytes)?;
    let offset_ms = zone_offset(rest)?;
    Some(date_ms + time_ms - offset_ms)
}

/// `THH:MM[:SS[.f+]]` from byte 10; returns the milliseconds and the zone bytes after it.
fn time_of_day(bytes: &[u8]) -> Option<(i64, &[u8])> {
    let hour = field(bytes, 10, b'T')?;
    let minute = field(bytes, 13, b':')?;
    let (second, mut end) = match field(bytes, 16, b':') {
        Some(second) => (second, 19),
        None => (0, 16),
    };
    let mut millis = 0;
    if bytes.get(end) == Some(&b'.') {
        let fraction = bytes[end + 1..]
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        if fraction == 0 {
            return None;
        }
        // Node keeps milliseconds: the first three digits, right-padded.
        let kept = digits(bytes, end + 1, fraction.min(3))?;
        millis = kept * 10_i64.pow(u32::try_from(3 - fraction.min(3)).ok()?);
        end += 1 + fraction;
    }
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    Some((
        ((hour * 60 + minute) * 60 + second) * 1000 + millis,
        &bytes[end..],
    ))
}

/// `Z` or `±HH:MM` as an offset in milliseconds; anything else (no zone included) is `None`.
fn zone_offset(zone: &[u8]) -> Option<i64> {
    if zone == b"Z" {
        return Some(0);
    }
    if zone.len() != 6 || zone[3] != b':' {
        return None;
    }
    let sign = match zone[0] {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let hours = digits(zone, 1, 2)?;
    let minutes = digits(zone, 4, 2)?;
    if hours > 23 || minutes > 59 {
        return None;
    }
    Some(sign * (hours * 60 + minutes) * 60_000)
}

/// Two digits at `at + 1` after the separator byte `sep` at `at`.
fn field(bytes: &[u8], at: usize, sep: u8) -> Option<i64> {
    if bytes.get(at) != Some(&sep) {
        return None;
    }
    digits(bytes, at + 1, 2)
}

fn digits(bytes: &[u8], at: usize, len: usize) -> Option<i64> {
    let slice = bytes.get(at..at + len)?;
    slice.iter().try_fold(0_i64, |value, byte| {
        byte.is_ascii_digit()
            .then(|| value * 10 + i64::from(byte - b'0'))
    })
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days since 1970-01-01 of a civil date (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month_index = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}
