//! Paths, local times and JavaScript string semantics the ledger shares with
//! Node (`ledgerPath.ts`, `ledgerTime.ts`): lengths and slices count UTF-16
//! units, `trim` drops what JavaScript's does, times are local
//! `YYYY-MM-DD HH:MM:SS` text.

use std::cmp::Ordering;

use chrono::{DateTime, Local, NaiveDate, TimeZone, Utc};

/// Forward slashes, no trailing slash (a drive root keeps its slash).
pub(crate) fn normalize_path(raw: &str) -> String {
    let slashed = raw.replace('\\', "/");
    let bytes = slashed.as_bytes();
    if bytes.len() == 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'/' {
        return slashed;
    }
    let trimmed = slashed.trim_end_matches('/');
    if trimmed.is_empty() && !slashed.is_empty() {
        "/".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Case-insensitive identity of a path.
pub(crate) fn path_key(raw: &str) -> String {
    normalize_path(raw).to_lowercase()
}

/// Last segment of a normalised path.
pub(crate) fn basename(raw: &str) -> String {
    let normalized = normalize_path(raw);
    match normalized.rfind('/') {
        Some(slash) => normalized[slash + 1..].to_owned(),
        None => normalized,
    }
}

/// Epoch milliseconds now.
pub(crate) fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

/// Local `YYYY-MM-DD HH:MM:SS` for an epoch ms value (`formatLedgerTime`).
pub(crate) fn format_time(ms: i64) -> String {
    Local
        .timestamp_millis_opt(ms)
        .earliest()
        .map_or_default(|time| time.format("%Y-%m-%d %H:%M:%S").to_string())
}

/// Epoch ms of a ledger timestamp read as local time; `None` when malformed or
/// not a real local time (`parseLedgerTime`).
pub(crate) fn parse_time(text: Option<&str>) -> Option<i64> {
    let bytes = text?.as_bytes();
    let shape = bytes.len() == 19
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            4 | 7 => *byte == b'-',
            10 => *byte == b' ',
            13 | 16 => *byte == b':',
            _ => byte.is_ascii_digit(),
        });
    if !shape {
        return None;
    }
    let number = |from: usize, to: usize| -> Option<u32> {
        std::str::from_utf8(&bytes[from..to]).ok()?.parse().ok()
    };
    let date = NaiveDate::from_ymd_opt(
        i32::try_from(number(0, 4)?).ok()?,
        number(5, 7)?,
        number(8, 10)?,
    )?;
    let naive = date.and_hms_opt(number(11, 13)?, number(14, 16)?, number(17, 19)?)?;
    // A time the clock skips (a DST gap) has no local instant: rejected, as Node's check does.
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|time| time.timestamp_millis())
}

/// `Date.prototype.toISOString`: UTC with milliseconds.
pub(crate) fn iso_time(ms: i64) -> String {
    DateTime::<Utc>::from_timestamp_millis(ms)
        .map_or_default(|time| time.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
}

/// `Date.parse` of an ISO 8601 / RFC 3339 time, in epoch ms.
pub(crate) fn parse_iso(text: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|time| time.timestamp_millis())
}

/// Length in UTF-16 units, as JavaScript counts `length`.
pub(crate) fn js_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// `text.slice(0, max)` in UTF-16 units; a pair cut in half is left out.
pub(crate) fn js_prefix(text: &str, max: usize) -> String {
    let mut units = 0;
    let mut end = 0;
    for (index, ch) in text.char_indices() {
        units += ch.len_utf16();
        if units > max {
            break;
        }
        end = index + ch.len_utf8();
    }
    text[..end].to_owned()
}

/// Whitespace as JavaScript's `trim` sees it.
fn js_space(ch: char) -> bool {
    ch.is_whitespace() || ch == '\u{feff}'
}

pub(crate) fn js_trim(text: &str) -> &str {
    text.trim_matches(js_space)
}

pub(crate) fn js_trim_end(text: &str) -> &str {
    text.trim_end_matches(js_space)
}

/// An approximation of `localeCompare`: case-insensitive first, lower case before upper.
pub(crate) fn locale_cmp(a: &str, b: &str) -> Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| b.cmp(a))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_should_slash_and_trim() {
        assert_eq!(normalize_path("C:\\repo\\"), "C:/repo");
    }

    #[test]
    fn normalize_should_keep_a_drive_root() {
        assert_eq!(normalize_path("C:\\"), "C:/");
    }

    #[test]
    fn normalize_should_keep_the_root_slash() {
        assert_eq!(normalize_path("//"), "/");
    }

    #[test]
    fn basename_should_be_the_last_segment() {
        assert_eq!(basename("C:/x/repo/"), "repo");
    }

    #[test]
    fn parse_should_read_what_format_wrote() {
        let ms = 1_765_000_000_000;
        assert_eq!(parse_time(Some(&format_time(ms))), Some(ms));
    }

    #[test]
    fn parse_should_reject_a_rolled_over_date() {
        assert_eq!(parse_time(Some("2026-02-30 10:00:00")), None);
    }

    #[test]
    fn parse_should_reject_another_shape() {
        assert_eq!(parse_time(Some("2026-02-03T10:00:00")), None);
    }

    #[test]
    fn iso_should_match_to_iso_string() {
        assert_eq!(iso_time(0), "1970-01-01T00:00:00.000Z");
    }

    #[test]
    fn js_prefix_should_count_utf16_units() {
        assert_eq!(js_prefix("a😀b", 2), "a");
    }

    #[test]
    fn js_len_should_count_a_pair_twice() {
        assert_eq!(js_len("😀"), 2);
    }

    #[test]
    fn locale_cmp_should_ignore_case_first() {
        assert_eq!(locale_cmp("b", "A"), Ordering::Greater);
    }
}
