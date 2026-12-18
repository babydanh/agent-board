//! Per-launch secret and the `rpc.hello` handshake that must open every connection.

use std::fmt;
use std::io;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncWrite, AsyncWriteExt};

use crate::RpcError;
use crate::codec::{self, Frame};

/// Method name of the first frame a client sends.
pub const HELLO: &str = "rpc.hello";
/// Wire protocol version announced in the hello reply.
pub const PROTOCOL_VERSION: u64 = 1;
/// The hello line is tiny; refusing bigger frames keeps unauthenticated peers cheap.
const MAX_HELLO_BYTES: usize = 4096;
const SECRET_BYTES: usize = 32;

/// The per-launch RPC secret. Its `Debug` output never shows the value.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    /// A fresh random secret (32 bytes from the OS, hex encoded).
    ///
    /// # Errors
    /// When the OS random source fails.
    pub fn generate() -> io::Result<Self> {
        random_hex(SECRET_BYTES).map(Self)
    }

    /// Wraps a secret received from the parent (e.g. `PIXEL_AGENTS_RPC_SECRET`).
    #[must_use]
    pub fn new(value: String) -> Self {
        Self(value)
    }

    /// The raw value, for handing to the child process. Never log it.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// Constant-time comparison (only the length can leak).
    fn matches(&self, candidate: &str) -> bool {
        let (a, b) = (self.0.as_bytes(), candidate.as_bytes());
        a.len() == b.len() && a.iter().zip(b).fold(0_u8, |diff, (x, y)| diff | (x ^ y)) == 0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

/// `bytes` random bytes from the OS, lowercase hex.
pub(crate) fn random_hex(bytes: usize) -> io::Result<String> {
    let mut raw = vec![0_u8; bytes];
    getrandom::fill(&mut raw).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(raw
        .iter()
        .fold(String::with_capacity(bytes * 2), |mut out, byte| {
            out.push(char::from(b"0123456789abcdef"[usize::from(byte >> 4)]));
            out.push(char::from(b"0123456789abcdef"[usize::from(byte & 0x0f)]));
            out
        }))
}

/// Server side: the first frame must be `rpc.hello` carrying the secret. A
/// refusal is answered with an `Unauthorized` error before the caller closes.
pub(crate) async fn accept<R, W>(
    reader: &mut R,
    writer: &mut W,
    secret: &Secret,
) -> Result<(), RpcError>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let line = codec::read_line(reader, MAX_HELLO_BYTES)
        .await
        .map_err(|_| RpcError::Disconnected)?;
    let line = line.ok_or(RpcError::Disconnected)?;
    let (id, authorized) = match codec::decode(&line) {
        Ok(Frame::Request { id, method, params }) => {
            let offered = params["secret"].as_str().unwrap_or_default();
            let authorized = method == HELLO && secret.matches(offered);
            (id, authorized)
        }
        _ => (Value::Null, false),
    };
    let result = if authorized {
        Ok(json!({ "protocol": PROTOCOL_VERSION }))
    } else {
        Err(RpcError::Unauthorized)
    };
    let reply = codec::response(&id, &result);
    writer
        .write_all(reply.as_bytes())
        .await
        .map_err(|_| RpcError::Disconnected)?;
    result.map(drop)
}

/// Client side: sends `rpc.hello` and waits for the verdict.
pub(crate) async fn offer<R, W>(
    reader: &mut R,
    writer: &mut W,
    secret: &Secret,
    timeout: Duration,
) -> Result<(), RpcError>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let hello = codec::request(
        0,
        HELLO,
        &json!({ "secret": secret.expose(), "protocol": PROTOCOL_VERSION }),
    );
    writer
        .write_all(hello.as_bytes())
        .await
        .map_err(|_| RpcError::Disconnected)?;
    let line = tokio::time::timeout(timeout, codec::read_line(reader, MAX_HELLO_BYTES))
        .await
        .map_err(|_| RpcError::Timeout(timeout))?
        .map_err(|_| RpcError::Disconnected)?
        .ok_or(RpcError::Disconnected)?;
    match codec::decode(&line)? {
        Frame::Response { result, .. } => result.map(drop),
        _ => Err(RpcError::Protocol("expected the hello reply".to_owned())),
    }
}
