//! Pins the JavaScript helpers against what Node 24 prints for the same input.

use std::cmp::Ordering;

use serde_json::json;

use super::js::{
    JsonOut, clip, cmp_utf16, js_number, js_number_to_string, js_trim, locale_compare,
    node_basename, node_join, parse_date, stringify, to_fixed, to_iso_string, utf16_len,
    utf16_slice,
};

#[test]
fn utf16_lengths_and_slices_should_count_code_units() {
    assert_eq!(utf16_len("việc"), 4);
    assert_eq!(utf16_len("😀"), 2);
    assert_eq!(utf16_slice("abcdef", 1, Some(3)), "bc");
    assert_eq!(utf16_slice("a😀b", 0, Some(2)), "a");
    assert_eq!(utf16_slice("a😀b", 0, Some(3)), "a😀");
    assert_eq!(utf16_slice("abc", 3, None), "");
    assert_eq!(utf16_slice("abc", 1, None), "bc");
}

#[test]
fn clip_should_keep_short_text_and_cut_long_text_by_code_points() {
    assert_eq!(clip("abc", 3), "abc");
    assert_eq!(clip("abcd", 3), "abc");
    // Two code points, four code units: over a limit of 3, cut to 3 code points (all of it).
    assert_eq!(clip("😀😀", 3), "😀😀");
}

#[test]
fn js_trim_should_drop_the_js_white_space_set() {
    assert_eq!(js_trim("\u{feff} a \u{a0}\n"), "a");
    // U+0085 is not JS white space.
    assert_eq!(js_trim("\u{85}a"), "\u{85}a");
}

#[test]
fn to_iso_string_should_print_like_date_to_iso_string() {
    assert_eq!(to_iso_string(1_777_622_400_000), "2026-05-01T08:00:00.000Z");
    assert_eq!(to_iso_string(0), "1970-01-01T00:00:00.000Z");
    assert_eq!(to_iso_string(-1), "1969-12-31T23:59:59.999Z");
}

#[test]
fn parse_date_should_read_the_iso_forms_v8_reads() {
    let cases: &[(&str, Option<i64>)] = &[
        ("2026-05-01T08:00:00.000Z", Some(1_777_622_400_000)),
        ("2026-02-30", Some(1_772_409_600_000)),
        ("2026-13-01", None),
        ("2026", Some(1_767_225_600_000)),
        ("2026-05", Some(1_777_593_600_000)),
        ("2026-05-01T08:00Z", Some(1_777_622_400_000)),
        ("2026-05-01T24:00:00Z", Some(1_777_680_000_000)),
        ("2026-05-01T24:00:01Z", None),
        ("2026-05-01T08:00:00.1234567Z", Some(1_777_622_400_123)),
        ("2026-05-01T08:00:00+07:00", Some(1_777_597_200_000)),
        ("+002026-05-01T00:00:00Z", Some(1_777_593_600_000)),
        ("2026-05-01t08:00:00z", Some(1_777_622_400_000)),
        ("2026-05-01T8:00:00Z", None),
        ("2026-05-01T08:60:00Z", None),
        ("2026-05-32", None),
        ("2026-05-01T08:00:00.Z", None),
        ("  2026-05-01T08:00:00Z", None),
        ("2026-05-01T08:00:00Z ", None),
        ("2026-04-31", Some(1_777_593_600_000)),
        ("2026-00-10", None),
        ("2026-05-00", None),
        ("x", None),
        ("", None),
    ];
    for (text, expected) in cases {
        assert_eq!(parse_date(text), *expected, "{text}");
    }
}

#[test]
fn numbers_should_print_and_round_like_javascript() {
    assert_eq!(js_number_to_string(2.0), "2");
    assert_eq!(js_number_to_string(1.5), "1.5");
    assert_eq!(js_number_to_string(1e21), "1e+21");
    assert_eq!(js_number_to_string(1.5e-7), "1.5e-7");
    assert_eq!(to_fixed(0.25, 1), "0.3");
    assert_eq!(to_fixed(0.05, 1), "0.1");
    assert_eq!(to_fixed(1.25, 1), "1.3");
    assert_eq!(to_fixed(1.45, 1), "1.4");
    assert_eq!(to_fixed(2.5, 1), "2.5");
    assert_eq!(to_fixed(9.96, 1), "10.0");
    assert_eq!(js_number(" 12 "), Some(12.0));
    assert_eq!(js_number(""), Some(0.0));
    assert_eq!(js_number("abc"), None);
    assert_eq!(js_number("inf"), None);
}

#[test]
fn locale_compare_should_sort_ascii_like_icu() {
    let mut keys = vec![
        "session:b",
        "session:A",
        "session:a",
        "herdr:x",
        "session:_a",
        "session:-a",
        "session:1",
    ];
    keys.sort_by(|a, b| locale_compare(a, b));
    assert_eq!(
        keys,
        [
            "herdr:x",
            "session:_a",
            "session:-a",
            "session:1",
            "session:a",
            "session:A",
            "session:b"
        ]
    );
    assert_eq!(locale_compare("aB", "Ab"), Ordering::Less);
    assert_eq!(cmp_utf16("\u{ffff}", "😀"), Ordering::Greater);
}

#[test]
fn node_paths_should_join_and_name_like_node() {
    if cfg!(windows) {
        assert_eq!(
            node_join(&["/work/app", ".worktrees", "squad-1"]),
            "\\work\\app\\.worktrees\\squad-1"
        );
        assert_eq!(node_join(&["V:/a/", "b"]), "V:\\a\\b");
        assert_eq!(node_basename("V:\\a\\b.md", Some(".md")), "b");
    } else {
        assert_eq!(
            node_join(&["/work/app", ".worktrees", "squad-1"]),
            "/work/app/.worktrees/squad-1"
        );
        assert_eq!(node_basename("/a/b.md", Some(".md")), "b");
    }
    assert_eq!(node_basename(".md", Some(".md")), ".md");
}

#[test]
fn stringify_should_match_json_stringify_with_two_spaces() {
    let value = JsonOut::Object(vec![
        (
            "b".to_owned(),
            JsonOut::Array(vec![JsonOut::Int(1), JsonOut::Number(1.5)]),
        ),
        ("10".to_owned(), JsonOut::Object(vec![])),
        ("2".to_owned(), JsonOut::Array(vec![])),
        ("s".to_owned(), JsonOut::String("a\"\\\n\u{1}ệ".to_owned())),
        ("n".to_owned(), JsonOut::Null),
    ]);
    let expected = "{\n  \"2\": [],\n  \"10\": {},\n  \"b\": [\n    1,\n    1.5\n  ],\n  \"s\": \"a\\\"\\\\\\n\\u0001ệ\",\n  \"n\": null\n}";
    assert_eq!(stringify(&value, 2), expected);
    assert_eq!(
        stringify(&JsonOut::Array(vec![JsonOut::Bool(true)]), 0),
        "[true]"
    );
    // The text reads back to the same value.
    let back: serde_json::Value = serde_json::from_str(&stringify(&value, 2)).unwrap();
    assert_eq!(back["s"], json!("a\"\\\n\u{1}ệ"));
}
