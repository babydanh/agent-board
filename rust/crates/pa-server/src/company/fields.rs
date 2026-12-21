//! Field readers with Node's `clientCommands.ts` semantics.

use serde_json::{Map, Value};

/// `stringField`.
#[must_use]
pub fn text<'a>(msg: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    msg.get(key).and_then(Value::as_str)
}

/// `numberField`: a finite number.
#[must_use]
pub fn number(msg: &Map<String, Value>, key: &str) -> Option<f64> {
    msg.get(key)
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
}

/// `objectField`.
#[must_use]
pub fn object<'a>(msg: &'a Map<String, Value>, key: &str) -> Option<&'a Map<String, Value>> {
    msg.get(key).and_then(Value::as_object)
}

/// `requestIdOf`: the message's, else the nested prompt's or answer's.
#[must_use]
pub fn request_id(msg: &Map<String, Value>) -> Option<String> {
    if let Some(id) = text(msg, "requestId") {
        return Some(id.to_owned());
    }
    let nested = msg.get("prompt").or_else(|| msg.get("answer"))?;
    nested
        .get("requestId")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

/// The message's `type`.
#[must_use]
pub fn kind(msg: &Map<String, Value>) -> &str {
    text(msg, "type").unwrap_or("")
}
