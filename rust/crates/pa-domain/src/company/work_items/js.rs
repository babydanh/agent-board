//! JavaScript semantics the work-item ports rely on, so Rust reads and writes what Node does:
//! UTF-16 lengths and slices (`.length`, `.slice`), `String.prototype.trim`, `Date.parse` and
//! `Date#toISOString`, `Number#toFixed`, number printing, `localeCompare`, Node's `path.join` and
//! `path.basename`, and `JSON.stringify(value, null, 2)` over an ordered tree.
//!
//! No Node test file ports to this module; `js_tests.rs` pins each helper against what Node 24
//! printed for the same input.

use std::cmp::Ordering;
use std::fmt::Write as _;

use serde_json::Value;

/// Milliseconds in one day.
const DAY_MS: i64 = 86_400_000;
/// Largest absolute time value a JS `Date` holds.
const MAX_TIME_MS: i64 = 8_640_000_000_000_000;

/// `text.length`: the length in UTF-16 code units.
#[must_use]
pub fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// `text.slice(start, end)` in UTF-16 code units (`end` `None` means the end of the text).
/// A bound that falls inside a surrogate pair leaves that character out: Rust strings cannot hold
/// the lone surrogate Node would keep.
#[must_use]
pub fn utf16_slice(text: &str, start: usize, end: Option<usize>) -> &str {
    let end = end.unwrap_or(usize::MAX);
    if end <= start {
        return "";
    }
    let mut units = 0;
    let mut from = None;
    let mut to = text.len();
    for (index, ch) in text.char_indices() {
        let next = units + ch.len_utf16();
        if from.is_none() && units >= start {
            from = Some(index);
        }
        if next > end {
            to = index;
            break;
        }
        units = next;
    }
    match from {
        Some(from) if from <= to => &text[from..to],
        _ => "",
    }
}

/// `clip` of `workItemModel.ts`: the text when its UTF-16 length is within `max`, otherwise its
/// first `max` code points.
#[must_use]
pub fn clip(text: &str, max: usize) -> String {
    if utf16_len(text) <= max {
        return text.to_owned();
    }
    text.chars().take(max).collect()
}

/// Whether `ch` is white space to JavaScript (`\s`, and what `trim` removes).
#[must_use]
pub fn is_js_space(ch: char) -> bool {
    matches!(
        ch,
        '\u{9}'..='\u{d}'
            | ' '
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

/// Whether `ch` ends a line to a JavaScript regex (what `.` never matches and `$` stops before).
#[must_use]
pub fn is_line_terminator(ch: char) -> bool {
    matches!(ch, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// `text.trim()`.
#[must_use]
pub fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

/// `text.trimStart()`.
#[must_use]
pub fn js_trim_start(text: &str) -> &str {
    text.trim_start_matches(is_js_space)
}

/// `text.trimEnd()`.
#[must_use]
pub fn js_trim_end(text: &str) -> &str {
    text.trim_end_matches(is_js_space)
}

/// `text.split(/\r?\n/)`.
#[must_use]
pub fn split_lines(text: &str) -> Vec<&str> {
    text.split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect()
}

/// A JSON number as JavaScript reads it (every JSON number is a double there).
#[must_use]
pub fn json_number(value: &Value) -> Option<f64> {
    value.as_f64()
}

/// `Number.isInteger(value)` for a JSON value, as an `i64` (a whole number past the `i64` range reads
/// as not one).
#[must_use]
pub fn json_integer(value: &Value) -> Option<i64> {
    if let Some(int) = value.as_i64() {
        return Some(int);
    }
    let float = value.as_f64()?;
    if float.fract() != 0.0 || !float.is_finite() || float.abs() > 9.007_199_254_740_992e15 {
        return None;
    }
    // Exact: a whole double within 2^53.
    #[allow(clippy::cast_possible_truncation)]
    Some(float as i64)
}

/// `Number(text)` for the decimal text a command prints; `None` stands for `NaN`.
#[must_use]
pub fn js_number(text: &str) -> Option<f64> {
    let trimmed = js_trim(text);
    if trimmed.is_empty() {
        return Some(0.0);
    }
    let (sign, body) = match trimmed.as_bytes()[0] {
        b'+' => (1.0, &trimmed[1..]),
        b'-' => (-1.0, &trimmed[1..]),
        _ => (1.0, trimmed),
    };
    if body == "Infinity" {
        return Some(sign * f64::INFINITY);
    }
    let radix = match body.get(..2) {
        Some("0x" | "0X") => Some(16),
        Some("0o" | "0O") => Some(8),
        Some("0b" | "0B") => Some(2),
        _ => None,
    };
    if let Some(radix) = radix {
        // JS refuses a sign before a radix prefix.
        if trimmed.len() != body.len() || body.len() == 2 {
            return None;
        }
        return u128::from_str_radix(&body[2..], radix).ok().map(|n| {
            #[allow(clippy::cast_precision_loss)]
            let value = n as f64;
            value
        });
    }
    let valid = body
        .bytes()
        .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-'));
    if !valid || !body.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    body.parse::<f64>().ok().map(|value| sign * value)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// `new Date(ms).toISOString()`: `YYYY-MM-DDTHH:MM:SS.sssZ`, with a signed six-digit year outside
/// 0000–9999.
#[must_use]
pub fn to_iso_string(ms: i64) -> String {
    let days = ms.div_euclid(DAY_MS);
    let rem = ms.rem_euclid(DAY_MS);
    let (year, month, day) = civil_from_days(days);
    let year_text = if (0..=9999).contains(&year) {
        format!("{year:04}")
    } else if year < 0 {
        format!("-{:06}", -year)
    } else {
        format!("+{year:06}")
    };
    format!(
        "{year_text}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3_600_000,
        rem / 60_000 % 60,
        rem / 1000 % 60,
        rem % 1000
    )
}

/// A cursor over ASCII digits and signs, for `parse_date`.
struct Scan<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Scan<'_> {
    fn digits(&mut self, count: usize) -> Option<i64> {
        let slice = self.bytes.get(self.at..self.at + count)?;
        if !slice.iter().all(u8::is_ascii_digit) {
            return None;
        }
        self.at += count;
        Some(
            slice
                .iter()
                .fold(0, |acc, b| acc * 10 + i64::from(b - b'0')),
        )
    }

    fn eat(&mut self, byte: u8) -> bool {
        if self.bytes.get(self.at) == Some(&byte) {
            self.at += 1;
            return true;
        }
        false
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn done(&self) -> bool {
        self.at == self.bytes.len()
    }
}

/// `Date.parse(text)` for the ISO forms V8 reads (`None` stands for `NaN`): `YYYY`, `YYYY-MM`,
/// `YYYY-MM-DD`, each optionally followed by `THH:mm`, `:ss`, `.s…` and `Z` or `±HH:mm`; a signed
/// six-digit year; `t`/`z` in either case; a day up to 31 rolls into the next month as V8 does.
/// V8's legacy forms (`May 1 2026`) read as `NaN` here, and a time without an offset reads as UTC
/// where V8 uses the local zone.
#[must_use]
pub fn parse_date(text: &str) -> Option<i64> {
    let mut scan = Scan {
        bytes: text.as_bytes(),
        at: 0,
    };
    let year = match scan.peek()? {
        sign @ (b'+' | b'-') => {
            scan.at += 1;
            let value = scan.digits(6)?;
            if sign == b'-' && value == 0 {
                return None;
            }
            if sign == b'-' { -value } else { value }
        }
        _ => scan.digits(4)?,
    };
    let mut month = 1;
    let mut day = 1;
    if scan.eat(b'-') {
        month = scan.digits(2)?;
        if scan.eat(b'-') {
            day = scan.digits(2)?;
        }
    }
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut time_ms = 0;
    let mut offset_ms = 0;
    if !scan.done() {
        if !matches!(scan.peek(), Some(b'T' | b't' | b' ')) {
            return None;
        }
        scan.at += 1;
        (time_ms, offset_ms) = parse_time(&mut scan)?;
    }
    let ms = days_from_civil(year, month, 1)
        .checked_add(day - 1)?
        .checked_mul(DAY_MS)?
        .checked_add(time_ms)?
        .checked_sub(offset_ms)?;
    (ms.abs() <= MAX_TIME_MS).then_some(ms)
}

/// The time of day and the offset after the `T`, both in milliseconds.
fn parse_time(scan: &mut Scan<'_>) -> Option<(i64, i64)> {
    let hour = scan.digits(2)?;
    if !scan.eat(b':') {
        return None;
    }
    let minute = scan.digits(2)?;
    let mut second = 0;
    let mut milli = 0;
    if scan.eat(b':') {
        second = scan.digits(2)?;
        if scan.eat(b'.') {
            let start = scan.at;
            while scan.peek().is_some_and(|b| b.is_ascii_digit()) {
                scan.at += 1;
            }
            let fraction = &scan.bytes[start..scan.at];
            if fraction.is_empty() {
                return None;
            }
            milli = (0..3).fold(0, |acc, index| {
                acc * 10 + fraction.get(index).map_or(0, |b| i64::from(b - b'0'))
            });
        }
    }
    let valid = hour < 24 || (hour == 24 && minute == 0 && second == 0 && milli == 0);
    if !valid || minute > 59 || second > 59 {
        return None;
    }
    let offset = match scan.peek() {
        None => 0,
        Some(b'Z' | b'z') => {
            scan.at += 1;
            0
        }
        Some(sign @ (b'+' | b'-')) => {
            scan.at += 1;
            let hours = scan.digits(2)?;
            if !scan.eat(b':') {
                return None;
            }
            let minutes = scan.digits(2)?;
            if hours > 23 || minutes > 59 {
                return None;
            }
            let value = (hours * 60 + minutes) * 60_000;
            if sign == b'-' { -value } else { value }
        }
        Some(_) => return None,
    };
    if !scan.done() {
        return None;
    }
    let time = ((hour * 60 + minute) * 60 + second) * 1000 + milli;
    Some((time, offset))
}

/// `!Number.isNaN(Date.parse(value))` for a JSON value: a string `Date.parse` reads.
#[must_use]
pub fn is_iso_string(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|text| parse_date(text).is_some())
}

/// `String(value)` for a double: the shortest text that reads back, exponent form below 1e-6 and
/// from 1e21 up, as JavaScript prints it.
#[must_use]
pub fn js_number_to_string(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_owned();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.to_owned();
    }
    if value == 0.0 {
        return "0".to_owned();
    }
    let abs = value.abs();
    if !(1e-6..1e21).contains(&abs) {
        let text = format!("{value:e}");
        return match text.split_once('e') {
            Some((mantissa, exponent)) if !exponent.starts_with('-') => {
                format!("{mantissa}e+{exponent}")
            }
            _ => text,
        };
    }
    format!("{value}")
}

/// `value.toFixed(digits)`: rounds half away from zero on the exact binary value, as JS does.
#[must_use]
pub fn to_fixed(value: f64, digits: usize) -> String {
    if !value.is_finite() || value.abs() >= 1e21 {
        return js_number_to_string(value);
    }
    if value < 0.0 {
        return format!("-{}", to_fixed(-value, digits));
    }
    // Exact digits well past the cut; only the first digit after it decides the rounding.
    let exact = format!("{:.*}", digits + 30, value);
    let (whole, fraction) = exact.split_once('.').unwrap_or((exact.as_str(), ""));
    let mut kept: Vec<u8> = whole.bytes().chain(fraction.bytes().take(digits)).collect();
    if fraction.as_bytes().get(digits).is_some_and(|b| *b >= b'5') {
        let mut index = kept.len();
        loop {
            if index == 0 {
                kept.insert(0, b'1');
                break;
            }
            index -= 1;
            if kept[index] == b'9' {
                kept[index] = b'0';
            } else {
                kept[index] += 1;
                break;
            }
        }
    }
    let split = kept.len() - digits;
    let text = String::from_utf8_lossy(&kept).into_owned();
    if digits == 0 {
        return text;
    }
    format!("{}.{}", &text[..split], &text[split..])
}

/// `a < b` on JS strings: UTF-16 code unit order.
#[must_use]
pub fn cmp_utf16(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// ICU root order of the printable ASCII punctuation and symbols, as `localeCompare` sorts them.
const ICU_PUNCTUATION: &str = " _-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$";

/// The primary weight of one character: punctuation in ICU order, then digits, then letters with
/// case folded, then everything else by code point.
fn primary_weight(ch: char) -> u32 {
    if let Some(index) = ICU_PUNCTUATION.find(ch) {
        // The table is ASCII, so the byte index is the rank.
        return u32::try_from(index).unwrap_or(0);
    }
    if ch.is_ascii_digit() {
        return 100 + u32::from(ch) - u32::from('0');
    }
    if ch.is_ascii_alphabetic() {
        return 200 + u32::from(ch.to_ascii_lowercase()) - u32::from('a');
    }
    1000 + u32::from(ch)
}

/// `a.localeCompare(b)` approximated for ASCII keys: ICU root order (punctuation, digits, then
/// letters, case ignored), then lowercase before uppercase at the first case difference, then code
/// points. Non-ASCII text sorts after ASCII by code point, which ICU does not do.
#[must_use]
pub fn locale_compare(a: &str, b: &str) -> Ordering {
    let primary = a
        .chars()
        .map(primary_weight)
        .cmp(b.chars().map(primary_weight));
    if primary != Ordering::Equal {
        return primary;
    }
    for (x, y) in a.chars().zip(b.chars()) {
        if x != y {
            if x.is_ascii_lowercase() && y.is_ascii_uppercase() {
                return Ordering::Less;
            }
            if x.is_ascii_uppercase() && y.is_ascii_lowercase() {
                return Ordering::Greater;
            }
        }
    }
    a.cmp(b)
}

/// Whether Node's `path` module on this platform is `path.win32`.
const WINDOWS: bool = cfg!(windows);

fn is_path_separator(ch: char) -> bool {
    ch == '/' || (WINDOWS && ch == '\\')
}

/// The root of a path as Node keeps it (`/`, `\\`, `C:`, `C:\\`, `\\\\server\\share\\`), and the rest.
fn split_root(path: &str) -> (String, &str) {
    if !WINDOWS {
        return match path.strip_prefix('/') {
            Some(rest) => ("/".to_owned(), rest),
            None => (String::new(), path),
        };
    }
    let bytes = path.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        let rest = &path[2..];
        return match rest.chars().next() {
            Some(ch) if is_path_separator(ch) => (format!("{}\\", &path[..2]), &rest[1..]),
            _ => (path[..2].to_owned(), rest),
        };
    }
    let mut chars = path.chars();
    let first = chars.next().is_some_and(is_path_separator);
    let second = chars.next().is_some_and(is_path_separator);
    if first && second {
        let parts: Vec<&str> = path[2..].splitn(3, is_path_separator).collect();
        if parts.len() >= 2 && !parts[0].is_empty() && !parts[1].is_empty() {
            let rest = parts.get(2).copied().unwrap_or("");
            return (format!("\\\\{}\\{}\\", parts[0], parts[1]), rest);
        }
    }
    if first {
        return ("\\".to_owned(), &path[1..]);
    }
    (String::new(), path)
}

/// `path.normalize(path)` of Node on this platform.
#[must_use]
pub fn node_normalize(path: &str) -> String {
    if path.is_empty() {
        return ".".to_owned();
    }
    let sep = if WINDOWS { "\\" } else { "/" };
    let (root, rest) = split_root(path);
    let absolute = root.ends_with(sep);
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split(is_path_separator) {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            ".." if absolute => {}
            _ => parts.push(part),
        }
    }
    let mut body = parts.join(sep);
    let trailing = path.chars().last().is_some_and(is_path_separator);
    if body.is_empty() && !absolute {
        body.push('.');
    }
    if trailing && !body.is_empty() {
        body.push_str(sep);
    }
    format!("{root}{body}")
}

/// `path.join(...parts)` of Node on this platform.
#[must_use]
pub fn node_join(parts: &[&str]) -> String {
    let sep = if WINDOWS { "\\" } else { "/" };
    let joined = parts
        .iter()
        .filter(|part| !part.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(sep);
    node_normalize(&joined)
}

/// `path.basename(path, ext)` of Node on this platform.
#[must_use]
pub fn node_basename<'a>(path: &'a str, ext: Option<&str>) -> &'a str {
    let (root, rest) = split_root(path);
    let rest = if root.is_empty() { path } else { rest };
    let trimmed = rest.trim_end_matches(is_path_separator);
    let name = trimmed.rsplit(is_path_separator).next().unwrap_or(trimmed);
    match ext {
        Some(ext) if name != ext => name.strip_suffix(ext).unwrap_or(name),
        _ => name,
    }
}

/// `path.dirname(path)` of Node on this platform.
#[must_use]
pub fn node_dirname(path: &str) -> String {
    let (root, rest) = split_root(path);
    let trimmed = rest.trim_end_matches(is_path_separator);
    match trimmed.rfind(is_path_separator) {
        Some(index) => format!("{root}{}", &trimmed[..index]),
        None if root.is_empty() => ".".to_owned(),
        None => root,
    }
}

/// A JSON value with its keys in the order they are written, for `stringify`.
#[derive(Debug, Clone, PartialEq)]
pub enum JsonOut {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// A whole number.
    Int(i64),
    /// Any other number, printed as JavaScript prints it.
    Number(f64),
    /// A string.
    String(String),
    /// An array.
    Array(Vec<JsonOut>),
    /// An object, its keys in insertion order (`stringify` moves index-like keys first, as JS does).
    Object(Vec<(String, JsonOut)>),
}

/// Whether a key is an array index, which a JS object keeps before its other keys, ascending.
fn array_index(key: &str) -> Option<u32> {
    if key.is_empty() || (key.len() > 1 && key.starts_with('0')) {
        return None;
    }
    key.parse::<u32>().ok().filter(|index| *index != u32::MAX)
}

/// `JSON.stringify(value, null, indent)`; `indent` 0 writes the compact form.
#[must_use]
pub fn stringify(value: &JsonOut, indent: usize) -> String {
    let mut out = String::new();
    write_json(&mut out, value, indent, 0);
    out
}

fn write_json(out: &mut String, value: &JsonOut, indent: usize, depth: usize) {
    match value {
        JsonOut::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        JsonOut::Int(int) => out.push_str(&int.to_string()),
        JsonOut::Number(number) if number.is_finite() => {
            out.push_str(&js_number_to_string(*number));
        }
        // JSON.stringify writes NaN and the infinities as null.
        JsonOut::Null | JsonOut::Number(_) => out.push_str("null"),
        JsonOut::String(text) => write_string(out, text),
        JsonOut::Array(items) => {
            let entries: Vec<(Option<&str>, &JsonOut)> =
                items.iter().map(|item| (None, item)).collect();
            write_container(out, ('[', ']'), &entries, indent, depth);
        }
        JsonOut::Object(fields) => {
            let mut ordered: Vec<&(String, JsonOut)> = fields.iter().collect();
            ordered.sort_by_key(|(key, _)| array_index(key).map_or((1, 0), |index| (0, index)));
            let entries: Vec<(Option<&str>, &JsonOut)> = ordered
                .iter()
                .map(|(key, item)| (Some(key.as_str()), item))
                .collect();
            write_container(out, ('{', '}'), &entries, indent, depth);
        }
    }
}

fn write_container(
    out: &mut String,
    (open, close): (char, char),
    entries: &[(Option<&str>, &JsonOut)],
    indent: usize,
    depth: usize,
) {
    out.push(open);
    if entries.is_empty() {
        out.push(close);
        return;
    }
    for (index, (key, item)) in entries.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        if indent > 0 {
            out.push('\n');
            out.push_str(&" ".repeat(indent * (depth + 1)));
        }
        if let Some(key) = key {
            write_string(out, key);
            out.push(':');
            if indent > 0 {
                out.push(' ');
            }
        }
        write_json(out, item, indent, depth + 1);
    }
    if indent > 0 {
        out.push('\n');
        out.push_str(&" ".repeat(indent * depth));
    }
    out.push(close);
}

fn write_string(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            control if u32::from(control) < 0x20 => {
                // Writing to a String cannot fail.
                let _ = write!(out, "\\u{:04x}", u32::from(control));
            }
            other => out.push(other),
        }
    }
    out.push('"');
}
