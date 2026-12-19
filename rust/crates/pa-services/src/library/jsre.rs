//! The JavaScript string and regex semantics the library ports depend on: what `\s`,
//! `.`, `trim()`, `split(/\r?\n/)` and `localeCompare` mean in Node, so Rust output equals Node's.

use std::cmp::Ordering;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

/// The characters JS `\s` and `trim()` treat as white space, as a regex class body.
pub(crate) const WS: &str = r"\t\n\x{0B}\x{0C}\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}";

/// The JS `.`: anything but a line terminator, as a regex class.
pub(crate) const DOT: &str = r"[^\n\r\x{2028}\x{2029}]";

/// Compiles a regex literal of this crate; a bad literal is a bug the tests catch.
#[expect(
    clippy::expect_used,
    reason = "the patterns are literals exercised by the tests of their callers"
)]
pub(crate) fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("built-in regex is valid")
}

/// Whether JS counts `c` as white space (`WhiteSpace` or `LineTerminator`).
pub(crate) fn is_js_space(c: char) -> bool {
    matches!(
        u32::from(c),
        0x09..=0x0D | 0x20 | 0xA0 | 0x1680 | 0x2000..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000 | 0xFEFF
    )
}

/// Whether JS `.` refuses `c`.
pub(crate) fn is_line_terminator(c: char) -> bool {
    matches!(u32::from(c), 0x0A | 0x0D | 0x2028 | 0x2029)
}

/// JS `String.prototype.trim`.
pub(crate) fn trim_js(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

/// JS `text.split(/\r?\n/)`.
pub(crate) fn split_lines(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = text.split('\n').collect();
    let last = lines.len().saturating_sub(1);
    for line in lines.iter_mut().take(last) {
        *line = line.strip_suffix('\r').unwrap_or(line);
    }
    lines
}

/// JS `value.replace(/^(['"])(.*)\1$/, '$2')`: strips one pair of matching quotes.
pub(crate) fn unquote(value: &str) -> &str {
    let mut chars = value.chars();
    match (chars.next(), chars.next_back()) {
        (Some(open @ ('\'' | '"')), Some(close)) if open == close => {
            let inner = &value[1..value.len() - 1];
            if inner.chars().any(is_line_terminator) {
                value
            } else {
                inner
            }
        }
        _ => value,
    }
}

static LINE_END: LazyLock<Regex> = LazyLock::new(|| re(r"\r?\n$"));

/// JS `/\r?\n$/.test(text)`.
pub(crate) fn ends_with_newline(text: &str) -> bool {
    LINE_END.is_match(text)
}

/// The collation weight of one character under ICU's root order: white space, punctuation,
/// symbols, digits, then letters; letters compare case-insensitively at this level.
fn primary(c: char) -> (u8, u32) {
    const PUNCT: &str = "_-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$";
    if c.is_whitespace() {
        return (0, u32::from(c));
    }
    if let Some(at) = PUNCT.find(c) {
        return (1, u32::try_from(at).unwrap_or(u32::MAX));
    }
    if c.is_ascii_digit() {
        return (3, u32::from(c));
    }
    if c.is_alphabetic() {
        let lower = c.to_lowercase().next().unwrap_or(c);
        return (4, u32::from(lower));
    }
    (2, u32::from(c))
}

/// An approximation of JS `a.localeCompare(b)` (ICU root collation): ASCII ordering follows ICU
/// (punctuation, digits, letters; case ignored first, lower case before upper case on a tie).
/// Accented letters sort by their lower-case code point after the ASCII letters, which can differ
/// from ICU, whose accent weights are secondary.
pub(crate) fn locale_compare(left: &str, right: &str) -> Ordering {
    let by_primary = left.chars().map(primary).cmp(right.chars().map(primary));
    if by_primary != Ordering::Equal {
        return by_primary;
    }
    for (a, b) in left.chars().zip(right.chars()) {
        if a != b {
            // Same primary weight, so they differ by case: lower case first.
            return if a.is_lowercase() {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
    }
    Ordering::Equal
}

/// JS `String(number)` for the numbers a SQLite column holds.
pub(crate) fn number_to_string(value: f64) -> String {
    if value.is_finite() && value.fract() == 0.0 && value.abs() < 1e21 {
        format!("{value:.0}")
    } else {
        value.to_string()
    }
}

/// JS truthiness of a JSON value.
pub(crate) fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|n| n != 0.0 && !n.is_nan()),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}
