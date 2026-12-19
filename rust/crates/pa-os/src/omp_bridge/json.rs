//! JSON text exactly as JSON.stringify writes it for the frames the host builds: keys in the
//! order Node's object literals declare them (`serde_json`'s `Value` would sort them), strings
//! escaped as V8 escapes them, integers without a fraction.

use serde_json::{Number, Value};

/// One JSON object written key by key, in insertion order.
pub(crate) struct Obj(String);

impl Obj {
    pub(crate) fn new() -> Self {
        Self(String::from("{"))
    }

    /// Adds a key whose value is already JSON text.
    pub(crate) fn raw(mut self, key: &str, raw: &str) -> Self {
        if self.0.len() > 1 {
            self.0.push(',');
        }
        self.0.push_str(&quote(key));
        self.0.push(':');
        self.0.push_str(raw);
        self
    }

    pub(crate) fn str(self, key: &str, value: &str) -> Self {
        let text = quote(value);
        self.raw(key, &text)
    }

    pub(crate) fn num(self, key: &str, value: u64) -> Self {
        self.raw(key, &value.to_string())
    }

    pub(crate) fn bool(self, key: &str, value: bool) -> Self {
        self.raw(key, if value { "true" } else { "false" })
    }

    /// Adds the key only when the value is present (Node's conditional spread).
    pub(crate) fn opt_str(self, key: &str, value: Option<&str>) -> Self {
        match value {
            Some(value) => self.str(key, value),
            None => self,
        }
    }

    pub(crate) fn end(mut self) -> String {
        self.0.push('}');
        self.0
    }

    /// The object followed by the frame delimiter.
    pub(crate) fn frame(self) -> String {
        let mut text = self.end();
        text.push('\n');
        text
    }
}

/// A JSON string literal (`serde_json` escapes exactly the characters V8 escapes).
pub(crate) fn quote(value: &str) -> String {
    Value::String(value.to_owned()).to_string()
}

/// A JSON array of strings.
pub(crate) fn string_array(values: &[String]) -> String {
    let items: Vec<String> = values.iter().map(|value| quote(value)).collect();
    array(&items)
}

/// A JSON array of already written items.
pub(crate) fn array(items: &[String]) -> String {
    format!("[{}]", items.join(","))
}

/// An integral number as JSON.stringify prints it (2.0 is 2, -0 is 0).
pub(crate) fn integer(number: &Number) -> String {
    if number.is_i64() || number.is_u64() {
        return number.to_string();
    }
    let value = number.as_f64().unwrap_or(0.0);
    if value == 0.0 {
        return "0".to_owned();
    }
    if value.abs() < 1e21 {
        return format!("{value:.0}");
    }
    // V8 switches to exponent form from 1e21 on and always signs the exponent.
    let text = format!("{value:e}");
    match text.split_once('e') {
        Some((mantissa, exponent)) if !exponent.starts_with('-') => {
            format!("{mantissa}e+{exponent}")
        }
        _ => text,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Obj, integer, quote};

    #[test]
    fn an_object_keeps_the_declared_key_order() {
        let text = Obj::new()
            .num("v", 1)
            .str("t", "ack")
            .bool("ok", true)
            .end();
        assert_eq!(text, r#"{"v":1,"t":"ack","ok":true}"#);
    }

    #[test]
    fn strings_escape_control_characters_as_v8_does() {
        let expected = format!("\"a\\{}\\n\\\"\\\\\u{7f}\u{2028}\"", "u001b");
        assert_eq!(quote("a\u{1b}\n\"\\\u{7f}\u{2028}"), expected);
    }

    #[test]
    fn integral_numbers_print_without_a_fraction() {
        let cases = [
            (json!(2.0), "2"),
            (json!(-0.0), "0"),
            (json!(7), "7"),
            (json!(1e300), "1e+300"),
        ];
        for (value, expected) in cases {
            let number = value.as_number().cloned();
            assert_eq!(number.as_ref().map(integer).as_deref(), Some(expected));
        }
    }
}
