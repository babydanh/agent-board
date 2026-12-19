//! Parsing of log lines and the UTF-16 arithmetic of text pieces.

use pa_protocol::messages::CompanySessionLogEntry;
use serde_json::Value;

/// One line is a log entry when it is a JSON object with a numeric `seq`, string `at` and `kind`, a
/// numeric `runEpoch` and a string `text` (Node's `isLogEntry`, which does not look at anything else).
fn loose_entry(line: &str) -> Option<Value> {
    if line.is_empty() {
        return None;
    }
    let value: Value = serde_json::from_str(line).ok()?;
    let row = value.as_object()?;
    let valid = row.get("seq").is_some_and(Value::is_number)
        && row.get("at").is_some_and(Value::is_string)
        && row.get("kind").is_some_and(Value::is_string)
        && row.get("runEpoch").is_some_and(Value::is_number)
        && row.get("text").is_some_and(Value::is_string);
    valid.then_some(value)
}

/// Whether `line` is a log entry (it survives a trim).
pub(super) fn is_log_line(line: &str) -> bool {
    loose_entry(line).is_some()
}

/// The entries of a log file, in file order. A fragment, a line that is not an entry, and a line
/// the wire type rejects (an unknown kind or an extra field) are skipped.
pub(super) fn parse_entries(content: &str) -> Vec<CompanySessionLogEntry> {
    content
        .split('\n')
        .filter_map(loose_entry)
        .filter_map(|value| serde_json::from_value(value).ok())
        .collect()
}

/// One past the highest `seq` any entry line carries; 0 for an empty log.
pub(super) fn next_sequence(content: &str) -> i64 {
    content
        .split('\n')
        .filter_map(loose_entry)
        .filter_map(|value| value.get("seq").and_then(Value::as_i64))
        .fold(0, |next, seq| next.max(seq.saturating_add(1)))
}

/// UTF-16 length, JavaScript's `String.length`.
pub(super) fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// Byte index where a piece of at most `max` UTF-16 units ends without splitting a surrogate
/// pair (Node's `pieceEnd`, on byte offsets).
pub(super) fn piece_end(text: &str, max: usize) -> usize {
    let mut units = 0;
    for (index, c) in text.char_indices() {
        units += c.len_utf16();
        if units > max {
            return index;
        }
    }
    text.len()
}
