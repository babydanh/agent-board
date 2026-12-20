//! Tool-call arguments as an ordered JSON value.
//!
//! `serde_json::Value` sorts object keys, but the approval digest is a hash of Node's
//! `JSON.stringify(args)`, which keeps insertion order. [`ToolArgs`] keeps the order the wire
//! text had and prints it back the way `JSON.stringify` does.

use std::fmt::{self, Write as _};

use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};

/// One JSON value with object members in source order.
#[derive(Debug, Clone, PartialEq)]
pub enum JsonValue {
    /// `null`.
    Null,
    /// `true` / `false`.
    Bool(bool),
    /// Every JSON number is a double, as in `JSON.parse`.
    Number(f64),
    /// A string.
    String(String),
    /// An array.
    Array(Vec<JsonValue>),
    /// An object: members in first-seen order, a repeated key keeps its first position and its
    /// last value (as `JSON.parse` does).
    Object(Vec<(String, JsonValue)>),
}

/// The arguments object of one tool call.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolArgs(Vec<(String, JsonValue)>);

impl ToolArgs {
    /// Parses a JSON object.
    ///
    /// # Errors
    /// Invalid JSON, or a value that is not an object.
    pub fn parse(json: &str) -> Result<Self, serde_json::Error> {
        match serde_json::from_str::<JsonValue>(json)? {
            JsonValue::Object(members) => Ok(Self(members)),
            _ => Err(<serde_json::Error as de::Error>::custom(
                "tool args must be a JSON object",
            )),
        }
    }

    /// The value of `key`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&JsonValue> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// Node's `stringArg`: the value when it is a non-empty string.
    #[must_use]
    pub fn string(&self, key: &str) -> Option<&str> {
        match self.get(key) {
            Some(JsonValue::String(s)) if !s.is_empty() => Some(s),
            _ => None,
        }
    }

    /// `JSON.stringify(args)`.
    #[must_use]
    pub fn to_js_json(&self) -> String {
        let mut out = String::new();
        write_object(&mut out, &self.0);
        out
    }
}

/// ECMAScript array index: the canonical decimal of an integer below 2^32 - 1.
fn array_index(key: &str) -> Option<u32> {
    let value: u32 = key.parse().ok()?;
    (value < u32::MAX && value.to_string() == key).then_some(value)
}

/// `JSON.stringify` member order: array-index keys first in ascending order, then the other
/// keys in insertion order (ECMAScript `OrdinaryOwnPropertyKeys`).
fn write_object(out: &mut String, members: &[(String, JsonValue)]) {
    let mut ordered: Vec<&(String, JsonValue)> = members.iter().collect();
    ordered.sort_by_key(|(key, _)| array_index(key).map_or((1, 0), |index| (0, index)));
    out.push('{');
    for (index, (key, value)) in ordered.into_iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        write_string(out, key);
        out.push(':');
        value.write_js(out);
    }
    out.push('}');
}

/// `JSON.stringify` string quoting: short escapes for the six it has, a lower-case four-digit
/// hex escape for the other control characters, everything else as is.
pub(super) fn write_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// ECMAScript `Number::toString` for a finite double (JSON never carries NaN or infinity).
pub(crate) fn js_number(value: f64) -> String {
    if value == 0.0 {
        return "0".to_owned();
    }
    let magnitude = value.abs();
    if (1e-6..1e21).contains(&magnitude) {
        // Rust's Display is the shortest round-trip digits without an exponent, like JS here.
        return value.to_string();
    }
    // Rust gives `1.5e300` / `1e-7`; JS writes the exponent sign out: `1.5e+300`.
    let text = format!("{value:e}");
    match text.split_once('e') {
        Some((mantissa, exponent)) if !exponent.starts_with('-') => {
            format!("{mantissa}e+{exponent}")
        }
        _ => text,
    }
}

impl JsonValue {
    fn write_js(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Self::Number(n) => out.push_str(&js_number(*n)),
            Self::String(s) => write_string(out, s),
            Self::Array(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    item.write_js(out);
                }
                out.push(']');
            }
            Self::Object(members) => write_object(out, members),
        }
    }
}

struct ValueVisitor;

impl<'de> Visitor<'de> for ValueVisitor {
    type Value = JsonValue;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("any JSON value")
    }

    fn visit_unit<E: de::Error>(self) -> Result<JsonValue, E> {
        Ok(JsonValue::Null)
    }

    fn visit_bool<E: de::Error>(self, v: bool) -> Result<JsonValue, E> {
        Ok(JsonValue::Bool(v))
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "JSON.parse reads every number as a double; so does this port"
    )]
    fn visit_i64<E: de::Error>(self, v: i64) -> Result<JsonValue, E> {
        Ok(JsonValue::Number(v as f64))
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "JSON.parse reads every number as a double; so does this port"
    )]
    fn visit_u64<E: de::Error>(self, v: u64) -> Result<JsonValue, E> {
        Ok(JsonValue::Number(v as f64))
    }

    fn visit_f64<E: de::Error>(self, v: f64) -> Result<JsonValue, E> {
        Ok(JsonValue::Number(v))
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<JsonValue, E> {
        Ok(JsonValue::String(v.to_owned()))
    }

    fn visit_string<E: de::Error>(self, v: String) -> Result<JsonValue, E> {
        Ok(JsonValue::String(v))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<JsonValue, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element()? {
            items.push(item);
        }
        Ok(JsonValue::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<JsonValue, A::Error> {
        let mut members: Vec<(String, JsonValue)> = Vec::new();
        while let Some((key, value)) = map.next_entry::<String, JsonValue>()? {
            match members.iter_mut().find(|(k, _)| *k == key) {
                Some(slot) => slot.1 = value,
                None => members.push((key, value)),
            }
        }
        Ok(JsonValue::Object(members))
    }
}

impl<'de> Deserialize<'de> for JsonValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(ValueVisitor)
    }
}
