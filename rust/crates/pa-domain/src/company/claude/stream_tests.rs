use super::stream::{LineSplitter, TextCapture, Utf8Decoder};

#[test]
fn the_decoder_should_join_a_multibyte_char_split_across_chunks() {
    let bytes = "é".as_bytes();
    let mut decoder = Utf8Decoder::default();
    assert_eq!(decoder.write(&bytes[..1]), "");
    assert_eq!(decoder.write(&bytes[1..]), "é");
    assert_eq!(decoder.finish(), "");
}

#[test]
fn the_decoder_should_replace_an_invalid_byte_and_an_unfinished_tail() {
    let mut decoder = Utf8Decoder::default();
    assert_eq!(decoder.write(&[b'a', 0xff, b'b']), "a\u{fffd}b");
    assert_eq!(decoder.write(&"é".as_bytes()[..1]), "");
    assert_eq!(decoder.finish(), "\u{fffd}");
}

#[test]
fn the_splitter_should_hand_over_whole_lines_across_chunks() {
    let mut lines = LineSplitter::new(100);
    assert_eq!(lines.push(b"one\ntw"), ["one"]);
    assert_eq!(lines.push(b"o\n\nthree"), ["two", ""]);
    assert_eq!(lines.end(), ["three"]);
}

#[test]
fn the_splitter_should_drop_a_line_longer_than_the_limit_whole() {
    let mut lines = LineSplitter::new(5);
    assert_eq!(lines.push(b"abcdefgh"), Vec::<String>::new());
    assert_eq!(lines.push(b"ij\nok\n"), ["ok"]);
}

#[test]
fn the_splitter_should_drop_an_overlong_last_line_at_the_end() {
    let mut lines = LineSplitter::new(3);
    assert_eq!(lines.push(b"abcdef"), Vec::<String>::new());
    assert_eq!(lines.end(), Vec::<String>::new());
}

#[test]
fn the_splitter_should_keep_a_carriage_return_for_the_parser_to_trim() {
    let mut lines = LineSplitter::new(100);
    assert_eq!(lines.push(b"a\r\n"), ["a\r"]);
}

#[test]
fn the_splitter_should_count_the_limit_in_utf16_units_like_node() {
    // "😀" is two UTF-16 units: a limit of 2 keeps it, a limit of 1 drops it.
    let mut keep = LineSplitter::new(2);
    assert_eq!(keep.push("😀\n".as_bytes()), ["😀"]);
    let mut drop = LineSplitter::new(1);
    assert_eq!(drop.push("😀\n".as_bytes()), Vec::<String>::new());
}

#[test]
fn the_capture_should_keep_text_up_to_the_cap_and_report_the_overflow() {
    let mut capture = TextCapture::new(4);
    assert!(capture.push(b"ab"));
    assert!(!capture.push(b"cdef"));
    assert_eq!(capture.text(), "abcd");
    assert!(!capture.push(b"more"));
    assert_eq!(capture.text(), "abcd");
}

#[test]
fn the_capture_should_accept_exactly_the_cap() {
    let mut capture = TextCapture::new(3);
    assert!(capture.push(b"abc"));
    assert_eq!(capture.text(), "abc");
}
