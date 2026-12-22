use std::cmp::Ordering;

use super::jsre::{
    ends_with_newline, locale_compare, number_to_string, split_lines, trim_js, unquote,
};

#[test]
fn trim_js_should_trim_the_bom_and_nbsp_that_str_trim_keeps() {
    let padded = format!("{}{} a b {}", '\u{feff}', '\u{a0}', '\u{2028}');
    assert_eq!(trim_js(&padded), "a b");
}

#[test]
fn split_lines_should_drop_the_cr_of_each_line_but_the_last() {
    assert_eq!(split_lines("a\r\nb\nc\r"), vec!["a", "b", "c\r"]);
}

#[test]
fn unquote_should_strip_one_matching_pair_only() {
    assert_eq!(unquote("\"x y\""), "x y");
    assert_eq!(unquote("'x\""), "'x\"");
    assert_eq!(unquote("\""), "\"");
    assert_eq!(unquote("''"), "");
}

#[test]
fn locale_compare_should_put_punctuation_before_digits_before_letters() {
    assert_eq!(locale_compare("a-b", "ab"), Ordering::Less);
    assert_eq!(locale_compare("a1", "ab"), Ordering::Less);
    assert_eq!(locale_compare("alpha", "Beta Skill"), Ordering::Less);
    assert_eq!(locale_compare("Beta Skill", "big"), Ordering::Less);
}

#[test]
fn locale_compare_should_put_lower_case_first_on_a_tie() {
    assert_eq!(locale_compare("a", "A"), Ordering::Less);
    assert_eq!(locale_compare("Ab", "aB"), Ordering::Greater);
}

#[test]
fn number_to_string_should_print_whole_numbers_without_a_fraction() {
    assert_eq!(number_to_string(1_700_000_000.0), "1700000000");
    assert_eq!(number_to_string(1.5), "1.5");
}

#[test]
fn ends_with_newline_should_match_a_final_crlf() {
    assert!(ends_with_newline("a\r\n"));
    assert!(!ends_with_newline("a"));
}
