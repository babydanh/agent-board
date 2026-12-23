//! The axum front door: `/ws` with the privilege tiers of design §6b, the
//! gated `/terminal/:agentId` and `/share-ws/:token` sockets, health, hooks,
//! the Bearer routes, the static SPA and `@fastify/cors`'s `origin: true`.
//! A port of `server/src/httpServer.ts` and the route modules it registers.
//!
//! Scope: one [`FrontDoor`] per board process. Per socket: one egress gate,
//! one outbound queue, one id. Per front door: the [`Hub`] every broadcast
//! goes through and the terminal lease map.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Request, State};
use axum::http::header::{self, HeaderMap, HeaderName, HeaderValue};
use axum::http::{Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use pa_rpc::BoxFuture;
use serde_json::{Map, Value, json};
use tokio::sync::{Notify, mpsc};
use tower_http::services::{ServeDir, ServeFile};

use crate::agent_api::{self, AgentApi};
use crate::auth::{self, HandshakeVerdict};
use crate::egress::{CompanyClientGate, CompanyViewMode, CompanyViewSource, TerminalLeases};
use crate::ingress::{Ingress, Outbound, SocketInfo};
use crate::share::Shares;
use crate::terminals::{Frame, Session, Terminals};
use crate::voice_routes::{MAX_AUDIO_BYTES, VoiceRoutes};

/// Largest WebSocket message or frame a client may send (Node's `ws` takes
/// 100 MiB; the largest real message, a 6 MiB attachment in base64, fits).
pub const MAX_WS_MESSAGE_BYTES: usize = 16 * 1024 * 1024;
/// Open `/ws` sockets a board holds at once (CWE-770: every broadcast visits each one).
pub const MAX_WS_SOCKETS: usize = 256;
/// Of those, read-only ones; the rest stays free for privileged sockets.
pub const MAX_READ_ONLY_WS_SOCKETS: usize = 192;
/// `MAX_HOOK_BODY_SIZE`: Fastify's body limit for the hook route.
const MAX_HOOK_BODY_SIZE: usize = 65_536;
/// Messages queued for one socket before it counts as a stalled reader.
const OUTBOUND_QUEUE: usize = 8_192;
/// Bytes queued for one socket before it counts as a stalled reader.
const MAX_QUEUED_BYTES: usize = 32 * 1024 * 1024;
/// Longest a single frame may take to reach a socket that stopped reading.
const SEND_TIMEOUT: Duration = Duration::from_secs(10);
/// Message limit of the sockets that never take input (a refused `/terminal`, `/share-ws`).
const CONTROL_WS_MAX_BYTES: usize = 64 * 1024;
/// Fastify's default `bodyLimit`: the JSON bodies of the agent and voice routes.
const MAX_JSON_BODY_SIZE: usize = 1_048_576;
const WS_CLOSE_UNAUTHORIZED: u16 = 4001;
const WS_CLOSE_FORBIDDEN_ORIGIN: u16 = 4003;
const WS_CLOSE_NO_SESSION: u16 = 4004;
/// RFC 6455 "try again later": the socket did not read its queue.
const WS_CLOSE_SLOW_READER: u16 = 1013;
/// RFC 6455 "try again later": the board holds as many sockets as it takes.
const WS_CLOSE_FULL: u16 = 1013;
const CLOSE_FLUSH: Duration = Duration::from_secs(1);
const LIBRARY_ACCESS_DENIED_REASON: &str = "Không có quyền truy cập.";
const LIBRARY_PROOF_NOT_FOUND_REASON: &str = "Không tìm thấy tệp minh chứng.";
const ROUTE_PENDING: &str =
    "Route này chưa chạy trên engine rust (task 3.10 c); chạy board với --engine node.";
const SHARE_TOKEN_PATTERN: &str = "^[A-Za-z0-9_-]{16,64}$";
const SHARE_CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self'; img-src 'self' data:; font-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
const SHARE_NOT_FOUND_PAGE: &str = "<!doctype html><html lang=\"vi\"><head><meta charset=\"utf-8\"><meta name=\"robots\" content=\"noindex\"><title>Link không dùng được</title></head><body style=\"font-family:system-ui;padding:2rem\"><p>Link này đã hết hạn hoặc đã bị thu hồi.</p></body></html>";

/// What the front door is built from.
pub struct FrontDoorConfig {
    /// The board token. Never logged.
    pub token: String,
    /// `--host` (the bind address joins the privileged names when specific).
    pub bind_host: String,
    /// `--allowed-host` names.
    pub allowed_hosts: Vec<String>,
    /// `dist/webview`; `None` or a folder without `index.html` serves no SPA.
    pub static_dir: Option<PathBuf>,
    /// What client messages do.
    pub ingress: Arc<dyn Ingress>,
    /// The active company folder, for the egress gate's folder half.
    pub view_source: Arc<dyn CompanyViewSource>,
}

/// The task 3.10 (c) surfaces a board serves when it runs them; each one left out answers
/// as before (`/terminal` finds no terminal, `/share` no link, the Bearer routes 501).
#[derive(Clone, Default)]
pub struct Extensions {
    /// The board's terminals (`/terminal/:agentId`).
    pub terminals: Option<Arc<Terminals>>,
    /// The share links (`/share/:token`, `/share-ws/:token`).
    pub shares: Option<Arc<Shares>>,
    /// `/api/agent/*`.
    pub agent: Option<Arc<AgentApi>>,
    /// `/api/voice/*`.
    pub voice: Option<Arc<VoiceRoutes>>,
    /// `/api/library/proofs/:proofId`.
    pub proofs: Option<ProofFiles>,
}

/// The file behind a proof id that a library search of this process handed out.
pub type ProofFiles = Arc<dyn Fn(String) -> BoxFuture<Option<PathBuf>> + Send + Sync>;

/// A listener every broadcast passes (the per-socket project tree triggers).
pub type BroadcastObserver = Arc<dyn Fn(&Value) + Send + Sync>;

struct Subscriber {
    gate: Arc<Mutex<CompanyClientGate>>,
    queue: Arc<Outq>,
}

/// One socket's outbound queue, bounded by count and by bytes.
struct Outq {
    tx: mpsc::Sender<String>,
    /// Set when the queue overflows: the socket is cut off.
    stalled: Notify,
    /// Bytes queued and not yet handed to the socket.
    bytes: AtomicUsize,
}

impl Outq {
    /// Queues `text`; past either bound the socket counts as stalled.
    fn push(&self, text: String) {
        let len = text.len();
        if self.bytes.fetch_add(len, Ordering::Relaxed) + len > MAX_QUEUED_BYTES {
            self.bytes.fetch_sub(len, Ordering::Relaxed);
            self.stalled.notify_one();
            return;
        }
        if self.tx.try_send(text).is_err() {
            self.bytes.fetch_sub(len, Ordering::Relaxed);
            self.stalled.notify_one();
        }
    }
}

/// Fan-out of broadcasts to every open `/ws` socket through its egress gate
/// (the store `broadcast` path of Node).
#[derive(Default)]
pub struct Hub {
    subscribers: Mutex<HashMap<u64, Subscriber>>,
    next_id: AtomicU64,
    observers: Mutex<Vec<BroadcastObserver>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Hub {
    /// Sends `message` to every socket whose gate allows it.
    pub fn broadcast(&self, message: &Value) {
        let Ok(text) = serde_json::to_string(message) else {
            return;
        };
        {
            let subscribers = lock(&self.subscribers);
            for subscriber in subscribers.values() {
                if lock(&subscriber.gate).allows_delivery(message) {
                    subscriber.queue.push(text.clone());
                }
            }
        }
        let observers = lock(&self.observers).clone();
        for observer in observers {
            observer(message);
        }
    }

    /// Runs `observer` after every broadcast, for the life of the hub.
    pub fn observe(&self, observer: BroadcastObserver) {
        lock(&self.observers).push(observer);
    }

    fn subscribe(&self, subscriber: Subscriber) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        lock(&self.subscribers).insert(id, subscriber);
        id
    }

    fn unsubscribe(&self, id: u64) {
        lock(&self.subscribers).remove(&id);
    }
}

/// Open `/ws` sockets: all of them, and the read-only ones among them.
#[derive(Default)]
struct SocketCount {
    total: AtomicUsize,
    read_only: AtomicUsize,
}

/// One counted socket; dropping it frees the place.
struct SocketSlot {
    count: Arc<SocketCount>,
    privileged: bool,
}

fn take_one(counter: &AtomicUsize, cap: usize) -> bool {
    if counter.fetch_add(1, Ordering::AcqRel) < cap {
        return true;
    }
    counter.fetch_sub(1, Ordering::AcqRel);
    false
}

impl SocketCount {
    /// A place for one more socket, or `None` past `MAX_WS_SOCKETS` (read-only sockets past
    /// `MAX_READ_ONLY_WS_SOCKETS`).
    fn admit(self: &Arc<Self>, privileged: bool) -> Option<SocketSlot> {
        if !privileged && !take_one(&self.read_only, MAX_READ_ONLY_WS_SOCKETS) {
            return None;
        }
        if !take_one(&self.total, MAX_WS_SOCKETS) {
            if !privileged {
                self.read_only.fetch_sub(1, Ordering::AcqRel);
            }
            return None;
        }
        Some(SocketSlot {
            count: Arc::clone(self),
            privileged,
        })
    }
}

impl Drop for SocketSlot {
    fn drop(&mut self) {
        self.count.total.fetch_sub(1, Ordering::AcqRel);
        if !self.privileged {
            self.count.read_only.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

struct Shared {
    token: String,
    sockets: Arc<SocketCount>,
    allowed_hostnames: BTreeSet<String>,
    hub: Arc<Hub>,
    ingress: Arc<dyn Ingress>,
    leases: TerminalLeases,
    view_source: Arc<dyn CompanyViewSource>,
    spa: Option<PathBuf>,
    started: Instant,
    ext: Extensions,
}

type St = Arc<Shared>;

/// The board's HTTP and WebSocket surface.
pub struct FrontDoor {
    shared: St,
    router: Router,
}

impl FrontDoor {
    /// Builds the routes.
    #[must_use]
    pub fn new(config: FrontDoorConfig) -> Self {
        Self::with_extensions(config, Extensions::default())
    }

    /// Builds the routes with the (c) surfaces `ext` names.
    #[must_use]
    pub fn with_extensions(config: FrontDoorConfig, ext: Extensions) -> Self {
        let spa = config
            .static_dir
            .filter(|dir| dir.join("index.html").is_file());
        let shared = Arc::new(Shared {
            allowed_hostnames: auth::privileged_hostnames(&config.bind_host, &config.allowed_hosts),
            token: config.token,
            sockets: Arc::default(),
            hub: Arc::new(Hub::default()),
            ingress: config.ingress,
            leases: TerminalLeases::default(),
            view_source: config.view_source,
            spa,
            started: Instant::now(),
            ext,
        });
        let router = Router::new()
            .route("/api/health", get(health))
            .route("/api/hooks/{provider_id}", post(hooks))
            .route("/ws", get(ws_route))
            .route("/terminal/{agent_id}", get(terminal_route))
            .route("/share/{token}", get(share_page))
            .route("/share-ws/{token}", get(share_ws))
            .route("/api/agent/status", get(agent_status))
            .route("/api/agent/task", get(agent_task))
            .route("/api/agent/report", post(agent_report))
            .route("/api/voice/transcribe", post(voice_transcribe))
            .route("/api/voice/capture", post(voice_capture))
            .route("/api/library/proofs/{proof_id}", get(library_proof))
            .fallback(fallback)
            .method_not_allowed_fallback(fallback)
            .layer(middleware::from_fn(cors))
            .with_state(Arc::clone(&shared));
        Self { shared, router }
    }

    /// The broadcast fan-out of this front door.
    #[must_use]
    pub fn hub(&self) -> Arc<Hub> {
        Arc::clone(&self.shared.hub)
    }

    /// The routes, ready for `axum::serve`.
    pub fn router(&self) -> Router {
        self.router.clone()
    }
}

fn header_str<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Option<&'a str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

fn json_response(status: StatusCode, body: &Value) -> Response {
    let text = serde_json::to_string(body).unwrap_or_default();
    (
        status,
        [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
        text,
    )
        .into_response()
}

fn text_response(status: StatusCode, body: &'static str) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        body,
    )
        .into_response()
}

/// Fastify's schema-validation reply for a path parameter.
fn param_mismatch(name: &str, pattern: &str) -> Response {
    json_response(
        StatusCode::BAD_REQUEST,
        &json!({
            "statusCode": 400,
            "code": "FST_ERR_VALIDATION",
            "error": "Bad Request",
            "message": format!("params/{name} must match pattern \"{pattern}\""),
        }),
    )
}

fn bearer_ok(state: &Shared, headers: &HeaderMap) -> bool {
    auth::bearer_token_valid(header_str(headers, &header::AUTHORIZATION), &state.token)
}

async fn health(State(state): State<St>) -> Response {
    json_response(
        StatusCode::OK,
        &json!({ "status": "ok", "uptime": state.started.elapsed().as_secs(), "pid": std::process::id() }),
    )
}

/// `POST /api/hooks/:providerId`: Bearer, then `ok`. The legacy hook events
/// themselves are not processed under the Rust engine (decision D2).
async fn hooks(
    State(state): State<St>,
    Path(provider_id): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    if axum::body::to_bytes(body, MAX_HOOK_BODY_SIZE)
        .await
        .is_err()
    {
        return json_response(
            StatusCode::PAYLOAD_TOO_LARGE,
            &json!({ "statusCode": 413, "code": "FST_ERR_CTP_BODY_TOO_LARGE", "error": "Payload Too Large", "message": "Request body is too large" }),
        );
    }
    let valid_id = !provider_id.is_empty()
        && provider_id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !valid_id {
        return param_mismatch("providerId", "^[a-z0-9-]+$");
    }
    if !bearer_ok(&state, &headers) {
        return text_response(StatusCode::UNAUTHORIZED, "unauthorized");
    }
    text_response(StatusCode::OK, "ok")
}

fn unauthorized() -> Response {
    json_response(
        StatusCode::UNAUTHORIZED,
        &json!({ "error": "unauthorized" }),
    )
}

/// A board that does not serve the route: the Bearer check, then 501.
fn route_pending() -> Response {
    json_response(
        StatusCode::NOT_IMPLEMENTED,
        &json!({ "error": ROUTE_PENDING }),
    )
}

fn answer(status: u16, body: &Value) -> Response {
    json_response(
        StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        body,
    )
}

fn too_large() -> Response {
    json_response(
        StatusCode::PAYLOAD_TOO_LARGE,
        &json!({ "statusCode": 413, "code": "FST_ERR_CTP_BODY_TOO_LARGE", "error": "Payload Too Large", "message": "Request body is too large" }),
    )
}

/// `GET /api/agent/status` (`agentApi.ts:177-221`). The Bearer check runs before the
/// handler, as Fastify's `preHandler`.
async fn agent_status(
    State(state): State<St>,
    headers: HeaderMap,
    uri: axum::http::Uri,
) -> Response {
    if !bearer_ok(&state, &headers) {
        return unauthorized();
    }
    let Some(api) = state.ext.agent.clone() else {
        return route_pending();
    };
    let (status, body) = api.status(&agent_api::query_fields(uri.query())).await;
    answer(status, &body)
}

/// `GET /api/agent/task` (`agentApi.ts:223-230`).
async fn agent_task(State(state): State<St>, headers: HeaderMap, uri: axum::http::Uri) -> Response {
    if !bearer_ok(&state, &headers) {
        return unauthorized();
    }
    let Some(api) = state.ext.agent.clone() else {
        return route_pending();
    };
    answer(200, &api.task(&agent_api::query_fields(uri.query())))
}

/// `POST /api/agent/report` (`agentApi.ts:232-252`). The token is checked before the body is
/// read (Fastify parses first): an unauthenticated caller never gets a body parsed.
async fn agent_report(State(state): State<St>, headers: HeaderMap, body: Body) -> Response {
    if !bearer_ok(&state, &headers) {
        return unauthorized();
    }
    let Some(api) = state.ext.agent.clone() else {
        return route_pending();
    };
    let Ok(bytes) = axum::body::to_bytes(body, MAX_JSON_BODY_SIZE).await else {
        return too_large();
    };
    let fields = if bytes.is_empty() {
        Map::new()
    } else {
        match serde_json::from_slice::<Value>(&bytes) {
            Ok(Value::Object(fields)) => fields,
            // A JSON value that is no object has no `item` and no `text`.
            Ok(_) => Map::new(),
            Err(_) => {
                return json_response(
                    StatusCode::BAD_REQUEST,
                    &json!({ "statusCode": 400, "code": "FST_ERR_CTP_INVALID_JSON", "error": "Bad Request", "message": "Body is not valid JSON but content-type is set to 'application/json'" }),
                );
            }
        }
    };
    let (status, body) = api.report(&fields).await;
    answer(status, &body)
}

/// `POST /api/voice/transcribe` (`voiceRoutes.ts:89-110`): `audio/*` bodies up to 25 MiB; any
/// other body (up to Fastify's 1 MiB) is no audio. The token is checked before the body is read.
async fn voice_transcribe(State(state): State<St>, headers: HeaderMap, body: Body) -> Response {
    if !bearer_ok(&state, &headers) {
        return unauthorized();
    }
    let Some(voice) = state.ext.voice.clone() else {
        return route_pending();
    };
    let content_type = header_str(&headers, &header::CONTENT_TYPE).unwrap_or_default();
    let is_audio = content_type.to_ascii_lowercase().starts_with("audio/");
    let limit = if is_audio {
        MAX_AUDIO_BYTES
    } else {
        MAX_JSON_BODY_SIZE
    };
    let Ok(bytes) = axum::body::to_bytes(body, limit).await else {
        return too_large();
    };
    if !is_audio {
        return answer(
            400,
            &json!({ "error": crate::voice_routes::NO_AUDIO_REASON }),
        );
    }
    let content_type = if content_type.is_empty() {
        "audio/webm"
    } else {
        content_type
    };
    let (status, body) = voice.transcribe(&bytes, content_type).await;
    answer(status, &body)
}

/// `POST /api/voice/capture` (`voiceRoutes.ts:112-124`).
async fn voice_capture(State(state): State<St>, headers: HeaderMap) -> Response {
    if !bearer_ok(&state, &headers) {
        return unauthorized();
    }
    let Some(voice) = state.ext.voice.clone() else {
        return route_pending();
    };
    match voice.capture().await {
        Ok(png) => (StatusCode::OK, [(header::CONTENT_TYPE, "image/png")], png).into_response(),
        Err(reason) => answer(502, &json!({ "error": reason })),
    }
}

/// Proof files: a proof id comes from a library search of this process.
async fn library_proof(
    State(state): State<St>,
    Path(proof_id): Path<String>,
    request: Request,
) -> Response {
    if !bearer_ok(&state, request.headers()) {
        return json_response(
            StatusCode::UNAUTHORIZED,
            &json!({ "error": LIBRARY_ACCESS_DENIED_REASON }),
        );
    }
    let found = match &state.ext.proofs {
        Some(find) => find(proof_id).await,
        None => None,
    };
    if let Some(file) = found
        && let Ok(response) = ServeFile::new(file).try_call(request).await
        && response.status() != StatusCode::NOT_FOUND
    {
        return response.map(Body::new);
    }
    json_response(
        StatusCode::NOT_FOUND,
        &json!({ "error": LIBRARY_PROOF_NOT_FOUND_REASON }),
    )
}

fn share_token_ok(token: &str) -> bool {
    (16..=64).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// `GET /share/:token` (`shareRoutes.ts:103-129`): the viewer page of a live link, else
/// the same 404 for an unknown, expired or revoked one.
async fn share_page(State(state): State<St>, Path(token): Path<String>) -> Response {
    if !share_token_ok(&token) {
        return param_mismatch("token", SHARE_TOKEN_PATTERN);
    }
    let label = state
        .ext
        .shares
        .as_ref()
        .and_then(|shares| shares.label(&token));
    let (status, page) = match label {
        Some(label) => (StatusCode::OK, crate::share::viewer_page(&label)),
        None => (StatusCode::NOT_FOUND, SHARE_NOT_FOUND_PAGE.to_owned()),
    };
    (
        status,
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
            (HeaderName::from_static("x-robots-tag"), "noindex, nofollow"),
            (header::CONTENT_SECURITY_POLICY, SHARE_CSP),
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
        ],
        page,
    )
        .into_response()
}

async fn close_with(mut socket: WebSocket, code: u16, reason: &'static str) {
    let frame = CloseFrame {
        code,
        reason: Utf8Bytes::from_static(reason),
    };
    if socket.send(Message::Close(Some(frame))).await.is_ok() {
        // Wait for the peer's close so the frame is flushed before the drop.
        let _ = tokio::time::timeout(CLOSE_FLUSH, socket.recv()).await;
    }
}

/// `GET /share-ws/:token` (`shareRoutes.ts:131-210`): the Origin gate, then the link's feed,
/// read-only: whatever the viewer sends is dropped unread.
async fn share_ws(
    State(state): State<St>,
    Path(token): Path<String>,
    headers: HeaderMap,
    ws: Result<WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>,
) -> Response {
    if !share_token_ok(&token) {
        return param_mismatch("token", SHARE_TOKEN_PATTERN);
    }
    let ws = match ws {
        Ok(ws) => ws,
        Err(rejection) => return rejection.into_response(),
    };
    let allowed = auth::is_allowed_ws_origin(
        header_str(&headers, &header::ORIGIN),
        header_str(&headers, &header::HOST),
    );
    ws.max_message_size(CONTROL_WS_MAX_BYTES)
        .max_frame_size(CONTROL_WS_MAX_BYTES)
        .on_upgrade(move |socket| async move {
            if !allowed {
                return close_with(socket, WS_CLOSE_FORBIDDEN_ORIGIN, "forbidden origin").await;
            }
            let Some(shares) = state.ext.shares.clone() else {
                return close_with(socket, crate::share::WS_CLOSE_SHARE_UNKNOWN, "unknown link")
                    .await;
            };
            match shares.open(&token).await {
                Ok(viewer) => watch_share(socket, viewer).await,
                Err((code, reason)) => close_with(socket, code, reason).await,
            }
        })
}

async fn send_frame(socket: &mut WebSocket, frame: &Frame) -> bool {
    let send = socket.send(Message::Text(frame.encode().into()));
    matches!(tokio::time::timeout(SEND_TIMEOUT, send).await, Ok(Ok(())))
}

/// One viewer of a share link until it leaves or the link ends.
async fn watch_share(mut socket: WebSocket, mut viewer: crate::share::Viewer) {
    let mut live = true;
    loop {
        tokio::select! {
            frame = viewer.frames.recv(), if live => {
                // Cut off before the exit: the viewer did not read its queue, so free the seat.
                let Some(frame) = frame else {
                    let frame = CloseFrame { code: WS_CLOSE_SLOW_READER, reason: Utf8Bytes::from_static("outbound queue full") };
                    let _ = tokio::time::timeout(CLOSE_FLUSH, socket.send(Message::Close(Some(frame)))).await;
                    return;
                };
                // After the exit the screen stays up, as in Node, until the link ends.
                live = !matches!(frame, Frame::Exit(_));
                if !send_frame(&mut socket, &frame).await {
                    return;
                }
            }
            _ = &mut viewer.ended => {
                return close_with(socket, crate::share::WS_CLOSE_SHARE_ENDED, "share ended").await;
            }
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(_)) => {}
            },
        }
    }
}

/// One attached `/terminal` socket: the screen first, then output and the exit; input and
/// resize frames reach the process. Closing detaches only: the process outlives the socket.
async fn run_terminal(mut socket: WebSocket, session: Arc<Session>) {
    let mut frames = session.attach().await;
    let mut ended = false;
    loop {
        tokio::select! {
            frame = frames.recv(), if !ended => {
                // Cut off without an exit: the socket did not read its queue.
                let Some(frame) = frame else {
                    let frame = CloseFrame { code: WS_CLOSE_SLOW_READER, reason: Utf8Bytes::from_static("outbound queue full") };
                    let _ = tokio::time::timeout(CLOSE_FLUSH, socket.send(Message::Close(Some(frame)))).await;
                    return;
                };
                ended = matches!(frame, Frame::Exit(_));
                if !send_frame(&mut socket, &frame).await {
                    return;
                }
            }
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Text(text))) => client_frame(&session, text.as_str()),
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(_)) => {}
            },
        }
    }
}

/// `parseClientFrame`: input or a resize with positive integers; anything else is ignored.
fn client_frame(session: &Session, raw: &str) {
    let Ok(Value::Object(frame)) = serde_json::from_str::<Value>(raw) else {
        return;
    };
    match frame.get("type").and_then(Value::as_str) {
        Some("input") => {
            if let Some(data) = frame.get("data").and_then(Value::as_str) {
                session.write(data);
            }
        }
        Some("resize") => {
            let dim = |key: &str| frame.get(key).and_then(Value::as_u64).filter(|n| *n > 0);
            if let (Some(cols), Some(rows)) = (dim("cols"), dim("rows")) {
                session.resize(cols, rows);
            }
        }
        _ => {}
    }
}

/// `GET /terminal/:agentId` (`terminalRoutes.ts:52-150`): the same privilege verdict as
/// `/ws`, then the Origin check, then the agent's live terminal (never a new one).
async fn terminal_route(
    State(state): State<St>,
    Path(agent_id): Path<String>,
    headers: HeaderMap,
    uri: axum::http::Uri,
    ws: Result<WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>,
) -> Response {
    if agent_id.is_empty() || !agent_id.bytes().all(|b| b.is_ascii_digit()) {
        return param_mismatch("agentId", "^[0-9]+$");
    }
    let ws = match ws {
        Ok(ws) => ws,
        Err(rejection) => return rejection.into_response(),
    };
    let host = header_str(&headers, &header::HOST);
    let verdict = auth::handshake_verdict(
        uri.path_and_query()
            .map(axum::http::uri::PathAndQuery::as_str),
        host,
        &state.token,
        &state.allowed_hostnames,
    );
    let origin_ok = auth::is_allowed_ws_origin(header_str(&headers, &header::ORIGIN), host);
    let (code, reason) = match verdict {
        HandshakeVerdict::BadToken => (WS_CLOSE_UNAUTHORIZED, "unauthorized"),
        HandshakeVerdict::UntrustedHost => (WS_CLOSE_FORBIDDEN_ORIGIN, "forbidden origin"),
        HandshakeVerdict::Privileged if !origin_ok => {
            (WS_CLOSE_FORBIDDEN_ORIGIN, "forbidden origin")
        }
        HandshakeVerdict::Privileged => {
            let session = agent_id
                .parse::<i64>()
                .ok()
                .and_then(|id| state.ext.terminals.as_ref()?.get(id));
            if let Some(session) = session {
                return ws
                    .max_message_size(MAX_WS_MESSAGE_BYTES)
                    .max_frame_size(MAX_WS_MESSAGE_BYTES)
                    .on_upgrade(move |socket| run_terminal(socket, session));
            }
            (WS_CLOSE_NO_SESSION, "no terminal for agent")
        }
    };
    ws.max_message_size(CONTROL_WS_MAX_BYTES)
        .max_frame_size(CONTROL_WS_MAX_BYTES)
        .on_upgrade(move |socket| close_with(socket, code, reason))
}

/// `GET /ws`: the connection gate (same-origin), then the privilege verdict.
async fn ws_route(
    State(state): State<St>,
    headers: HeaderMap,
    uri: axum::http::Uri,
    ws: WebSocketUpgrade,
) -> Response {
    let host = header_str(&headers, &header::HOST);
    let origin_ok = auth::is_allowed_ws_origin(header_str(&headers, &header::ORIGIN), host);
    let verdict = auth::handshake_verdict(
        uri.path_and_query()
            .map(axum::http::uri::PathAndQuery::as_str),
        host,
        &state.token,
        &state.allowed_hostnames,
    );
    if origin_ok && verdict == HandshakeVerdict::UntrustedHost {
        // The operator has the right URL under a name they never listed: say how to fix it.
        eprintln!(
            "[Pixel Agents] Tokened connection via Host \"{}\" is read-only: restart with --allowed-host <that name> to allow changes from it.",
            host.unwrap_or("")
        );
    }
    ws.max_message_size(MAX_WS_MESSAGE_BYTES)
        .max_frame_size(MAX_WS_MESSAGE_BYTES)
        .on_upgrade(move |socket| async move {
            if !origin_ok {
                return close_with(socket, WS_CLOSE_FORBIDDEN_ORIGIN, "forbidden origin").await;
            }
            let privileged = verdict == HandshakeVerdict::Privileged;
            // Counted before it subscribes: past the cap it never joins the broadcast fan-out.
            let Some(slot) = state.sockets.admit(privileged) else {
                return close_with(socket, WS_CLOSE_FULL, "too many sockets").await;
            };
            run_socket(state, socket, privileged).await;
            drop(slot);
        })
}

/// Replies to one socket: observed by its gate (a `terminalAttached` grants
/// the lease), never filtered, as Node's direct replies.
struct SocketOut {
    gate: Arc<Mutex<CompanyClientGate>>,
    queue: Arc<Outq>,
}

impl Outbound for SocketOut {
    fn reply(&self, message: Value) {
        self.reply_ref(&message);
    }

    fn reply_ref(&self, message: &Value) {
        lock(&self.gate).observe_outbound(message);
        if let Ok(text) = serde_json::to_string(message) {
            self.queue.push(text);
        }
    }

    fn set_company_view(&self, mode: CompanyViewMode) {
        lock(&self.gate).set_company_view(mode);
    }

    fn company_view(&self) -> CompanyViewMode {
        lock(&self.gate).company_view_mode()
    }

    fn terminal_attached(&self, session_id: &str, lease_id: &str) {
        lock(&self.gate).grant(session_id, lease_id);
    }

    fn terminal_detached(&self, session_id: &str, lease_id: &str) {
        lock(&self.gate).release(session_id, Some(lease_id));
    }
}

fn dispatch(state: &Shared, socket: &SocketInfo, out: &Arc<dyn Outbound>, raw: &str) {
    // Malformed JSON and non-objects are ignored, as Node does.
    let Ok(Value::Object(msg)) = serde_json::from_str::<Value>(raw) else {
        return;
    };
    if let Some(kind) = msg.get("type").and_then(Value::as_str) {
        println!(
            "[Pixel Agents] WS client message: {}",
            crate::ingress::loggable_type(kind)
        );
    }
    let msg: Map<String, Value> = msg;
    state.ingress.handle(socket, &msg, out);
}

async fn run_socket(state: St, mut socket: WebSocket, privileged: bool) {
    let (tx, mut rx) = mpsc::channel::<String>(OUTBOUND_QUEUE);
    let queue = Arc::new(Outq {
        tx,
        stalled: Notify::new(),
        bytes: AtomicUsize::new(0),
    });
    let gate = Arc::new(Mutex::new(CompanyClientGate::new(
        privileged,
        Arc::clone(&state.leases),
        Arc::clone(&state.view_source),
    )));
    let subscription = state.hub.subscribe(Subscriber {
        gate: Arc::clone(&gate),
        queue: Arc::clone(&queue),
    });
    let info = SocketInfo {
        socket_id: crate::discovery::random_uuid().unwrap_or_default(),
        privileged,
    };
    let out: Arc<dyn Outbound> = Arc::new(SocketOut {
        gate: Arc::clone(&gate),
        queue: Arc::clone(&queue),
    });
    state.ingress.socket_opened(&info, &out);
    loop {
        tokio::select! {
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Text(text))) => dispatch(&state, &info, &out, text.as_str()),
                Some(Ok(Message::Binary(bytes))) => dispatch(&state, &info, &out, &String::from_utf8_lossy(&bytes)),
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                Some(Ok(Message::Close(_))) => {
                    // Flush the queued close reply so the client sees a clean close;
                    // reading drives tungstenite's flush of that reply.
                    let _ = tokio::time::timeout(CLOSE_FLUSH, socket.recv()).await;
                    break;
                }
                Some(Err(_)) | None => break,
            },
            Some(text) = rx.recv() => {
                queue.bytes.fetch_sub(text.len(), Ordering::Relaxed);
                // A peer that stops reading blocks the send: the overflow or a deadline ends it.
                let sent = tokio::select! {
                    result = socket.send(Message::Text(text.into())) => result.is_ok(),
                    () = queue.stalled.notified() => false,
                    () = tokio::time::sleep(SEND_TIMEOUT) => false,
                };
                if !sent {
                    break;
                }
            }
            () = queue.stalled.notified() => {
                let frame = CloseFrame { code: WS_CLOSE_SLOW_READER, reason: Utf8Bytes::from_static("outbound queue full") };
                let _ = tokio::time::timeout(CLOSE_FLUSH, socket.send(Message::Close(Some(frame)))).await;
                break;
            }
        }
    }
    state.hub.unsubscribe(subscription);
    lock(&gate).dispose();
    state.ingress.socket_closed(&info.socket_id);
}

/// `@fastify/cors` with `origin: true`: any Origin is echoed; a preflight
/// needs Origin and `Access-Control-Request-Method` (strict mode).
async fn cors(request: Request, next: Next) -> Response {
    let origin = request.headers().get(header::ORIGIN).cloned();
    if request.method() == Method::OPTIONS {
        let method_asked = request
            .headers()
            .contains_key(header::ACCESS_CONTROL_REQUEST_METHOD);
        let asked_headers = request
            .headers()
            .get(header::ACCESS_CONTROL_REQUEST_HEADERS)
            .cloned();
        let mut response = if origin.is_none() || !method_asked {
            text_response(StatusCode::BAD_REQUEST, "Invalid Preflight Request")
        } else {
            let mut response = StatusCode::NO_CONTENT.into_response();
            let headers = response.headers_mut();
            headers.insert(
                header::ACCESS_CONTROL_ALLOW_METHODS,
                HeaderValue::from_static("GET,HEAD,POST"),
            );
            headers.append(
                header::VARY,
                HeaderValue::from_static("Access-Control-Request-Headers"),
            );
            if let Some(asked) = asked_headers {
                headers.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, asked);
            }
            headers.insert(header::CONTENT_LENGTH, HeaderValue::from_static("0"));
            response
        };
        allow_origin(&mut response, origin);
        return response;
    }
    let mut response = next.run(request).await;
    allow_origin(&mut response, origin);
    response
}

fn allow_origin(response: &mut Response, origin: Option<HeaderValue>) {
    if let Some(origin) = origin {
        response
            .headers_mut()
            .insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
        response
            .headers_mut()
            .append(header::VARY, HeaderValue::from_static("Origin"));
    }
}

/// Unmatched routes: the SPA (a file of `dist/webview`, else `index.html`
/// for any method, as `setNotFoundHandler`), or Fastify's 404 without it.
async fn fallback(State(state): State<St>, request: Request) -> Response {
    let Some(dir) = state.spa.clone() else {
        return route_not_found(&request);
    };
    let is_read = request.method() == Method::GET || request.method() == Method::HEAD;
    if is_read {
        let mut served = ServeDir::new(&dir).append_index_html_on_directories(true);
        // 304, 206, 416 and redirects are ServeDir's answers; only a missing file is the SPA's.
        if let Ok(response) = served.try_call(request).await
            && response.status() != StatusCode::NOT_FOUND
        {
            return with_static_cache(response.map(Body::new));
        }
    }
    match tokio::fs::read(dir.join("index.html")).await {
        Ok(page) => with_static_cache(
            (
                StatusCode::OK,
                [(header::CONTENT_TYPE, "text/html; charset=UTF-8")],
                page,
            )
                .into_response(),
        ),
        Err(_) => json_response(
            StatusCode::NOT_FOUND,
            &json!({ "message": "Not Found", "error": "Not Found", "statusCode": 404 }),
        ),
    }
}

/// `@fastify/static`'s default `Cache-Control`.
fn with_static_cache(mut response: Response) -> Response {
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=0"),
    );
    response
}

fn route_not_found(request: &Request) -> Response {
    let url = request.uri().path_and_query().map_or("/", |p| p.as_str());
    json_response(
        StatusCode::NOT_FOUND,
        &json!({ "message": format!("Route {}:{url} not found", request.method()), "error": "Not Found", "statusCode": 404 }),
    )
}
