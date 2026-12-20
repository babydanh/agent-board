//! Ports `webview-ui/test/terminalText.test.ts` (the tests of `core/src/terminalText.ts`).

use super::text::without_terminal_escapes;

// terminalText.test.ts > drops colour, cursor and title sequences and keeps the words, Vietnamese included
#[test]
fn drops_colour_cursor_and_title_sequences_and_keeps_the_words() {
    let screen = "\u{1b}[0m\u{1b}[1mĐã kiểm lại trạng thái:\u{1b}[0m \u{1b}[38;2;177;185;249mgit status\u{1b}[0m\u{1b}[2K\u{1b}]0;claude\u{7} xong";
    assert_eq!(
        without_terminal_escapes(screen),
        "Đã kiểm lại trạng thái: git status xong"
    );
}

// terminalText.test.ts > leaves plain text, brackets and a lone ESC-free "[0m" alone
#[test]
fn leaves_plain_text_and_brackets_alone() {
    assert_eq!(
        without_terminal_escapes("mảng [0m] và a[1]"),
        "mảng [0m] và a[1]"
    );
}

// Extra (no Node test): the regex's other branches, checked against Node's replace.
#[test]
fn handles_two_byte_sequences_osc_with_st_and_broken_sequences_like_the_regex() {
    // OSC ended by ESC \\.
    assert_eq!(without_terminal_escapes("a\u{1b}]2;t\u{1b}\\b"), "ab");
    // Two-byte ESC sequences: ESC ] when no OSC terminator follows. ESC = is outside `[@-Z\\-_]`
    // and stays, as Node's replace leaves it.
    assert_eq!(without_terminal_escapes("a\u{1b}=b\u{1b}]c"), "a\u{1b}=bc");
    // ESC [ with no final byte is left alone, and so is ESC [ (not in the two-byte class).
    assert_eq!(without_terminal_escapes("a\u{1b}[12"), "a\u{1b}[12");
    // A lone ESC at the end stays.
    assert_eq!(without_terminal_escapes("a\u{1b}"), "a\u{1b}");
}
