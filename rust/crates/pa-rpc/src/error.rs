//! Typed RPC errors and their JSON-RPC wire form.

use std::time::Duration;

use serde_json::{Value, json};

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const SERVICE_ERROR: i64 = -32000;
const TIMEOUT: i64 = -32001;
/// Wire code of a refused handshake.
pub const UNAUTHORIZED: i64 = -32002;
const BUSY: i64 = -32003;
const CLOSED: i64 = -32004;
const OVERFLOW: i64 = -32005;
/// Class that tells "no peer at all" apart from "the peer went away" under `CLOSED`.
const NOT_CONNECTED_CLASS: &str = "RpcNotConnected";

/// Every way an RPC call can fail. Service errors keep the class and code the
/// TypeScript side uses to rebuild its own error classes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RpcError {
    /// No reply within the caller's deadline.
    #[error("rpc call timed out after {0:?}")]
    Timeout(Duration),
    /// The connection closed before the reply arrived.
    #[error("rpc connection closed")]
    Disconnected,
    /// No peer is connected to take the call.
    #[error("no rpc peer is connected")]
    NotConnected,
    /// The handshake secret was missing or wrong.
    #[error("rpc handshake refused")]
    Unauthorized,
    /// No service or method by that name.
    #[error("rpc method not found: {0}")]
    MethodNotFound(String),
    /// The params did not fit the method.
    #[error("invalid rpc params: {0}")]
    InvalidParams(String),
    /// The server already serves another peer (second hello).
    #[error("too many rpc calls in flight")]
    Busy,
    /// A keyed request did not fit its ordered queue; the queue was failed.
    #[error("rpc ordered queue overflowed for {key}")]
    Overflow {
        /// The ordered key (e.g. a terminal id).
        key: String,
    },
    /// A frame that is not JSON-RPC 2.0.
    #[error("rpc protocol error: {0}")]
    Protocol(String),
    /// An error raised by the service itself.
    #[error("{class}: {message}")]
    Service {
        /// Error class name, e.g. `HerdrError`.
        class: String,
        /// Optional machine-readable code.
        code: Option<String>,
        /// Human-readable message.
        message: String,
    },
}

impl RpcError {
    /// A service error with the class (and optional code) the caller rebuilds.
    #[must_use]
    pub fn service(
        class: impl Into<String>,
        code: Option<&str>,
        message: impl Into<String>,
    ) -> Self {
        Self::Service {
            class: class.into(),
            code: code.map(str::to_owned),
            message: message.into(),
        }
    }

    /// The JSON-RPC `error` object: `{code, message, data: {class, code}}`.
    pub(crate) fn to_wire(&self) -> Value {
        let (code, class, message) = match self {
            Self::Timeout(after) => {
                let millis = u64::try_from(after.as_millis()).unwrap_or(u64::MAX);
                return json!({ "code": TIMEOUT, "message": self.to_string(), "data": { "class": "RpcTimeout", "code": null, "timeoutMs": millis } });
            }
            Self::Disconnected => (CLOSED, "RpcDisconnected", self.to_string()),
            Self::NotConnected => (CLOSED, NOT_CONNECTED_CLASS, self.to_string()),
            Self::Unauthorized => (UNAUTHORIZED, "RpcUnauthorized", self.to_string()),
            Self::MethodNotFound(method) => (METHOD_NOT_FOUND, "MethodNotFound", method.clone()),
            Self::InvalidParams(detail) => (INVALID_PARAMS, "InvalidParams", detail.clone()),
            Self::Busy => (BUSY, "RpcBusy", self.to_string()),
            Self::Overflow { key } => {
                return json!({ "code": OVERFLOW, "message": self.to_string(), "data": { "class": "RpcOverflow", "code": null, "key": key } });
            }
            Self::Protocol(detail) => (INVALID_REQUEST, "RpcProtocol", detail.clone()),
            Self::Service {
                class,
                code,
                message,
            } => {
                return json!({ "code": SERVICE_ERROR, "message": message, "data": { "class": class, "code": code } });
            }
        };
        json!({ "code": code, "message": message, "data": { "class": class, "code": null } })
    }

    /// Rebuilds a typed error from a JSON-RPC `error` object.
    pub(crate) fn from_wire(error: &Value) -> Self {
        let message = error["message"].as_str().unwrap_or_default().to_owned();
        match error["code"].as_i64() {
            Some(TIMEOUT) => Self::Timeout(Duration::from_millis(
                error["data"]["timeoutMs"].as_u64().unwrap_or_default(),
            )),
            Some(CLOSED) if error["data"]["class"] == NOT_CONNECTED_CLASS => Self::NotConnected,
            Some(CLOSED) => Self::Disconnected,
            Some(METHOD_NOT_FOUND) => Self::MethodNotFound(message),
            Some(INVALID_PARAMS) => Self::InvalidParams(message),
            Some(UNAUTHORIZED) => Self::Unauthorized,
            Some(BUSY) => Self::Busy,
            Some(OVERFLOW) => Self::Overflow {
                key: error["data"]["key"].as_str().unwrap_or_default().to_owned(),
            },
            Some(PARSE_ERROR | INVALID_REQUEST) => Self::Protocol(message),
            _ => Self::Service {
                class: error["data"]["class"]
                    .as_str()
                    .unwrap_or("RpcError")
                    .to_owned(),
                code: error["data"]["code"].as_str().map(str::to_owned),
                message,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::RpcError;

    #[test]
    fn timeout_survives_the_wire() {
        let error = RpcError::Timeout(Duration::from_millis(250));
        assert_eq!(RpcError::from_wire(&error.to_wire()), error);
    }

    #[test]
    fn disconnected_survives_the_wire() {
        assert_eq!(
            RpcError::from_wire(&RpcError::Disconnected.to_wire()),
            RpcError::Disconnected
        );
    }

    #[test]
    fn overflow_survives_the_wire() {
        let error = RpcError::Overflow {
            key: "t1".to_owned(),
        };
        assert_eq!(RpcError::from_wire(&error.to_wire()), error);
    }

    #[test]
    fn not_connected_survives_the_wire() {
        assert_eq!(
            RpcError::from_wire(&RpcError::NotConnected.to_wire()),
            RpcError::NotConnected
        );
    }
}
