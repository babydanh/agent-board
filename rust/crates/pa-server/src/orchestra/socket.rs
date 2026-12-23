//! The WebSocket `/ws/orchestra`: who may open it, and one client's exchange. The commands of the
//! conductors are carried out here; everything of a feature goes through [`Client`].

use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::header::{self, HeaderMap};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use pa_orchestra::service::{Service, View};
use pa_orchestra::wire::{ClientMessage, Command, ServerMessage};
use serde_json::Value;
use tokio::time::Instant;

use super::client::Client;
use super::feature::UNKNOWN_COMMAND;
use super::{Shared, asked, text};
use crate::auth::{self, HandshakeVerdict};

/// Longest frame a client may send.
const MAX_FRAME_BYTES: usize = 64 * 1024;
/// Least time between two batches of updates to one socket.
const UPDATE_EVERY: Duration = Duration::from_millis(100);
/// Longest one frame may take to reach a client that stopped reading.
const SEND_TIMEOUT: Duration = Duration::from_secs(10);

/// The token, the Origin and the seat are checked before the handshake is answered.
pub(super) async fn route(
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
                () = follow(socket, &shared) => {}
                () = asked(shared.stop.clone()) => {}
            }
            drop(seat);
        })
}

/// One client from its first frame to its last.
async fn follow(mut socket: WebSocket, shared: &Shared) {
    let mut client = Client::new(Arc::clone(&shared.features), shared.stop.clone());
    exchange(&mut socket, &shared.service, &mut client).await;
    client.leave();
}

/// Commands are answered as they come, and updates go out when the client is ready for them, so
/// nothing queues up for one that reads slowly. A feature answers through the client's short queue.
async fn exchange(socket: &mut WebSocket, service: &Arc<Service>, client: &mut Client) {
    let mut view = service.view();
    let mut changes = service.changes();
    let mut due = Some(Instant::now());
    let mut last = Instant::now();
    loop {
        let sent = tokio::select! {
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Text(text))) => {
                    let (reply, opened) = command(service, &mut view, client, text.as_str()).await;
                    if opened {
                        due = Some(Instant::now());
                    }
                    send(socket, reply.into_iter().collect()).await
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(_)) => true,
            },
            message = client.next() => send(socket, vec![message]).await,
            rung = changes.changed(), if due.is_none() => {
                due = Some(last + UPDATE_EVERY);
                rung.is_ok()
            }
            () = tokio::time::sleep_until(due.unwrap_or(last)), if due.is_some() => {
                due = None;
                last = Instant::now();
                send(socket, view.poll()).await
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
    client: &mut Client,
    raw: &str,
) -> (Option<ServerMessage>, bool) {
    let Ok(frame) = serde_json::from_str::<Value>(raw) else {
        return (None, false);
    };
    let Some(command_id) = frame["commandId"].as_str().map(str::to_owned) else {
        return (None, false);
    };
    if Client::takes(&frame) {
        return (client.handle(command_id, frame), false);
    }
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
