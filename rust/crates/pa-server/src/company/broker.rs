//! The owner/follower command channel (`server/src/company/companyBroker.ts`), byte for byte
//! Node's wire: newline-delimited JSON over a named pipe (Windows) or an owner-only unix
//! socket, a mutual nonce handshake (`hello` / `ack`), one correlated `request` per client
//! connection and a `result` back; bounded frames, ids and peers; diagnostics never carry a
//! nonce, an endpoint, a command or a parameter.
//!
//! The nonce proves which process speaks, never which client may act: the owner's handler
//! re-checks the request's privilege proof. A client connects once, sends once and never
//! retries (the owner may already have applied it).
//!
//! Kept as Node has them (decided 3.10, not protocol changes): the `ack` echoes the client's
//! nonce (`companyBroker.ts` hello/ack), so it proves nothing a squatter that read the hello
//! could not repeat; a challenge on both sides would break every Node peer. The Windows pipe
//! keeps the default DACL, as Node's `net.Server.listen(pipe)` does (`companyBroker.ts:433-456`
//! sets none); remote clients are refused, and the unix socket is owner-only (0600, as
//! `companyBroker.ts:284`). The nonce, read from the owner's descriptor, is the gate.
//!
//! Scope: one [`BrokerServer`] per owned folder (Node: per `WorkspaceCompanyHost`); its peers
//! and requests in flight are per server; a client request is per call.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use pa_rpc::BoxFuture;
use serde_json::Value;

/// `COMPANY_BROKER_PROTOCOL_VERSION`.
pub const PROTOCOL_VERSION: u64 = 1;
/// `COMPANY_MAX_PROMPT_BYTES` + `COMPANY_BROKER_FRAME_OVERHEAD_BYTES`.
pub const MAX_FRAME_BYTES: usize = 2 * 1024 * 1024 + 64 * 1024;
/// `COMPANY_BROKER_MAX_PENDING_REQUESTS`.
pub const MAX_PENDING: usize = 128;
/// `COMPANY_BROKER_MAX_CONNECTIONS`.
pub const MAX_CONNECTIONS: usize = 8;
/// `COMPANY_BROKER_DEFAULT_REQUEST_TIMEOUT_MS`.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// A broker failure: a static code (`company_broker_*`, or the handler's own `company_*`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokerError {
    /// The code the caller reports.
    pub code: String,
}

/// The owner's dispatcher: (command, params) to a value or an error code. `params` is
/// untrusted; a code that does not start with `company_` reaches the peer as
/// `company_broker_handler_failed`.
pub type Handler = Arc<dyn Fn(String, Value) -> BoxFuture<Result<Value, String>> + Send + Sync>;

/// Requests and command names longer than this are refused (`COMPANY_BROKER_MAX_*_LENGTH`).
const MAX_ID_LENGTH: usize = 128;
/// A shorter nonce is a configuration mistake (`COMPANY_BROKER_MIN_NONCE_LENGTH`).
const MIN_NONCE_LENGTH: usize = 16;
/// `COMPANY_BROKER_DEFAULT_CONNECT_TIMEOUT_MS`: reaching the owner and its handshake.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Pause after a failed accept before listening again.
const ACCEPT_RETRY: Duration = Duration::from_millis(50);
/// `ERROR_TEXT.handler_failed`: the only sentence a result error carries.
const HANDLER_FAILED: &str = "The company broker handler failed.";
/// `ERROR_TEXT.idempotent_busy`.
const IDEMPOTENT_BUSY: &str = "Another request with that id is still running.";
/// `ERROR_TEXT.too_many_requests`.
const TOO_MANY_REQUESTS: &str = "The company broker has too many requests in flight.";

impl BrokerError {
    fn new(key: &str) -> Self {
        Self {
            code: format!("company_broker_{key}"),
        }
    }
}

impl std::fmt::Display for BrokerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.code)
    }
}

fn bounded(value: Option<&Value>, max: usize) -> Option<&str> {
    value
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.encode_utf16().count() <= max)
}

fn secrets_match(expected: &str, presented: Option<&Value>) -> bool {
    presented
        .and_then(Value::as_str)
        .filter(|p| !p.is_empty())
        .is_some_and(|p| crate::auth::timing_safe_eq(p.as_bytes(), expected.as_bytes()))
}

fn nonce_ok(nonce: &str) -> bool {
    nonce.len() >= MIN_NONCE_LENGTH && nonce.encode_utf16().count() <= 512
}

/// `assertLocalBrokerEndpoint`.
///
/// # Errors
/// `company_broker_endpoint_not_local`.
pub fn assert_local(endpoint: &str) -> Result<(), BrokerError> {
    let refused = || Err(BrokerError::new("endpoint_not_local"));
    if bounded(Some(&Value::from(endpoint)), 512).is_none()
        || endpoint.contains('\0')
        || endpoint.contains("://")
    {
        return refused();
    }
    if cfg!(windows) {
        if !endpoint.to_lowercase().starts_with(r"\\.\pipe\") {
            return refused();
        }
        return Ok(());
    }
    let port_like = endpoint
        .rsplit_once(':')
        .is_some_and(|(_, tail)| !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()));
    if !Path::new(endpoint).is_absolute() || port_like {
        return refused();
    }
    Ok(())
}

/// `resolveCompanyBrokerEndpoint`: named from a hash of the nonce, never the nonce.
///
/// # Errors
/// `company_broker_socket_dir_missing` (unix) when the directory does not exist.
pub fn endpoint_for(socket_dir: &Path, nonce: &str) -> Result<String, BrokerError> {
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(nonce.as_bytes());
    let hex = digest.iter().fold(String::new(), |mut out, b| {
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02x}");
        out
    });
    let short = &hex[..32];
    if cfg!(windows) {
        return Ok(format!(r"\\.\pipe\pixel-agents-company-owner-{short}"));
    }
    if !socket_dir.exists() {
        return Err(BrokerError::new("socket_dir_missing"));
    }
    let endpoint = socket_dir
        .join(format!("owner-{short}.sock"))
        .to_string_lossy()
        .into_owned();
    // A longer name would be cut short by bind and land on another file.
    if endpoint.len() > MAX_SOCKET_PATH {
        return Err(BrokerError::new("socket_path_too_long"));
    }
    Ok(endpoint)
}

/// Longest socket path every unix accepts: `sun_path` is 104 bytes on macOS, NUL included.
const MAX_SOCKET_PATH: usize = 103;

/// `companyBrokerSocketDir`: where an owner's socket lives. Unix: `/tmp/pa-<uid>` (0700, a link
/// or another user's directory refused), since a folder's namespace under the home is longer
/// than `sun_path` allows and every board of the user must derive the same directory. Windows
/// pipes need none.
///
/// # Errors
/// `company_broker_endpoint_not_private` (unix) when the directory cannot be made private.
pub fn socket_dir() -> Result<std::path::PathBuf, BrokerError> {
    #[cfg(unix)]
    {
        pa_rpc::user_socket_dir().map_err(|_| BrokerError::new("endpoint_not_private"))
    }
    #[cfg(not(unix))]
    {
        Ok(std::env::temp_dir())
    }
}

/// `FrameReader`: newline-delimited frames; an oversized frame is dropped whole and the
/// reader resynchronizes on the next newline.
#[derive(Default)]
struct FrameReader {
    buffer: Vec<u8>,
    discarding: bool,
}

/// One frame as the reader hands it on.
enum Frame {
    Json(Value),
    Malformed,
    TooLarge,
}

impl FrameReader {
    fn push(&mut self, chunk: &[u8]) -> Vec<Frame> {
        self.buffer.extend_from_slice(chunk);
        let mut frames = Vec::new();
        while let Some(newline) = self.buffer.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.buffer.drain(..=newline).collect();
            let line = &line[..line.len() - 1];
            if std::mem::take(&mut self.discarding) || line.is_empty() {
                continue;
            }
            if line.len() > MAX_FRAME_BYTES {
                frames.push(Frame::TooLarge);
                continue;
            }
            frames.push(serde_json::from_slice(line).map_or(Frame::Malformed, Frame::Json));
        }
        if self.buffer.len() > MAX_FRAME_BYTES {
            frames.push(Frame::TooLarge);
            self.buffer.clear();
            self.discarding = true;
        }
        frames
    }
}

fn line(frame: &Value) -> Vec<u8> {
    let mut bytes = serde_json::to_vec(frame).unwrap_or_default();
    bytes.push(b'\n');
    bytes
}

/// What every connection of one server shares.
struct Shared {
    nonce: String,
    handler: Handler,
    peers: std::sync::atomic::AtomicUsize,
    in_flight: std::sync::Mutex<std::collections::HashSet<String>>,
}

type Writer = Arc<tokio::sync::Mutex<Box<dyn tokio::io::AsyncWrite + Unpin + Send>>>;

async fn send(writer: &Writer, frame: &Value) {
    use tokio::io::AsyncWriteExt as _;
    let _ = writer.lock().await.write_all(&line(frame)).await;
}

/// What a frame from a peer asks the connection to do next.
enum Next {
    Continue,
    Close,
}

/// One connected peer: reads frames until it closes or the server stops.
async fn serve_peer<S>(stream: S, shared: Arc<Shared>, mut stop: tokio::sync::watch::Receiver<bool>)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    use tokio::io::AsyncReadExt as _;
    let (mut reader, writer) = tokio::io::split(stream);
    let writer: Writer = Arc::new(tokio::sync::Mutex::new(Box::new(writer)));
    let mut frames = FrameReader::default();
    let mut authenticated = false;
    let mut chunk = vec![0_u8; 64 * 1024];
    // A peer that never says hello gives its slot back (8 silent peers would hold them all).
    let hello_by = tokio::time::Instant::now() + CONNECT_TIMEOUT;
    'read: loop {
        let read = tokio::select! {
            read = reader.read(&mut chunk) => read,
            _ = stop.changed() => break,
            () = tokio::time::sleep_until(hello_by), if !authenticated => break,
        };
        let Ok(n) = read
            .map_err(drop)
            .and_then(|n| if n == 0 { Err(()) } else { Ok(n) })
        else {
            break;
        };
        for frame in frames.push(&chunk[..n]) {
            let Frame::Json(value) = frame else {
                continue;
            };
            if let Next::Close = receive(&shared, &writer, &mut authenticated, value).await {
                break 'read;
            }
        }
    }
    shared
        .peers
        .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
}

/// `receive`: Node's checks, in Node's order.
async fn receive(
    shared: &Arc<Shared>,
    writer: &Writer,
    authenticated: &mut bool,
    value: Value,
) -> Next {
    let refusal = serde_json::json!({ "v": PROTOCOL_VERSION, "t": "error", "error": { "code": "company_broker_unauthorized" } });
    if !value.is_object() || value.get("v").and_then(Value::as_u64) != Some(PROTOCOL_VERSION) {
        return if *authenticated {
            Next::Continue
        } else {
            Next::Close
        };
    }
    let Some(kind) = bounded(value.get("t"), MAX_ID_LENGTH) else {
        return Next::Continue;
    };
    if kind == "hello" {
        if *authenticated || !secrets_match(&shared.nonce, value.get("nonce")) {
            send(writer, &refusal).await;
            return Next::Close;
        }
        *authenticated = true;
        send(
            writer,
            &serde_json::json!({ "v": PROTOCOL_VERSION, "t": "ack", "nonce": shared.nonce }),
        )
        .await;
        return Next::Continue;
    }
    if !*authenticated {
        send(writer, &refusal).await;
        return Next::Continue;
    }
    if kind == "request" {
        start_request(shared, writer, &value).await;
    }
    Next::Continue
}

async fn start_request(shared: &Arc<Shared>, writer: &Writer, frame: &Value) {
    let (Some(id), Some(command)) = (
        bounded(frame.get("id"), MAX_ID_LENGTH),
        bounded(frame.get("command"), MAX_ID_LENGTH),
    ) else {
        return;
    };
    let refused = |code: &str, message: &str| serde_json::json!({ "v": PROTOCOL_VERSION, "t": "result", "id": id, "ok": false, "error": { "code": code, "message": message } });
    let admitted = {
        let mut in_flight = shared
            .in_flight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if in_flight.contains(id) {
            Err(refused("company_broker_idempotent_busy", IDEMPOTENT_BUSY))
        } else if in_flight.len() >= MAX_PENDING {
            Err(refused(
                "company_broker_too_many_requests",
                TOO_MANY_REQUESTS,
            ))
        } else {
            in_flight.insert(id.to_owned());
            Ok(())
        }
    };
    if let Err(reply) = admitted {
        send(writer, &reply).await;
        return;
    }
    let (shared, writer) = (Arc::clone(shared), Arc::clone(writer));
    let (id, command) = (id.to_owned(), command.to_owned());
    let params = frame.get("params").cloned().unwrap_or(Value::Null);
    tokio::spawn(async move {
        let outcome = (shared.handler)(command, params).await;
        shared
            .in_flight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&id);
        let reply = match outcome {
            Ok(value) => {
                serde_json::json!({ "v": PROTOCOL_VERSION, "t": "result", "id": id, "ok": true, "value": value })
            }
            Err(code) => {
                let code = if code.starts_with("company_") {
                    code
                } else {
                    "company_broker_handler_failed".to_owned()
                };
                serde_json::json!({ "v": PROTOCOL_VERSION, "t": "result", "id": id, "ok": false, "error": { "code": code, "message": HANDLER_FAILED } })
            }
        };
        send(&writer, &reply).await;
    });
}

/// A listening owner broker; dropping it stops listening, drops every peer and removes
/// the socket file.
pub struct BrokerServer {
    endpoint: String,
    accept: tokio::task::JoinHandle<()>,
    stop: tokio::sync::watch::Sender<bool>,
}

impl std::fmt::Debug for BrokerServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BrokerServer").finish_non_exhaustive()
    }
}

impl BrokerServer {
    /// Binds `endpoint` with `nonce` and serves `handler`.
    ///
    /// # Errors
    /// `company_broker_endpoint_not_local`, `company_broker_invalid_nonce`, or
    /// `company_broker_unavailable` when the endpoint cannot be bound.
    pub fn serve(endpoint: &str, nonce: &str, handler: Handler) -> Result<Self, BrokerError> {
        assert_local(endpoint)?;
        if !nonce_ok(nonce) {
            return Err(BrokerError::new("invalid_nonce"));
        }
        let shared = Arc::new(Shared {
            nonce: nonce.to_owned(),
            handler,
            peers: std::sync::atomic::AtomicUsize::new(0),
            in_flight: std::sync::Mutex::default(),
        });
        let (stop, watch) = tokio::sync::watch::channel(false);
        let accept = platform::listen(endpoint, shared, watch)
            .map_err(|_| BrokerError::new("unavailable"))?;
        Ok(Self {
            endpoint: endpoint.to_owned(),
            accept,
            stop,
        })
    }

    /// The bound endpoint.
    #[must_use]
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }
}

impl Drop for BrokerServer {
    fn drop(&mut self) {
        let _ = self.stop.send(true);
        self.accept.abort();
        platform::remove(&self.endpoint);
    }
}

/// Admits one accepted connection, or drops it past [`MAX_CONNECTIONS`].
fn admit<S>(stream: S, shared: &Arc<Shared>, stop: &tokio::sync::watch::Receiver<bool>)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    use std::sync::atomic::Ordering;
    if shared.peers.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
        shared.peers.fetch_sub(1, Ordering::SeqCst);
        return;
    }
    tokio::spawn(serve_peer(stream, Arc::clone(shared), stop.clone()));
}

#[cfg(windows)]
mod platform {
    use std::io;
    use std::sync::Arc;

    use tokio::net::windows::named_pipe::ServerOptions;

    use super::{Shared, admit};

    pub(super) fn listen(
        endpoint: &str,
        shared: Arc<Shared>,
        stop: tokio::sync::watch::Receiver<bool>,
    ) -> io::Result<tokio::task::JoinHandle<()>> {
        // The first instance fails when another process already serves this name.
        let mut server = ServerOptions::new()
            .first_pipe_instance(true)
            .reject_remote_clients(true)
            .create(endpoint)?;
        let endpoint = endpoint.to_owned();
        Ok(tokio::spawn(async move {
            loop {
                // A peer that drops before the connect completes costs only its instance.
                let connected = server.connect().await.is_ok();
                let next = loop {
                    match ServerOptions::new()
                        .reject_remote_clients(true)
                        .create(&endpoint)
                    {
                        Ok(next) => break next,
                        Err(error) => {
                            eprintln!(
                                "[Pixel Agents] company broker: next pipe instance failed ({:?})",
                                error.kind()
                            );
                            tokio::time::sleep(super::ACCEPT_RETRY).await;
                        }
                    }
                };
                let previous = std::mem::replace(&mut server, next);
                if connected {
                    admit(previous, &shared, &stop);
                }
            }
        }))
    }

    pub(super) fn remove(_endpoint: &str) {}
}

#[cfg(unix)]
mod platform {
    use std::io;
    use std::os::unix::fs::PermissionsExt as _;
    use std::sync::Arc;

    use super::{Shared, admit};

    pub(super) fn listen(
        endpoint: &str,
        shared: Arc<Shared>,
        stop: tokio::sync::watch::Receiver<bool>,
    ) -> io::Result<tokio::task::JoinHandle<()>> {
        let listener = tokio::net::UnixListener::bind(endpoint)?;
        // Owner-only, or nothing: there is no world-reachable fallback.
        if let Err(error) =
            std::fs::set_permissions(endpoint, std::fs::Permissions::from_mode(0o600))
        {
            let _ = std::fs::remove_file(endpoint);
            return Err(error);
        }
        Ok(tokio::spawn(async move {
            loop {
                match listener.accept().await {
                    Ok((stream, _)) => admit(stream, &shared, &stop),
                    Err(error) => {
                        // EMFILE, ECONNABORTED: transient; the broker keeps listening (Node's libuv does).
                        eprintln!(
                            "[Pixel Agents] company broker: accept failed ({:?})",
                            error.kind()
                        );
                        tokio::time::sleep(super::ACCEPT_RETRY).await;
                    }
                }
            }
        }))
    }

    pub(super) fn remove(endpoint: &str) {
        let _ = std::fs::remove_file(endpoint);
    }
}

/// `sendCompanyBrokerRequest`: one connection, one request, its result.
///
/// # Errors
/// The broker's codes; the handler's own `company_*` code.
pub async fn request(
    endpoint: &str,
    nonce: &str,
    command: &str,
    params: Option<Value>,
    timeout: Duration,
) -> Result<Value, BrokerError> {
    assert_local(endpoint)?;
    if !nonce_ok(nonce) {
        return Err(BrokerError::new("unauthorized"));
    }
    if bounded(Some(&Value::from(command)), MAX_ID_LENGTH).is_none() {
        return Err(BrokerError::new("frame_malformed"));
    }
    let id = crate::discovery::random_uuid().map_err(|_| BrokerError::new("unavailable"))?;
    let mut frame =
        serde_json::json!({ "v": PROTOCOL_VERSION, "t": "request", "id": id, "command": command });
    if let Some(params) = params {
        frame["params"] = params;
    }
    let request_line = line(&frame);
    // Refused before connecting: a truncated command would be a different command.
    if request_line.len() > MAX_FRAME_BYTES {
        return Err(BrokerError::new("frame_too_large"));
    }
    tokio::time::timeout(timeout, exchange(endpoint, nonce, &id, &request_line))
        .await
        .unwrap_or_else(|_| Err(BrokerError::new("timeout")))
}

async fn exchange(
    endpoint: &str,
    nonce: &str,
    id: &str,
    request_line: &[u8],
) -> Result<Value, BrokerError> {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let unavailable = || BrokerError::new("unavailable");
    let mut stream = tokio::time::timeout(CONNECT_TIMEOUT, pa_os::pipe::connect(endpoint))
        .await
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())?;
    let hello = serde_json::json!({ "v": PROTOCOL_VERSION, "t": "hello", "nonce": nonce });
    stream
        .write_all(&line(&hello))
        .await
        .map_err(|_| unavailable())?;
    let mut frames = FrameReader::default();
    let mut chunk = vec![0_u8; 64 * 1024];
    let mut sent = false;
    loop {
        let n = stream.read(&mut chunk).await.unwrap_or(0);
        if n == 0 {
            // An uncertain outcome is reported as such and never retried.
            return Err(BrokerError::new(if sent {
                "server_closed"
            } else {
                "unavailable"
            }));
        }
        for frame in frames.push(&chunk[..n]) {
            let value = match frame {
                Frame::Json(value) => value,
                Frame::Malformed => return Err(BrokerError::new("frame_malformed")),
                Frame::TooLarge => return Err(BrokerError::new("frame_too_large")),
            };
            if value.get("v").and_then(Value::as_u64) != Some(PROTOCOL_VERSION) {
                return Err(BrokerError::new("frame_malformed"));
            }
            match value.get("t").and_then(Value::as_str) {
                Some("error") => {
                    let refused = value["error"]["code"] == "company_broker_unauthorized";
                    return Err(BrokerError::new(if refused {
                        "unauthorized"
                    } else {
                        "unavailable"
                    }));
                }
                Some("ack") => {
                    // Node's check: the ack must echo the nonce. It is a reflection, not a proof (an endpoint
                    // squatter that read our hello could echo it too); the pipe name comes from the
                    // owner's private descriptor.
                    if !secrets_match(nonce, value.get("nonce")) {
                        return Err(BrokerError::new("unauthorized"));
                    }
                    stream
                        .write_all(request_line)
                        .await
                        .map_err(|_| unavailable())?;
                    sent = true;
                }
                Some("result") if value["id"] == id => return result_of(&value),
                _ => {}
            }
        }
    }
}

fn result_of(frame: &Value) -> Result<Value, BrokerError> {
    if frame["ok"] == true {
        return Ok(frame.get("value").cloned().unwrap_or(Value::Null));
    }
    let code = frame["error"]["code"]
        .as_str()
        .unwrap_or("company_broker_handler_failed");
    Err(BrokerError {
        code: code.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use serde_json::json;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    fn fresh_nonce() -> String {
        crate::discovery::random_uuid().expect("nonce")
    }

    fn echo(calls: Arc<AtomicUsize>) -> Handler {
        Arc::new(move |command: String, params: Value| {
            calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                match command.as_str() {
                    "company.fail" => Err("company_owner_unavailable".to_owned()),
                    "company.crash" => Err("TypeError".to_owned()),
                    _ => Ok(json!({ "command": command, "params": params })),
                }
            })
        })
    }

    fn owner(calls: &Arc<AtomicUsize>) -> (BrokerServer, String) {
        let nonce = fresh_nonce();
        let endpoint = endpoint_for(&std::env::temp_dir(), &nonce).expect("endpoint");
        let server =
            BrokerServer::serve(&endpoint, &nonce, echo(Arc::clone(calls))).expect("serve");
        (server, nonce)
    }

    /// TC-BROKER-01 (Rust↔Rust): a follower's request reaches the owner's handler once and
    /// its result comes back; a handler's `company_` code crosses, any other collapses.
    #[tokio::test]
    async fn a_request_round_trips_between_two_rust_halves() {
        let calls = Arc::new(AtomicUsize::new(0));
        let (server, nonce) = owner(&calls);
        let value = request(
            server.endpoint(),
            &nonce,
            "company.snapshot",
            Some(json!({ "privileged": true })),
            REQUEST_TIMEOUT,
        )
        .await
        .expect("answered");
        assert_eq!(
            value,
            json!({ "command": "company.snapshot", "params": { "privileged": true } })
        );
        let failed = request(
            server.endpoint(),
            &nonce,
            "company.fail",
            None,
            REQUEST_TIMEOUT,
        )
        .await
        .expect_err("refused");
        assert_eq!(failed.code, "company_owner_unavailable");
        let crashed = request(
            server.endpoint(),
            &nonce,
            "company.crash",
            None,
            REQUEST_TIMEOUT,
        )
        .await
        .expect_err("crashed");
        assert_eq!(crashed.code, "company_broker_handler_failed");
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    /// TC-BROKER-01: a peer without the nonce is refused before any command runs.
    #[tokio::test]
    async fn a_wrong_nonce_is_refused_and_runs_nothing() {
        let calls = Arc::new(AtomicUsize::new(0));
        let (server, _nonce) = owner(&calls);
        let refused = request(
            server.endpoint(),
            &fresh_nonce(),
            "company.snapshot",
            None,
            REQUEST_TIMEOUT,
        )
        .await
        .expect_err("refused");
        assert_eq!(refused.code, "company_broker_unauthorized");
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    /// Node's wire: an unauthenticated request gets the bare refusal frame.
    #[tokio::test]
    async fn an_unauthenticated_request_gets_the_bare_refusal() {
        let calls = Arc::new(AtomicUsize::new(0));
        let (server, _nonce) = owner(&calls);
        let mut stream = pa_os::pipe::connect(server.endpoint())
            .await
            .expect("connect");
        stream
            .write_all(
                b"{\"v\":1,\"t\":\"request\",\"id\":\"r1\",\"command\":\"company.snapshot\"}\n",
            )
            .await
            .expect("write");
        let mut line = Vec::new();
        let mut byte = [0_u8; 1];
        while stream.read_exact(&mut byte).await.is_ok() && byte[0] != b'\n' {
            line.push(byte[0]);
        }
        let frame: Value = serde_json::from_slice(&line).expect("json");
        assert_eq!(
            frame,
            json!({ "v": 1, "t": "error", "error": { "code": "company_broker_unauthorized" } })
        );
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    /// Peers that open the endpoint and drop at once do not stop the broker accepting.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn peers_that_drop_at_once_do_not_stop_the_accept_loop() {
        let calls = Arc::new(AtomicUsize::new(0));
        let (server, nonce) = owner(&calls);
        for _ in 0..300 {
            if let Ok(stream) = pa_os::pipe::connect(server.endpoint()).await {
                drop(stream);
            }
        }
        let value = request(
            server.endpoint(),
            &nonce,
            "company.snapshot",
            None,
            REQUEST_TIMEOUT,
        )
        .await;
        assert!(value.is_ok(), "{value:?}");
    }

    #[tokio::test]
    async fn bad_inputs_are_refused_before_connecting() {
        let nonce = fresh_nonce();
        let endpoint = endpoint_for(&std::env::temp_dir(), &nonce).expect("endpoint");
        assert!(!endpoint.contains(&nonce), "the endpoint leaks the nonce");
        let big = json!({ "text": "x".repeat(MAX_FRAME_BYTES) });
        let too_large = request(
            &endpoint,
            &nonce,
            "company.snapshot",
            Some(big),
            REQUEST_TIMEOUT,
        )
        .await
        .expect_err("too large");
        assert_eq!(too_large.code, "company_broker_frame_too_large");
        let missing = request(&endpoint, &nonce, "company.snapshot", None, REQUEST_TIMEOUT)
            .await
            .expect_err("nobody listens");
        assert_eq!(missing.code, "company_broker_unavailable");
        let short = request(
            &endpoint,
            "short",
            "company.snapshot",
            None,
            REQUEST_TIMEOUT,
        )
        .await
        .expect_err("short nonce");
        assert_eq!(short.code, "company_broker_unauthorized");
        assert_eq!(
            assert_local("127.0.0.1:80").expect_err("tcp").code,
            "company_broker_endpoint_not_local"
        );
    }

    /// TC-BROKER-SOCK-01 (companyBrokerSocketDir): a folder's namespace under the home is longer
    /// than `sun_path`; bind cut the name short and the owner-only chmod then failed.
    #[cfg(unix)]
    #[test]
    fn owner_sockets_live_in_a_private_per_user_dir_that_fits_sun_path() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = socket_dir().expect("dir");
        let meta = std::fs::metadata(&dir).expect("meta");
        assert_eq!(meta.permissions().mode() & 0o777, 0o700);
        assert!(dir.starts_with("/tmp"), "{dir:?}");
        let nonce = fresh_nonce();
        assert!(endpoint_for(&dir, &nonce).expect("endpoint").len() <= MAX_SOCKET_PATH);
        let deep = std::env::temp_dir().join("d".repeat(100));
        std::fs::create_dir_all(&deep).expect("deep");
        let refused = endpoint_for(&deep, &nonce).expect_err("too long");
        let _ = std::fs::remove_dir(&deep);
        assert_eq!(refused.code, "company_broker_socket_path_too_long");
    }
}
