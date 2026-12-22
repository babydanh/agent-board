//! NDJSON framing of JSON-RPC 2.0: one JSON object per line.

use std::io;

use serde::Serialize;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt};

use crate::RpcError;

/// One decoded line.
#[derive(Debug)]
pub(crate) enum Frame {
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    Response {
        id: Value,
        result: Result<Value, RpcError>,
    },
}

/// Reads one line of at most `max` bytes (newline excluded). `None` at end of
/// stream; a longer line is an `InvalidData` error so a peer cannot make us
/// buffer without bound.
pub(crate) async fn read_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    max: usize,
) -> io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    let limit = u64::try_from(max).unwrap_or(u64::MAX).saturating_add(1);
    (&mut *reader)
        .take(limit)
        .read_until(b'\n', &mut line)
        .await?;
    if line.last() != Some(&b'\n') {
        if line.len() > max {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "rpc frame too long",
            ));
        }
        // End of stream; a partial last line is dropped.
        return Ok(None);
    }
    line.pop();
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    Ok(Some(line))
}

/// Decodes one line into a frame.
pub(crate) fn decode(line: &[u8]) -> Result<Frame, RpcError> {
    let value: Value =
        serde_json::from_slice(line).map_err(|error| RpcError::Protocol(error.to_string()))?;
    let Value::Object(mut object) = value else {
        return Err(RpcError::Protocol("frame is not an object".to_owned()));
    };
    if object.get("jsonrpc") != Some(&json!("2.0")) {
        return Err(RpcError::Protocol("jsonrpc must be \"2.0\"".to_owned()));
    }
    let id = object.remove("id").unwrap_or(Value::Null);
    if let Some(method) = object.remove("method") {
        return decode_call(id, method, &mut object);
    }
    if id.is_null() {
        return Err(RpcError::Protocol(
            "frame has neither method nor id".to_owned(),
        ));
    }
    let result = match object.remove("error") {
        Some(error) => Err(RpcError::from_wire(&error)),
        None => Ok(object.remove("result").unwrap_or(Value::Null)),
    };
    Ok(Frame::Response { id, result })
}

fn decode_call(
    id: Value,
    method: Value,
    object: &mut Map<String, Value>,
) -> Result<Frame, RpcError> {
    let Value::String(method) = method else {
        return Err(RpcError::Protocol("method must be a string".to_owned()));
    };
    let params = object.remove("params").unwrap_or(Value::Null);
    Ok(if id.is_null() {
        Frame::Notification { method, params }
    } else {
        Frame::Request { id, method, params }
    })
}

/// A frame to write, borrowed from the caller: a big state is never copied into a tree first.
#[derive(Serialize)]
struct Outgoing<'a, P: Serialize + ?Sized> {
    jsonrpc: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<&'a Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    method: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    params: Option<&'a P>,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<&'a Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<Value>,
}

impl<P: Serialize + ?Sized> Outgoing<'_, P> {
    const EMPTY: Self = Self {
        jsonrpc: "2.0",
        id: None,
        method: None,
        params: None,
        result: None,
        error: None,
    };

    fn line(&self) -> String {
        // Only a map with keys that are not text fails to serialize, and no frame holds one.
        let mut text = serde_json::to_string(self).unwrap_or_default();
        text.push('\n');
        text
    }
}

/// A request line.
pub(crate) fn request(id: u64, method: &str, params: &Value) -> String {
    Outgoing {
        id: Some(&Value::from(id)),
        method: Some(method),
        params: Some(params),
        ..Outgoing::EMPTY
    }
    .line()
}

/// A notification line.
pub(crate) fn notification<P: Serialize + ?Sized>(method: &str, params: &P) -> String {
    Outgoing {
        method: Some(method),
        params: Some(params),
        ..Outgoing::EMPTY
    }
    .line()
}

/// A response line for `id`.
pub(crate) fn response(id: &Value, result: &Result<Value, RpcError>) -> String {
    let frame = Outgoing::<Value> {
        id: Some(id),
        ..Outgoing::EMPTY
    };
    match result {
        Ok(value) => Outgoing {
            result: Some(value),
            ..frame
        },
        Err(error) => Outgoing {
            error: Some(error.to_wire()),
            ..frame
        },
    }
    .line()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alloc_probe::heap_of;

    /// A state of many small fields, whose tree takes many times the room of its text.
    fn state() -> Value {
        let row = |n: u32| json!({ "id": n, "a": "x", "b": null, "c": true, "d": 1.5 });
        json!((0..2_000).map(row).collect::<Vec<_>>())
    }

    /// TC-RAM-RPC-01: a frame is written from the caller's value; copying the tree first
    /// multiplied what every big snapshot took.
    #[test]
    fn a_frame_should_be_written_without_copying_its_value() {
        let params = state();
        let (text, notified, _) = heap_of(|| notification("ledger.snapshot", &params));
        assert!(notified < text.len() * 5, "{notified} for {}", text.len());
        let result = Ok(params);
        let (text, answered, _) = heap_of(|| response(&json!(1), &result));
        assert!(answered < text.len() * 5, "{answered} for {}", text.len());
    }

    #[test]
    fn frames_should_decode_to_what_was_sent() {
        let sent = json!({ "z": 1, "a": ["é", null] });
        let read = |line: String| decode(line.trim_end().as_bytes()).unwrap();
        assert!(matches!(
            read(notification("s.m", &sent)),
            Frame::Notification { method, params } if method == "s.m" && params == sent
        ));
        assert!(matches!(
            read(request(7, "s.m", &sent)),
            Frame::Request { id, method, params } if id == json!(7) && method == "s.m" && params == sent
        ));
        assert!(matches!(
            read(response(&json!(7), &Ok(sent.clone()))),
            Frame::Response { id, result: Ok(value) } if id == json!(7) && value == sent
        ));
        let failed = Err(RpcError::MethodNotFound("s.x".to_owned()));
        assert!(matches!(
            read(response(&json!(7), &failed)),
            Frame::Response {
                result: Err(RpcError::MethodNotFound(_)),
                ..
            }
        ));
    }
}
