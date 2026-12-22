//! The lean server of the Orchestra app: its page, one WebSocket (`/ws/orchestra`, types in
//! `core/src/orchestra.ts`) and `/api/health`, on 127.0.0.1 only. None of the Board's services runs here.
//!
//! [`serve`] is a library call for the desktop app and the command line alike: no global state, no
//! process exit; [`Running::shutdown`] ends the sockets and every Claude process.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Request, State};
use axum::http::header::{self, HeaderMap, HeaderName, HeaderValue};
use axum::http::{StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use pa_orchestra::service::{Config as ServiceConfig, Service, View};
use pa_orchestra::wire::{ClientMessage, Command, ServerMessage};
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::sync::{Semaphore, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tower_http::services::ServeDir;

use crate::auth::{self, HandshakeVerdict};
use crate::discovery::{SERVER_JSON_DIR, random_uuid};

/// Open sockets at once.
pub const MAX_SOCKETS: usize = 16;
/// Longest frame a client may send.
const MAX_FRAME_BYTES: usize = 64 * 1024;
const FILE_NAME: &str = "orchestra.json";
/// Least time between two batches of updates to one socket.
const UPDATE_EVERY: Duration = Duration::from_millis(100);
/// Longest one frame may take to reach a client that stopped reading.
const SEND_TIMEOUT: Duration = Duration::from_secs(10);
/// How long open requests get to finish after a shutdown is asked.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(3);
/// How long an idle Claude process stays, so a quick follow-up does not wait for a new start.
const IDLE: Duration = Duration::from_mins(1);
const UNKNOWN_COMMAND: &str = "Lệnh không hợp lệ";
/// No inline script; inline style attributes place the nodes of the canvas.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self'; img-src 'self' data:; font-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// What the server starts from.
#[derive(Debug, Clone)]
pub struct Config {
    /// The port on 127.0.0.1; 0 takes a free one.
    pub port: u16,
    /// The home whose `.pixel-agents/orchestra.json` is used.
    pub home: PathBuf,
    /// The built page (`dist/orchestra`).
    pub static_dir: PathBuf,
    /// The Claude Code program.
    pub claude: OsString,
    /// Arguments added to every Claude start; only the probes against a mock API use them.
    pub extra_args: Vec<String>,
    /// How long a Claude process may sit idle.
    pub idle: Duration,
}

impl Config {
    /// A free port and the `claude` on PATH.
    #[must_use]
    pub fn new(home: PathBuf, static_dir: PathBuf) -> Self {
        Self {
            port: 0,
            home,
            static_dir,
            claude: OsString::from("claude"),
            extra_args: Vec::new(),
            idle: IDLE,
        }
    }
}

/// A running server.
pub struct Running {
    /// The port it listens on.
    pub port: u16,
    /// The page's address with its token: whoever has it can run commands as the user.
    pub token_url: String,
    stop: watch::Sender<bool>,
    server: JoinHandle<io::Result<()>>,
    service: Arc<Service>,
}

struct Shared {
    token: String,
    hosts: BTreeSet<String>,
    seats: Arc<Semaphore>,
    service: Arc<Service>,
    stop: watch::Receiver<bool>,
}

/// Starts the server.
///
/// # Errors
/// The port is taken, or the saved conductors cannot be read.
pub async fn serve(config: Config) -> io::Result<Running> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, config.port)).await?;
    let port = listener.local_addr()?.port();
    let token = random_uuid()?;
    let service = Service::start(ServiceConfig {
        file: config.home.join(SERVER_JSON_DIR).join(FILE_NAME),
        claude: config.claude,
        extra_args: config.extra_args,
        idle: config.idle,
    })
    .await?;
    let (stop, stopped) = watch::channel(false);
    let shared = Arc::new(Shared {
        token: token.clone(),
        hosts: auth::privileged_hostnames("127.0.0.1", &[]),
        seats: Arc::new(Semaphore::new(MAX_SOCKETS)),
        service: Arc::clone(&service),
        stop: stopped.clone(),
    });
    let router = Router::new()
        .route("/api/health", get(health))
        .route("/ws/orchestra", get(socket_route))
        .fallback_service(ServeDir::new(config.static_dir))
        .layer(middleware::from_fn_with_state(Arc::clone(&shared), guard))
        .with_state(shared);
    let server = axum::serve(listener, router).with_graceful_shutdown(asked(stopped));
    Ok(Running {
        port,
        token_url: format!("http://127.0.0.1:{port}/?token={token}"),
        stop,
        server: tokio::spawn(server.into_future()),
        service,
    })
}

impl Running {
    /// Ends the sockets and the Claude processes, saves, and frees the port.
    pub async fn shutdown(mut self) {
        let _ = self.stop.send(true);
        self.service.shutdown().await;
        if tokio::time::timeout(SHUTDOWN_GRACE, &mut self.server)
            .await
            .is_err()
        {
            self.server.abort();
            let _ = self.server.await;
        }
    }
}

/// Resolves when the shutdown is asked, or its handle is gone.
async fn asked(mut stop: watch::Receiver<bool>) {
    let _ = stop.wait_for(|stop| *stop).await;
}

fn text<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Option<&'a str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

/// Every answer: only under a loopback name (DNS rebinding), with the page's policy.
async fn guard(State(shared): State<Arc<Shared>>, request: Request, next: Next) -> Response {
    let host = auth::normalize_hostname(text(request.headers(), &header::HOST));
    let mut response = if host.is_some_and(|name| shared.hosts.contains(&name)) {
        next.run(request).await
    } else {
        StatusCode::FORBIDDEN.into_response()
    };
    for (name, value) in [
        (header::CONTENT_SECURITY_POLICY, POLICY),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CACHE_CONTROL, "no-cache"),
    ] {
        response
            .headers_mut()
            .insert(name, HeaderValue::from_static(value));
    }
    response
}

async fn health() -> Response {
    let json = [(header::CONTENT_TYPE, "application/json")];
    (json, r#"{"status":"ok"}"#).into_response()
}

/// The token, the Origin and the seat are checked before the handshake is answered.
async fn socket_route(
    State(shared): State<Arc<Shared>>,
    headers: HeaderMap,
    uri: Uri,
    ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    let host = text(&headers, &header::HOST);
    let url = uri
        .path_and_query()
        .map(axum::http::uri::PathAndQuery::as_str);
    match auth::handshake_verdict(url, host, &shared.token, &shared.hosts) {
        HandshakeVerdict::BadToken => return StatusCode::UNAUTHORIZED.into_response(),
        HandshakeVerdict::UntrustedHost => return StatusCode::FORBIDDEN.into_response(),
        HandshakeVerdict::Privileged => {}
    }
    if !auth::is_allowed_ws_origin(text(&headers, &header::ORIGIN), host) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let ws = match ws {
        Ok(ws) => ws,
        Err(rejection) => return rejection.into_response(),
    };
    let Ok(seat) = Arc::clone(&shared.seats).try_acquire_owned() else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    ws.max_message_size(MAX_FRAME_BYTES)
        .max_frame_size(MAX_FRAME_BYTES)
        .on_upgrade(move |socket| async move {
            tokio::select! {
                () = follow(socket, &shared.service) => {}
                () = asked(shared.stop.clone()) => {}
            }
            drop(seat);
        })
}

/// One client: its commands are answered as they come, and updates go out when it is ready for
/// them, so nothing queues up for a client that reads slowly.
async fn follow(mut socket: WebSocket, service: &Arc<Service>) {
    let mut view = service.view();
    let mut changes = service.changes();
    let mut due = Some(Instant::now());
    let mut last = Instant::now();
    loop {
        let sent = tokio::select! {
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Text(text))) => {
                    let (reply, opened) = command(service, &mut view, text.as_str()).await;
                    if opened {
                        due = Some(Instant::now());
                    }
                    send(&mut socket, reply.into_iter().collect()).await
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(_)) => true,
            },
            rung = changes.changed(), if due.is_none() => {
                due = Some(last + UPDATE_EVERY);
                rung.is_ok()
            }
            () = tokio::time::sleep_until(due.unwrap_or(last)), if due.is_some() => {
                due = None;
                last = Instant::now();
                send(&mut socket, view.poll()).await
            }
        };
        if !sent {
            return;
        }
    }
}

/// Whether every message reached the client.
async fn send(socket: &mut WebSocket, messages: Vec<ServerMessage>) -> bool {
    for message in messages {
        let Ok(text) = serde_json::to_string(&message) else {
            continue;
        };
        let sent = tokio::time::timeout(SEND_TIMEOUT, socket.send(Message::Text(text.into())));
        if !matches!(sent.await, Ok(Ok(()))) {
            return false;
        }
    }
    true
}

/// Carries out one frame; the reply, and whether a log was opened. A frame without a command id
/// cannot be answered and is ignored.
async fn command(
    service: &Arc<Service>,
    view: &mut View,
    raw: &str,
) -> (Option<ServerMessage>, bool) {
    let Ok(frame) = serde_json::from_str::<Value>(raw) else {
        return (None, false);
    };
    let Some(command_id) = frame["commandId"].as_str().map(str::to_owned) else {
        return (None, false);
    };
    let Ok(ClientMessage { command, .. }) = serde_json::from_value(frame) else {
        let message = UNKNOWN_COMMAND.to_owned();
        return (
            Some(ServerMessage::Refused {
                command_id,
                message,
            }),
            false,
        );
    };
    let opens = matches!(command, Command::OpenLog { .. });
    let done = match command {
        Command::OpenLog { id, job_id } => view.open(&id, &job_id),
        Command::CloseLog { id, job_id } => {
            view.close(&id, &job_id);
            Ok(())
        }
        command => service.run(command).await,
    };
    match done {
        Ok(()) => (Some(ServerMessage::Ack { command_id }), opens),
        Err(message) => (
            Some(ServerMessage::Refused {
                command_id,
                message,
            }),
            false,
        ),
    }
}
