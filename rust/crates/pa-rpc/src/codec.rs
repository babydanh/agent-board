//! NDJSON framing of JSON-RPC 2.0: one JSON object per line.

use std::io;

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

fn line(value: &Value) -> String {
    let mut text = value.to_string();
    text.push('\n');
    text
}

/// A request line.
pub(crate) fn request(id: u64, method: &str, params: &Value) -> String {
    line(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
}

/// A notification line.
pub(crate) fn notification(method: &str, params: &Value) -> String {
    line(&json!({ "jsonrpc": "2.0", "method": method, "params": params }))
}

/// A response line for `id`.
pub(crate) fn response(id: &Value, result: &Result<Value, RpcError>) -> String {
    match result {
        Ok(value) => line(&json!({ "jsonrpc": "2.0", "id": id, "result": value })),
        Err(error) => line(&json!({ "jsonrpc": "2.0", "id": id, "error": error.to_wire() })),
    }
}
