//! The ompBridge pipe host (task 3.2, design §12b.4.2), ported from
//! server/src/company/ompBridge.ts so the extension (company-omp-bridge.mjs) sees the same bytes:
//! protocol version 1, newline-delimited JSON, the 256 KiB frame cap, 64 KiB prompt chunks, the
//! hello with session id, run epoch and nonce, and every refusal code and sentence.
//!
//! One bridge owns one endpoint for one managed run and authenticates exactly one extension.
//! Nothing is trusted from the pipe: a frame that fails a check is refused with a static code
//! and never echoed. The host is the authority: tool, company tool and subagent decisions are
//! asked of the [`RpcHandler`] and correlated by request id (128 in flight, timed).
//! Diagnostics carry no content.
//!
//! What the bridge tells its owner travels as [`Delivery`] items on a bounded channel, in
//! pipe order; the reader waits for room, so a slow owner slows the extension instead of
//! losing an event. The channel closes when the bridge is disposed. JSON the owner hands back
//! (an RPC result, prompt images) is written to the pipe unchanged, and JSON taken from the pipe
//! (events, tool inputs) is handed on unchanged, so key order and bytes stay Node's.

mod frame;
mod json;
mod listener;
mod parse;
mod prompt;

use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{Map, Value};
use tokio::sync::{mpsc, oneshot};
use tokio::task::AbortHandle;

use json::Obj;
use parse::{non_empty, same_number};

/// Wire version; both halves must agree.
pub const PROTOCOL_VERSION: u64 = 1;
/// One frame may not exceed 256 KiB; larger payloads are chunked, never truncated.
pub const MAX_FRAME_BYTES: usize = 256 * 1024;
/// UTF-8 payload bytes carried by one chunk of an oversized prompt.
pub const CHUNK_BYTES: usize = 64 * 1024;
/// Images one prompt may carry.
pub const MAX_PROMPT_IMAGES: usize = 8;
/// Decoded image bytes one prompt may total.
pub const MAX_PROMPT_IMAGE_BYTES: usize = 16 * 1024 * 1024;
/// One attachment's budget (`COMPANY_ATTACHMENT_MAX_BYTES`).
pub const ATTACHMENT_MAX_BYTES: usize = 6 * 1024 * 1024;
/// Deadline for the extension to say whether the native session took a prompt.
pub const PROMPT_ACK_TIMEOUT: Duration = Duration::from_secs(30);
/// Prompt deliveries held at once.
pub const MAX_PENDING_PROMPTS: usize = 4;
/// Correlated calls held at once.
pub const MAX_PENDING_RPCS: usize = 128;
/// Default deadline of one correlated call.
pub const DEFAULT_RPC_TIMEOUT: Duration = Duration::from_secs(120);
/// Deadline for a native abort acknowledgement.
pub const ABORT_TIMEOUT: Duration = Duration::from_secs(5);
/// Default deadline for the extension's authenticated hello.
pub const DEFAULT_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);
/// Model rows one catalog answer may carry.
pub const MAX_CATALOG_MODELS: usize = 2048;
/// Catalog reads held at once.
pub const MAX_PENDING_MODEL_REQUESTS: usize = 4;
/// Deadline for one catalog read.
pub const CATALOG_TIMEOUT: Duration = Duration::from_secs(15);
/// Describe reads held at once.
pub const MAX_PENDING_INFO_REQUESTS: usize = 4;
/// Deadline for one describe read.
pub const INFO_TIMEOUT: Duration = Duration::from_secs(5);
/// Tools or skills one describe answer may carry.
pub const MAX_INFO_ITEMS: usize = 500;
const MAX_INFO_TEXT: usize = 300;
const MAX_INFO_PATH: usize = 4096;
/// Questions one ask call may carry.
pub const MAX_ASK_QUESTIONS: usize = 8;
/// Characters of question text or option label one entry may carry.
pub const MAX_ASK_TEXT: usize = 2_000;
/// Options one question may offer.
pub const MAX_ASK_OPTIONS: usize = 32;
/// Longest correlated request id, in UTF-16 units.
const MAX_REQUEST_ID: usize = 128;
/// Bytes read from the pipe at a time.
const READ_CHUNK: usize = 64 * 1024;

/// The static sentence of each failure (`ERROR_TEXT`). Pipe content never reaches one.
#[must_use]
pub fn text_of(key: &str) -> &'static str {
    match key {
        "malformed_frame" => "the peer sent a frame that is not a bridge frame",
        "frame_too_large" => "the peer sent a frame above the 256 KiB cap",
        "unauthenticated" => "the peer sent a request before authenticating",
        "bad_handshake" => "the peer presented a handshake this run does not accept",
        "stale_run_identity" => "the peer sent a request for another session or run epoch",
        "role_mismatch" => "the peer claims a role this run does not have",
        "unknown_tool" => "the peer invoked a company tool this bridge does not offer",
        "tool_role_forbidden" => "the peer invoked a company tool that belongs to another role",
        "duplicate_client" => "a second client presented this run nonce",
        "duplicate_request_id" => "the peer reused a request id that is still pending",
        "too_many_pending" => "the peer has more correlated calls in flight than the bridge allows",
        "unknown_frame" => "the peer sent a frame type this run does not accept",
        "rpc_timeout" => "the host did not answer a correlated call in time",
        "rpc_failed" => "the host failed a correlated call",
        "disposed" => "the bridge was disposed before the handshake completed",
        "abort_timeout" => "the native session did not acknowledge abort in time",
        "abort_pending" => "a native abort is already pending",
        "abort_failed" => "the native session could not abort its active generation",
        "handshake_timeout" => "the extension did not authenticate in time",
        "catalog_busy" => {
            "the native session already has as many model catalog reads in flight as the bridge allows"
        }
        "catalog_timeout" => "the native session did not answer the model catalog request in time",
        "catalog_malformed" => {
            "the native session answered the model catalog request with an unusable catalog"
        }
        "catalog_unavailable" => "the native runtime model catalog is unavailable",
        "info_busy" => "the native session already has as many describe reads in flight",
        "info_timeout" => "the native session did not describe itself in time",
        "info_malformed" => "the native session described itself with an unusable answer",
        "info_unavailable" => "the native runtime does not expose its loaded tools and skills",
        "prompt_not_text" => "a prompt needs text, and a prompt is never images alone",
        "prompt_ack_timeout" => "the native session did not answer whether it took the prompt",
        "prompt_delivery_failed" => "the native session refused the prompt",
        "prompt_malformed" => "the peer sent a prompt this run cannot reassemble",
        "image_type_unsupported" => "a prompt image is not a media type the native runtime accepts",
        "image_data_malformed" => "a prompt image is not canonical base64 image data",
        "image_mime_mismatch" => "a prompt image does not carry the bytes its media type declares",
        "image_too_large" => "a prompt image is larger than one attachment may be",
        "image_budget_exceeded" => "the prompt images exceed the aggregate image byte budget",
        "image_too_many" => "the prompt carries more images than the bridge allows",
        "question_malformed" => "a question or answer does not have the shape this run requires",
        _ => "the bridge is closed",
    }
}

/// The role allowed to invoke each company tool; "*" is every role.
fn tool_owner(tool: &str) -> Option<&'static str> {
    match tool {
        "company_submit_contract" => Some("director"),
        "company_architecture_review" => Some("advisor"),
        "company_task_result" => Some("worker"),
        "company_qa_result" | "company_verify" => Some("qa"),
        "company_judge_result" | "company_report" => Some("judge"),
        "company_ask_user" => Some("*"),
        // Node indexes a plain object, so a name its prototype carries is found, and as no
        // role's name it is refused as another role's tool, not as an unknown one.
        "__proto__"
        | "__defineGetter__"
        | "__defineSetter__"
        | "__lookupGetter__"
        | "__lookupSetter__"
        | "constructor"
        | "hasOwnProperty"
        | "isPrototypeOf"
        | "propertyIsEnumerable"
        | "toLocaleString"
        | "toString"
        | "valueOf" => Some("Object.prototype"),
        _ => None,
    }
}

/// A refusal with Node's `CompanyError` code and static message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeError {
    /// Node's code, e.g. `omp_bridge_disconnected`.
    pub code: String,
    /// Node's static sentence.
    pub message: String,
}

impl BridgeError {
    /// A refusal with this code and message.
    #[must_use]
    pub fn new(code: &str, message: &str) -> Self {
        Self {
            code: code.to_owned(),
            message: message.to_owned(),
        }
    }

    fn of(key: &str) -> Self {
        Self::new(&format!("omp_bridge_{key}"), text_of(key))
    }

    fn disconnected() -> Self {
        Self::of("disconnected")
    }
}

impl fmt::Display for BridgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for BridgeError {}

/// A boxed, sendable future.
pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

/// How the host answered one correlated request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RpcOutcome {
    /// The decision as JSON text (Node writes `result ?? null`, so an absent result is "null").
    Answered(String),
    /// A typed refusal (`OmpBridgeRpcError` or `CompanyError`): code and message pass through.
    Refused {
        /// The refusal's code.
        code: String,
        /// The refusal's message.
        message: String,
    },
    /// Anything else: the extension learns only that the host failed.
    Failed,
}

/// Decides the requests the extension sends (the host's rpcHandler).
pub trait RpcHandler: Send + Sync + 'static {
    /// Answers one request, given as the JSON text Node's handler would receive.
    fn call(&self, request: String) -> BoxFuture<RpcOutcome>;

    /// Hears every change of the number of calls in flight, in order with the calls themselves
    /// (it runs under the bridge's lock, so it must only queue, never wait).
    fn pending(&self, _count: usize) {}
}

/// What the bridge tells its owner, in pipe order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delivery {
    /// The extension authenticated.
    Ready,
    /// One event object as JSON text (an extension event or a static error event).
    Event(String),
}

/// One bridge's identity and deadlines.
#[derive(Debug, Clone)]
pub struct BridgeConfig {
    /// Company session id expected in hello and every request.
    pub session_id: String,
    /// Run epoch expected in hello and every request.
    pub run_epoch: u64,
    /// Company role of the run.
    pub role: String,
    /// Pipe name or socket path, minted by Node.
    pub endpoint: String,
    /// The nonce the extension must present.
    pub nonce: String,
    /// Deadline of one correlated call.
    pub rpc_timeout: Duration,
    /// Deadline for the authenticated hello.
    pub handshake_timeout: Duration,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A frame for the connection's writer task.
enum Out {
    Frame(String, Option<oneshot::Sender<bool>>),
    Close,
}

/// The one accepted connection.
struct Conn {
    id: u64,
    out: mpsc::UnboundedSender<Out>,
    reader: AbortHandle,
}

#[derive(Default)]
struct State {
    disposed: bool,
    authenticated: bool,
    /// Ready is told once; a reconnecting extension authenticates again silently.
    ready_sent: bool,
    conn: Option<Conn>,
    next_conn: u64,
    next_token: u64,
    /// Correlated calls in flight: the token that owns the id, and the call's task.
    pending: HashMap<String, (u64, Option<AbortHandle>)>,
    abort: Option<(String, Waiter)>,
    abort_counter: u64,
    catalog_counter: u64,
    info_counter: u64,
    catalogs: HashMap<String, Waiter>,
    infos: HashMap<String, Waiter>,
    prompts: HashMap<String, Waiter>,
    accept: Option<AbortHandle>,
    handshake: Option<AbortHandle>,
}

impl State {
    fn token(&mut self) -> u64 {
        self.next_token += 1;
        self.next_token
    }

    /// Writes to the live connection, if any (tryWrite).
    fn write(&self, frame: String, ack: Option<oneshot::Sender<bool>>) {
        if let Some(conn) = &self.conn {
            let _ = conn.out.send(Out::Frame(frame, ack));
        }
    }

    /// Writes and reports whether the write drained; false at once without a connection.
    fn write_acked(&self, frame: String) -> oneshot::Receiver<bool> {
        let (tx, rx) = oneshot::channel();
        match &self.conn {
            Some(conn) => {
                let _ = conn.out.send(Out::Frame(frame, Some(tx)));
            }
            None => {
                let _ = tx.send(false);
            }
        }
        rx
    }

    fn live(&self) -> Result<(), BridgeError> {
        if self.conn.is_some() && self.authenticated {
            Ok(())
        } else {
            Err(BridgeError::disconnected())
        }
    }
}

/// Everything a lost channel leaves waiting, released outside the lock.
struct Orphans(Vec<Waiter>);

impl Orphans {
    fn take(state: &mut State) -> Self {
        for (_, (_, task)) in state.pending.drain() {
            if let Some(task) = task {
                task.abort();
            }
        }
        let mut waiters: Vec<Waiter> = state.abort.take().map(|(_, w)| w).into_iter().collect();
        waiters.extend(state.catalogs.drain().map(|(_, w)| w));
        waiters.extend(state.infos.drain().map(|(_, w)| w));
        waiters.extend(state.prompts.drain().map(|(_, w)| w));
        Self(waiters)
    }

    fn fail(self) {
        for waiter in self.0 {
            waiter.settle(Err(BridgeError::disconnected()));
        }
    }
}

/// Whether a frame names this run.
fn same_run(frame: &Map<String, Value>, config: &BridgeConfig) -> bool {
    frame.get("sessionId").and_then(Value::as_str) == Some(config.session_id.as_str())
        && same_number(frame.get("runEpoch"), config.run_epoch)
}

/// Constant-time nonce compare that tolerates a length mismatch.
fn secrets_match(expected: &str, presented: Option<&Value>) -> bool {
    let Some(presented) = non_empty(presented) else {
        return false;
    };
    let (a, b) = (expected.as_bytes(), presented.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0_u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The code and message of a refusal answer, with Node's defaults.
fn answer_error(frame: &Map<String, Value>, default_code: &str, default_key: &str) -> BridgeError {
    let error = frame.get("error").and_then(Value::as_object);
    let field = |key: &str| error.and_then(|e| non_empty(e.get(key)));
    BridgeError::new(
        field("code").unwrap_or(default_code),
        field("message").unwrap_or(text_of(default_key)),
    )
}

fn error_event(code: &str, message: &str) -> String {
    Obj::new()
        .str("k", "error")
        .str("code", code)
        .str("message", message)
        .end()
}

fn rpc_error_frame(id: &str, code: &str, message: &str) -> String {
    let error = Obj::new().str("code", code).str("message", message).end();
    Obj::new()
        .num("v", PROTOCOL_VERSION)
        .str("t", "rpc_result")
        .str("id", id)
        .bool("ok", false)
        .raw("error", &error)
        .frame()
}

/// Whether a read loop goes on after a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flow {
    Continue,
    Close,
}

/// Host endpoint for one managed run.
#[derive(Clone)]
pub struct OmpBridge {
    inner: Arc<Inner>,
}

struct Inner {
    config: BridgeConfig,
    rpc: Arc<dyn RpcHandler>,
    state: Mutex<State>,
    deliveries: Mutex<Option<mpsc::Sender<Delivery>>>,
}

mod host;
mod requests;

use requests::Waiter;

#[cfg(test)]
mod tests;

impl fmt::Debug for OmpBridge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OmpBridge")
            .field("session_id", &self.inner.config.session_id)
            .field("run_epoch", &self.inner.config.run_epoch)
            .finish_non_exhaustive()
    }
}

impl OmpBridge {
    /// Binds the endpoint and starts accepting; the handshake deadline starts now. Must run
    /// inside a tokio runtime. The returned bridge is bound (Node's `bound`).
    ///
    /// # Errors
    /// When the endpoint cannot be bound (the name is taken, the directory is missing).
    pub fn bind(
        config: BridgeConfig,
        rpc: Arc<dyn RpcHandler>,
        deliveries: mpsc::Sender<Delivery>,
    ) -> io::Result<Self> {
        let listener = listener::Listener::bind(&config.endpoint)?;
        let handshake = config.handshake_timeout;
        let inner = Arc::new(Inner {
            config,
            rpc,
            state: Mutex::default(),
            deliveries: Mutex::new(Some(deliveries)),
        });
        let accept = tokio::spawn(host::accept_loop(Arc::downgrade(&inner), listener));
        let timer = tokio::spawn(host::handshake_timer(Arc::downgrade(&inner), handshake));
        let mut state = lock(&inner.state);
        state.accept = Some(accept.abort_handle());
        state.handshake = Some(timer.abort_handle());
        drop(state);
        Ok(Self { inner })
    }

    /// Correlated calls accepted and not yet answered.
    #[must_use]
    pub fn pending_rpcs(&self) -> usize {
        lock(&self.inner.state).pending.len()
    }

    /// Delivers a prompt (the JSON of `OmpBridgeSendPrompt`) and resolves once the native session
    /// answered for it.
    ///
    /// # Errors
    /// Node's refusals: a bad request id, a stale epoch, no text, an image that fails
    /// validation, too many or duplicate pending prompts, no live extension, a refused or
    /// unacknowledged delivery.
    pub async fn send_prompt(&self, input: &str) -> Result<(), BridgeError> {
        self.inner.send_prompt(input).await
    }

    /// Aborts the current native generation.
    ///
    /// # Errors
    /// No live extension, an abort already pending, a refusal or no answer within 5 s.
    pub async fn abort(&self) -> Result<(), BridgeError> {
        self.inner.abort().await
    }

    /// Delivers a board answer (the JSON of `OmpBridgeAnswerQuestion`).
    ///
    /// # Errors
    /// A malformed answer, a stale epoch or no live extension.
    pub async fn answer_question(&self, input: &str) -> Result<(), BridgeError> {
        self.inner.question(input, "question_result").await
    }

    /// Withdraws a question (the JSON of `OmpBridgeCancelQuestion`).
    ///
    /// # Errors
    /// A malformed withdrawal, a stale epoch or no live extension.
    pub async fn cancel_question(&self, input: &str) -> Result<(), BridgeError> {
        self.inner.question(input, "question_cancel").await
    }

    /// Reads the runtime's model catalog: the JSON of `OmpBridgeModelCatalog`.
    ///
    /// # Errors
    /// Busy, no live extension, a timeout, another run's answer, a refusal or a malformed one.
    pub async fn request_model_catalog(&self) -> Result<String, BridgeError> {
        self.inner.read(requests::Read::Catalog).await
    }

    /// Reads what the session has loaded: the JSON of `OmpBridgeSessionDescription`.
    ///
    /// # Errors
    /// Busy, no live extension, a timeout, another run's answer, a refusal or a malformed one.
    pub async fn request_session_info(&self) -> Result<String, BridgeError> {
        self.inner.read(requests::Read::Info).await
    }

    /// Answers everything in flight, drops the channel and stops listening. Idempotent.
    pub fn dispose(&self) {
        self.inner.dispose();
    }

    /// Whether the bridge was disposed (by its owner or by its handshake deadline).
    #[must_use]
    pub fn is_disposed(&self) -> bool {
        lock(&self.inner.state).disposed
    }
}

impl Inner {
    fn set_pending(&self, state: &State) {
        self.rpc.pending(state.pending.len());
    }

    async fn deliver(&self, item: Delivery) {
        let tx = lock(&self.deliveries).clone();
        if let Some(tx) = tx {
            let _ = tx.send(item).await;
        }
    }

    async fn report(&self, code: &str, message: &str) {
        self.deliver(Delivery::Event(error_event(code, message)))
            .await;
    }

    async fn report_key(&self, key: &str) {
        self.report(&format!("omp_bridge_{key}"), text_of(key))
            .await;
    }

    fn dispose(&self) {
        let (conn, pending, orphans, tasks) = {
            let mut state = lock(&self.state);
            if state.disposed {
                return;
            }
            state.disposed = true;
            state.authenticated = false;
            let pending: Vec<String> = state.pending.keys().cloned().collect();
            let orphans = Orphans::take(&mut state);
            self.set_pending(&state);
            let tasks = [state.accept.take(), state.handshake.take()];
            (state.conn.take(), pending, orphans, tasks)
        };
        if let Some(conn) = &conn {
            // The extension stops waiting for decisions that can no longer arrive.
            for id in pending {
                let frame =
                    rpc_error_frame(&id, "omp_bridge_disconnected", text_of("disconnected"));
                let _ = conn.out.send(Out::Frame(frame, None));
            }
            let _ = conn.out.send(Out::Close);
            conn.reader.abort();
        }
        orphans.fail();
        for task in tasks.into_iter().flatten() {
            task.abort();
        }
        lock(&self.deliveries).take();
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.config.endpoint);
    }
}
