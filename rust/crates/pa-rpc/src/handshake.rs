//! Per-launch secret and the `rpc.hello` handshake that must open every connection.
//!
//! The client sends the secret and a fresh nonce; the server answers with
//! HMAC-SHA256(secret, nonce), so the client trusts nothing (reverse calls,
//! notifications) from an endpoint that does not know the secret.

use std::fmt;
use std::io;
use std::time::Duration;

use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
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
const NONCE_BYTES: usize = 32;
/// Longest client nonce the server signs.
const MAX_NONCE_CHARS: usize = 128;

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
        constant_time_eq(&self.0, candidate)
    }

    /// Lowercase hex HMAC-SHA256 of `nonce` keyed by the secret; `None` only if
    /// the MAC refuses the key, which HMAC (any key length) never does.
    pub(crate) fn proof(&self, nonce: &str) -> Option<String> {
        let mut mac = Hmac::<Sha256>::new_from_slice(self.0.as_bytes()).ok()?;
        mac.update(nonce.as_bytes());
        Some(hex(&mac.finalize().into_bytes()))
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

/// Compares in time that depends on the length only.
fn constant_time_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0_u8, |diff, (x, y)| diff | (x ^ y)) == 0
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
            out.push(char::from(b"0123456789abcdef"[usize::from(byte >> 4)]));
            out.push(char::from(b"0123456789abcdef"[usize::from(byte & 0x0f)]));
            out
        })
}

/// `bytes` random bytes from the OS, lowercase hex.
pub(crate) fn random_hex(bytes: usize) -> io::Result<String> {
    let mut raw = vec![0_u8; bytes];
    getrandom::fill(&mut raw).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(hex(&raw))
}

/// The server's verdict on the first frame of a connection.
pub(crate) enum Hello {
    /// Right secret: answer `id` with `reply` (protocol and proof); the
    /// client's generation, when it announced one.
    Accepted {
        id: Value,
        reply: Value,
        generation: Option<u64>,
    },
    /// Wrong or missing secret or nonce, or not a hello at all.
    Refused { id: Value },
}

/// Server side: reads and checks the first frame. `None` when the stream
/// closed or sent an unreadable (e.g. oversized) line; nothing is answered then.
pub(crate) async fn read_hello<R>(
    reader: &mut R,
    secret: &Secret,
    close_wait: Option<Duration>,
) -> Option<Hello>
where
    R: AsyncBufRead + Unpin,
{
    let line = codec::read_line(reader, MAX_HELLO_BYTES).await.ok()??;
    let Ok(Frame::Request { id, method, params }) = codec::decode(&line) else {
        return Some(Hello::Refused { id: Value::Null });
    };
    let offered = params["secret"].as_str().unwrap_or_default();
    let proof = params["nonce"]
        .as_str()
        .filter(|nonce| !nonce.is_empty() && nonce.len() <= MAX_NONCE_CHARS)
        .filter(|_| method == HELLO && secret.matches(offered))
        .and_then(|nonce| secret.proof(nonce));
    let generation = params["generation"].as_u64();
    Some(match proof {
        Some(proof) => {
            let mut reply = json!({ "protocol": PROTOCOL_VERSION, "proof": proof });
            if let Some(wait) = close_wait {
                reply["closeWaitMs"] = json!(u64::try_from(wait.as_millis()).unwrap_or(u64::MAX));
            }
            Hello::Accepted {
                id,
                reply,
                generation,
            }
        }
        None => Hello::Refused { id },
    })
}

/// Server side: answers the hello `id` with `error`; the caller then closes.
pub(crate) async fn refuse<W: AsyncWrite + Unpin>(writer: &mut W, id: &Value, error: RpcError) {
    // The peer may already be gone; there is nothing else to tell it.
    let _ = writer
        .write_all(codec::response(id, &Err(error)).as_bytes())
        .await;
}

/// Client side: sends `rpc.hello` with a fresh nonce (and `generation`)
/// and checks the server's proof.
pub(crate) async fn offer<R, W>(
    reader: &mut R,
    writer: &mut W,
    secret: &Secret,
    generation: Option<u64>,
    timeout: Duration,
) -> Result<(), RpcError>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let nonce = random_hex(NONCE_BYTES).map_err(|error| RpcError::Protocol(error.to_string()))?;
    let mut params =
        json!({ "secret": secret.expose(), "protocol": PROTOCOL_VERSION, "nonce": nonce });
    if let Some(generation) = generation {
        params["generation"] = json!(generation);
    }
    let hello = codec::request(0, HELLO, &params);
    writer
        .write_all(hello.as_bytes())
        .await
        .map_err(|_| RpcError::Disconnected)?;
    let line = tokio::time::timeout(timeout, codec::read_line(reader, MAX_HELLO_BYTES))
        .await
        .map_err(|_| RpcError::Timeout(timeout))?
        .map_err(|_| RpcError::Disconnected)?
        .ok_or(RpcError::Disconnected)?;
    let Frame::Response { result, .. } = codec::decode(&line)? else {
        return Err(RpcError::Protocol("expected the hello reply".to_owned()));
    };
    let reply = result?;
    let proved = secret.proof(&nonce).is_some_and(|expected| {
        reply["proof"]
            .as_str()
            .is_some_and(|proof| constant_time_eq(&expected, proof))
    });
    if proved {
        Ok(())
    } else {
        Err(RpcError::Unauthorized)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::{Value, json};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    use super::{Secret, offer};
    use crate::RpcError;

    const SECRET: &str = "s3cret";

    /// Runs `offer` against a fake server whose hello result is `result(nonce)`.
    async fn offer_against(
        result: impl FnOnce(&str) -> Value + Send + 'static,
    ) -> Result<(), RpcError> {
        let (client, server) = tokio::io::duplex(4096);
        let fake = tokio::spawn(async move {
            let (read, mut write) = tokio::io::split(server);
            let mut line = String::new();
            BufReader::new(read).read_line(&mut line).await.unwrap();
            let hello: Value = serde_json::from_str(&line).unwrap();
            let nonce = hello["params"]["nonce"].as_str().unwrap_or_default();
            let frame = json!({ "jsonrpc": "2.0", "id": 0, "result": result(nonce) });
            write
                .write_all(format!("{frame}\n").as_bytes())
                .await
                .unwrap();
        });
        let (read, mut write) = tokio::io::split(client);
        let secret = Secret::new(SECRET.to_owned());
        let verdict = offer(
            &mut BufReader::new(read),
            &mut write,
            &secret,
            None,
            Duration::from_secs(5),
        )
        .await;
        fake.await.unwrap();
        verdict
    }

    #[test]
    fn proof_is_hmac_sha256_of_the_nonce_keyed_by_the_secret() {
        // RFC 4231-style known answer (key "key", the quick brown fox).
        let secret = Secret::new("key".to_owned());
        assert_eq!(
            secret.proof("The quick brown fox jumps over the lazy dog"),
            Some("f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8".to_owned())
        );
    }

    #[tokio::test]
    async fn offer_refuses_a_server_that_sends_no_proof() {
        let verdict = offer_against(|_| json!({ "protocol": 1 })).await;
        assert_eq!(verdict, Err(RpcError::Unauthorized));
    }

    #[tokio::test]
    async fn offer_refuses_a_server_with_a_wrong_proof() {
        let verdict = offer_against(
            |nonce| json!({ "protocol": 1, "proof": Secret::new("other".to_owned()).proof(nonce) }),
        )
        .await;
        assert_eq!(verdict, Err(RpcError::Unauthorized));
    }

    #[tokio::test]
    async fn offer_accepts_a_server_that_proves_the_secret() {
        let verdict = offer_against(
            |nonce| json!({ "protocol": 1, "proof": Secret::new(SECRET.to_owned()).proof(nonce) }),
        )
        .await;
        assert_eq!(verdict, Ok(()));
    }
}
