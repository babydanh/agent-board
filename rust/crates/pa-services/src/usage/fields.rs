//! Reading loosely-typed JSON the way `usageService.ts` does: a missing or
//! mistyped field reads as empty, never as an error.

use serde_json::{Number, Value};

static NULL: Value = Value::Null;

/// `ompJsonField`: a property of an object; anything else reads as null.
pub(crate) fn field<'a>(source: &'a Value, key: &str) -> &'a Value {
    source.get(key).unwrap_or(&NULL)
}

/// `ompStringField`: a string property; absent or non-string reads as empty.
pub(crate) fn string_field<'a>(source: &'a Value, key: &str) -> &'a str {
    field(source, key).as_str().unwrap_or("")
}

/// `ompNumberField`: a finite number property.
pub(crate) fn number_field(source: &Value, key: &str) -> Option<f64> {
    field(source, key)
        .as_f64()
        .filter(|value| value.is_finite())
}

/// `ompArrayField`: an array property; anything else reads as an empty list.
pub(crate) fn array_field<'a>(source: &'a Value, key: &str) -> &'a [Value] {
    field(source, key).as_array().map_or(&[], Vec::as_slice)
}

/// A JS number as JSON: integral values print without a fraction, as `JSON.stringify` does.
#[expect(
    clippy::cast_possible_truncation,
    reason = "guarded: the value is integral and below 2^53"
)]
pub(crate) fn num(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() < 9_007_199_254_740_992.0 {
        return Value::from(value as i64);
    }
    Number::from_f64(value).map_or(Value::Null, Value::Number)
}

/// `jsonFromOmpOutput`: the JSON that starts at the first line beginning with `{`.
///
/// # Errors
/// The message of the failure: no such line, or the text from it is not JSON.
pub(crate) fn json_from_omp_output(stdout: &str) -> Result<Value, String> {
    let start = json_line_start(stdout).ok_or("no JSON object line in output")?;
    serde_json::from_str(&stdout[start..]).map_err(|error| error.to_string())
}

/// Offset of the first `{` that begins a line (`/^\{/m`: after \n, \r, U+2028 or U+2029).
fn json_line_start(text: &str) -> Option<usize> {
    let mut previous: Option<char> = None;
    for (at, current) in text.char_indices() {
        let line_start =
            previous.is_none_or(|c| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}'));
        if line_start && current == '{' {
            return Some(at);
        }
        previous = Some(current);
    }
    None
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn string_field_should_read_a_string() {
        assert_eq!(string_field(&json!({"a": "x"}), "a"), "x");
    }

    #[test]
    fn string_field_should_be_empty_for_a_number() {
        assert_eq!(string_field(&json!({"a": 1}), "a"), "");
    }

    #[test]
    fn number_field_should_read_a_number() {
        assert_eq!(number_field(&json!({"a": 0.27}), "a"), Some(0.27));
    }

    #[test]
    fn number_field_should_skip_a_numeric_string() {
        assert_eq!(number_field(&json!({"a": "1"}), "a"), None);
    }

    #[test]
    fn array_field_should_be_empty_for_an_object() {
        assert_eq!(array_field(&json!({"a": {}}), "a").len(), 0);
    }

    #[test]
    fn field_should_be_null_for_a_non_object_source() {
        assert_eq!(field(&json!([1]), "a"), &Value::Null);
    }

    #[test]
    fn num_should_print_an_integral_value_without_a_fraction() {
        assert_eq!(num(27.0).to_string(), "27");
    }

    #[test]
    fn num_should_keep_a_fraction() {
        assert_eq!(num(0.27).to_string(), "0.27");
    }

    #[test]
    fn json_from_output_should_skip_progress_lines() {
        let out = "Syncing session files...\n{\"a\":1}\n";
        assert_eq!(json_from_omp_output(out), Ok(json!({"a": 1})));
    }

    #[test]
    fn json_from_output_should_fail_without_a_json_line() {
        assert_eq!(
            json_from_omp_output("not json"),
            Err("no JSON object line in output".to_owned())
        );
    }

    #[test]
    fn json_from_output_should_ignore_a_brace_inside_a_line() {
        assert!(json_from_omp_output("x {\"a\":1}").is_err());
    }

    #[test]
    fn json_from_output_should_fail_on_text_after_the_object() {
        assert!(json_from_omp_output("{\"a\":1}\ntrailing").is_err());
    }
}
