//! Reads of parsed herdr JSON: each field is checked where it is used
//! (`jsonField.ts`).

use serde_json::Value;

/// One property of an object; anything else reads as `None`.
pub(crate) fn field<'a>(parent: &'a Value, key: &str) -> Option<&'a Value> {
    parent.as_object()?.get(key)
}

/// A string that is not empty.
pub(crate) fn non_empty(value: Option<&Value>) -> Option<&str> {
    value
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
}

/// `field` then `non_empty`.
pub(crate) fn non_empty_field<'a>(parent: &'a Value, key: &str) -> Option<&'a str> {
    non_empty(field(parent, key))
}

/// A string property, empty included.
pub(crate) fn str_field<'a>(parent: &'a Value, key: &str) -> Option<&'a str> {
    field(parent, key).and_then(Value::as_str)
}
