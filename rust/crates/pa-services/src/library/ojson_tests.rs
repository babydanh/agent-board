use super::ojson::Json;

fn keys(json: &Json) -> Vec<String> {
    json.entries()
        .into_iter()
        .map(|(key, _)| key.to_owned())
        .collect()
}

#[test]
fn parse_should_keep_the_key_order_of_the_file() {
    let json = Json::parse(r#"{"b":1,"a":2}"#).expect("valid");
    assert_eq!(keys(&json), ["b", "a"]);
}

#[test]
fn entries_should_list_integer_keys_first_in_ascending_order() {
    let json = Json::parse(r#"{"b":1,"2":1,"1":1,"a":1,"10":1}"#).expect("valid");
    assert_eq!(keys(&json), ["1", "2", "10", "b", "a"]);
}

#[test]
fn parse_should_let_a_duplicate_key_keep_its_first_place_with_the_last_value() {
    let json = Json::parse(r#"{"a":1,"b":2,"a":3}"#).expect("valid");
    assert_eq!(keys(&json), ["a", "b"]);
    assert_eq!(json.get("a"), Some(&Json::Num(3.0)));
}

#[test]
fn to_pretty_should_match_json_stringify_with_two_spaces() {
    let json = Json::parse(r#"{"a":[1,2],"b":{},"c":[],"d":{"e":null,"f":true}}"#).expect("valid");
    assert_eq!(
        json.to_pretty(),
        "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": {},\n  \"c\": [],\n  \"d\": {\n    \"e\": null,\n    \"f\": true\n  }\n}"
    );
}

#[test]
fn to_pretty_should_print_numbers_the_way_javascript_does() {
    let json =
        Json::parse("[1.0,1e21,0.5,-0,1e-7,123456789012345680000,100000000000000000000,0.000001]")
            .expect("valid");
    assert_eq!(
        json.to_pretty(),
        "[\n  1,\n  1e+21,\n  0.5,\n  0,\n  1e-7,\n  123456789012345680000,\n  100000000000000000000,\n  0.000001\n]"
    );
}

#[test]
fn to_pretty_should_escape_strings_the_way_json_stringify_does() {
    let text = format!("a\"b\\c\n{}{}é", '\u{1}', '\u{2028}');
    let printed = Json::Str(text).to_pretty();
    assert_eq!(printed, format!("\"a\\\"b\\\\c\\n\\u0001{}é\"", '\u{2028}'));
}

#[test]
fn parse_should_read_escapes_and_surrogate_pairs() {
    let json = Json::parse(r#""a\u00e9\n\ud83d\ude00""#).expect("valid");
    assert_eq!(json, Json::Str(format!("aé\n{}", '\u{1F600}')));
}

#[test]
fn parse_should_refuse_what_json_parse_refuses() {
    for bad in [
        "",
        "{",
        "[1,]",
        "{\"a\":1,}",
        "01",
        "'a'",
        "{a:1}",
        "[1] x",
        "\u{a0}{}",
        "\"a\nb\"",
        "+1",
        ".5",
        "1.",
        "nul",
    ] {
        assert!(Json::parse(bad).is_err(), "{bad:?} must not parse");
    }
}

#[test]
fn parse_should_accept_the_whitespace_json_allows() {
    assert!(Json::parse(" \t\r\n{ \"a\" : [ 1 , 2 ] } \n").is_ok());
}

#[test]
fn set_should_replace_in_place_or_append() {
    let mut json = Json::parse(r#"{"a":1,"b":2}"#).expect("valid");
    json.set("a", Json::Num(5.0));
    json.set("c", Json::Bool(true));
    assert_eq!(keys(&json), ["a", "b", "c"]);
    assert_eq!(json.get("a"), Some(&Json::Num(5.0)));
}
