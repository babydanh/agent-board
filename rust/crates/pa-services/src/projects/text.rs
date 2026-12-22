//! JavaScript string semantics the projects code depends on: lengths and
//! slices in UTF-16 units, `trim` and the regex class `\s`.

use crate::ledger::text::{js_len, js_prefix};

/// A character JavaScript's `\s` and `trim` treat as space (U+0085 is not one).
pub(crate) fn is_js_space(ch: char) -> bool {
    ch != '\u{85}' && (ch.is_whitespace() || ch == '\u{feff}')
}

/// `String.prototype.trim`.
pub(crate) fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

/// `text.replace(/\s+/g, ' ')`.
pub(crate) fn collapse_spaces(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_space = false;
    for ch in text.chars() {
        if is_js_space(ch) {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(ch);
            in_space = false;
        }
    }
    out
}

/// `clip`: the text as it is, or its first `max - 1` UTF-16 units and an ellipsis.
pub(crate) fn clip(text: &str, max: usize) -> String {
    if js_len(text) <= max {
        return text.to_owned();
    }
    format!("{}…", js_prefix(text, max.saturating_sub(1)))
}

/// `text.slice(0, max)` when longer than `max` UTF-16 units.
pub(crate) fn js_cut(text: &str, max: usize) -> String {
    if js_len(text) > max {
        js_prefix(text, max)
    } else {
        text.to_owned()
    }
}

/// `text.slice(-count)` in UTF-16 units; a pair cut in half is left out.
pub(crate) fn js_suffix(text: &str, count: usize) -> &str {
    let mut units = 0;
    let mut start = text.len();
    for (index, ch) in text.char_indices().rev() {
        units += ch.len_utf16();
        if units > count {
            break;
        }
        start = index;
    }
    &text[start..]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapse_should_fold_runs_of_js_space_and_keep_nel() {
        assert_eq!(collapse_spaces("a \n\t b\u{85}c\u{feff}d"), "a b\u{85}c d");
    }

    #[test]
    fn clip_should_count_utf16_units() {
        assert_eq!(clip("abcdef", 4), "abc…");
        assert_eq!(clip("abcd", 4), "abcd");
    }

    #[test]
    fn suffix_should_take_the_last_units() {
        assert_eq!(js_suffix("session-12345678", 8), "12345678");
        assert_eq!(js_suffix("ab", 8), "ab");
    }
}
