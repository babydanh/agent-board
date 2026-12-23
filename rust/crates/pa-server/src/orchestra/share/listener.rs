//! The link's own server: the built page and a socket that only speaks.

use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Request, State};
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::http::{StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use pa_orchestra::service::Service;
use pa_orchestra::wire::{Orchestra, ServerMessage};
use serde_json::Value;
use tokio::time::Instant;
use tower_http::services::ServeDir;
use url::form_urlencoded;

use super::capped::Capped;
use super::links::{Links, Refused, Seat, Server};
use super::view::shown;
use crate::auth;
use crate::orchestra::POLICY;

/// A viewer only ever sends commands to be refused.
const MAX_FRAME_BYTES: usize = 4 * 1024;
const UPDATE_EVERY: Duration = Duration::from_millis(100);
const SEND_TIMEOUT: Duration = Duration::from_secs(10);
const PING_EVERY: Duration = Duration::from_secs(30);
/// A connection the server has written nothing to for this long is closed: it never finished its
/// request, or has no further one. A viewer hears a ping in time.
const QUIET: Duration = Duration::from_secs(45);
const _: () = assert!(QUIET.as_secs() > PING_EVERY.as_secs() + SEND_TIMEOUT.as_secs());
/// Sockets of the link at once, pages and viewers together: a proxy may open it to anyone, and
/// the app's own server shares the process's file handles.
const MAX_SOCKETS: usize = 256;
/// How often a link looks whether its conductor still exists, at most.
const LOOK_EVERY: Duration = Duration::from_millis(200);

const UNKNOWN_LINK: u16 = 4404;
const ENDED: u16 = 4410;
const FULL: u16 = 4429;

const VIEW_ONLY: &str = "Link này chỉ để xem";
const NO_PORT: &str = "Không mở được cổng cho link";

struct Gate {
    links: Arc<Links>,
    service: Arc<Service>,
    /// The user's: hidden in what a viewer sees.
    home: PathBuf,
}

/// Opens a link to `conductor`, starting the listener for the first one.
pub(super) fn open(
    links: &Arc<Links>,
    service: &Arc<Service>,
    (page, home): (&Path, &Path),
    conductor: &str,
    lasts: Duration,
) -> Result<(), String> {
    let listen = || {
        let gate = Arc::new(Gate {
            links: Arc::clone(links),
            service: Arc::clone(service),
            home: home.to_owned(),
        });
        start(gate, page).map_err(|_| NO_PORT.to_owned())
    };
    let ending = Arc::downgrade(links);
    let expire = |token: String| {
        let gone = removed(Arc::clone(service), conductor.to_owned());
        let task = tokio::spawn(async move {
            tokio::select! {
                () = tokio::time::sleep(lasts) => {}
                () = gone => {}
            }
            if let Some(links) = ending.upgrade() {
                links.end_token(&token);
            }
        });
        task.abort_handle()
    };
    links.add(conductor, lasts, listen, expire)
}

/// Returns when the conductor is no more.
async fn removed(service: Arc<Service>, conductor: String) {
    let mut changes = service.changes();
    while service.orchestra(&conductor).is_some() {
        tokio::time::sleep(LOOK_EVERY).await;
        if changes.changed().await.is_err() {
            return;
        }
    }
}

fn start(gate: Arc<Gate>, page: &Path) -> std::io::Result<Server> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let listener = tokio::net::TcpListener::from_std(listener)?;
    let router = Router::new()
        .route("/ws/orchestra", get(socket))
        .fallback_service(ServeDir::new(page))
        .layer(middleware::from_fn(headers))
        .with_state(gate);
    let task = tokio::spawn(async move {
        let sockets = Capped::new(listener, MAX_SOCKETS, QUIET);
        if let Err(error) = axum::serve(sockets, router).await {
            eprintln!("[Orchestra] the shared link stopped: {error}");
        }
    });
    Ok(Server { port, task })
}

/// The page's policy, as the app's own server sends it, and nothing kept by a proxy.
async fn headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    for (name, value) in [
        (header::CONTENT_SECURITY_POLICY, POLICY),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CACHE_CONTROL, "no-store"),
    ] {
        response
            .headers_mut()
            .insert(name, HeaderValue::from_static(value));
    }
    response
}

/// The token is the only key: the `Host` is whatever a proxy of the user's sends.
async fn socket(
    State(gate): State<Arc<Gate>>,
    headers: HeaderMap,
    uri: Uri,
    ws: WebSocketUpgrade,
) -> Response {
    let text = |name| headers.get(name).and_then(|value| value.to_str().ok());
    if !auth::is_allowed_ws_origin(text(header::ORIGIN), text(header::HOST)) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let query = uri.query().unwrap_or_default().as_bytes();
    let token = form_urlencoded::parse(query).find(|(name, _)| name == "token");
    let token = token.unwrap_or_default().1.into_owned();
    ws.max_message_size(MAX_FRAME_BYTES)
        .max_frame_size(MAX_FRAME_BYTES)
        .on_upgrade(move |socket| async move {
            // Only a socket that opened takes a seat: one lost on the way would keep it.
            match gate.links.enter(&token) {
                Ok(seat) => watch(socket, &gate, seat).await,
                Err(Refused::Unknown) => close(socket, UNKNOWN_LINK).await,
                Err(Refused::Full) => close(socket, FULL).await,
            }
        })
}

async fn close(mut socket: WebSocket, code: u16) {
    let frame = CloseFrame {
        code,
        reason: "".into(),
    };
    // Until the viewer closes too: a socket dropped with something unread resets the connection,
    // and the viewer would never see the code.
    let said = async {
        if socket.send(Message::Close(Some(frame))).await.is_ok() {
            while let Some(Ok(_)) = socket.recv().await {}
        }
    };
    let _ = tokio::time::timeout(SEND_TIMEOUT, said).await;
}

async fn send(socket: &mut WebSocket, message: &ServerMessage) -> bool {
    let Ok(text) = serde_json::to_string(message) else {
        return false;
    };
    let sent = socket.send(Message::Text(text.into()));
    matches!(tokio::time::timeout(SEND_TIMEOUT, sent).await, Ok(Ok(())))
}

/// One viewer from its snapshot to its end.
async fn watch(mut socket: WebSocket, gate: &Gate, mut seat: Seat) {
    let ended = follow(&mut socket, gate, &mut seat).await;
    gate.links.leave(&seat);
    if ended {
        // What it saw goes from its screen too.
        let id = seat.conductor.clone();
        send(&mut socket, &ServerMessage::Removed { id }).await;
        close(socket, ENDED).await;
    }
}

fn now(gate: &Gate, seat: &Seat) -> Option<Orchestra> {
    let orchestra = gate.service.orchestra(&seat.conductor)?;
    Some(shown(orchestra, &gate.home))
}

/// `true` when the link ended; `false` when the viewer is gone.
async fn follow(socket: &mut WebSocket, gate: &Gate, seat: &mut Seat) -> bool {
    let mut changes = gate.service.changes();
    let Some(mut last) = now(gate, seat) else {
        gate.links.end(&seat.conductor);
        return true;
    };
    let snapshot = ServerMessage::Snapshot {
        orchestras: vec![last.clone()],
        read_only: true,
    };
    if !send(socket, &snapshot).await {
        return false;
    }
    let mut due: Option<Instant> = None;
    // A viewer that is gone without a word is found by writing to it.
    let mut ping = tokio::time::interval(PING_EVERY);
    loop {
        tokio::select! {
            _ = seat.ended.changed() => return true,
            _ = ping.tick() => {
                let pinged = socket.send(Message::Ping(Bytes::new()));
                if !matches!(tokio::time::timeout(SEND_TIMEOUT, pinged).await, Ok(Ok(()))) {
                    return false;
                }
            }
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Text(text))) => {
                    if !refuse(socket, text.as_str()).await {
                        return false;
                    }
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => return false,
                Some(Ok(_)) => {}
            },
            rung = changes.changed(), if due.is_none() => {
                if rung.is_err() {
                    return true;
                }
                due = Some(Instant::now() + UPDATE_EVERY);
            }
            () = tokio::time::sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() => {
                due = None;
                if gate.links.overdue(seat) {
                    return true;
                }
                let Some(next) = now(gate, seat) else {
                    gate.links.end(&seat.conductor);
                    return true;
                };
                if next != last {
                    last = next.clone();
                    if !send(socket, &ServerMessage::Update { orchestra: next }).await {
                        return false;
                    }
                }
            }
        }
    }
}

/// Every command gets the same no; nothing of it is read but its id.
async fn refuse(socket: &mut WebSocket, raw: &str) -> bool {
    let frame: Value = serde_json::from_str(raw).unwrap_or_default();
    let Some(command_id) = frame["commandId"].as_str() else {
        return true;
    };
    let refused = ServerMessage::Refused {
        command_id: command_id.to_owned(),
        message: VIEW_ONLY.to_owned(),
    };
    send(socket, &refused).await
}
