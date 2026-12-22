//! Port of `withoutTerminalEscapes` from `core/src/terminalText.ts` (tests:
//! `webview-ui/test/terminalText.test.ts`, ported in `text_tests.rs`): terminal text as a person
//! reads it, with the escape sequences a terminal screen carries (colours, cursor moves, window
//! titles) dropped. The regex is ported by hand; it matches the same sequences, left to right.

const ESC: char = '\u{1b}';
const BEL: char = '\u{7}';

/// The length in chars of the escape sequence at the start of `rest` (which starts with ESC), or
/// `None` when none matches there. Tries, in the regex's order: CSI (`ESC [ params inter final`),
/// OSC (`ESC ] … BEL` or `ESC ] … ESC \\`), then a two-byte `ESC x` with x in `@`–`Z` or `\\`–`_`.
fn escape_len(rest: &[char]) -> Option<usize> {
    let next = *rest.get(1)?;
    if next == '[' {
        let mut at = 2;
        while rest.get(at).is_some_and(|c| ('0'..='?').contains(c)) {
            at += 1;
        }
        while rest.get(at).is_some_and(|c| (' '..='/').contains(c)) {
            at += 1;
        }
        if rest.get(at).is_some_and(|c| ('@'..='~').contains(c)) {
            return Some(at + 1);
        }
    }
    if next == ']' {
        let mut at = 2;
        while rest.get(at).is_some_and(|c| *c != BEL && *c != ESC) {
            at += 1;
        }
        match rest.get(at) {
            Some(&BEL) => return Some(at + 1),
            Some(&ESC) if rest.get(at + 1) == Some(&'\\') => return Some(at + 2),
            _ => {}
        }
    }
    (('@'..='Z').contains(&next) || ('\\'..='_').contains(&next)).then_some(2)
}

/// `withoutTerminalEscapes(text)`: the text with every CSI, OSC and two-byte escape removed.
#[must_use]
pub fn without_terminal_escapes(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < chars.len() {
        if chars[at] == ESC
            && let Some(len) = escape_len(&chars[at..])
        {
            at += len;
            continue;
        }
        out.push(chars[at]);
        at += 1;
    }
    out
}
