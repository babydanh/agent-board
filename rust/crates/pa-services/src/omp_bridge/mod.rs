//! The `ompBridge` slice: the ompBridge host (task 3.2, design §12b.4.2). One
//! [`OmpBridge`] per bridge id, which Node mints once per managed run, so it belongs to the Node
//! generation that opened it (not to a folder, not to a socket) and is disposed when that
//! generation ends. The pipe itself is `pa_os::omp_bridge`, byte-compatible with
//! `server/src/company/ompBridge.ts`.
//!
//! Node mints the endpoint and nonce and calls `ompBridge.open` (its reply is `bound`).
//! What the bridge tells its owner is sent losslessly, numbered per bridge (`n`, from 1):
//! `ompBridge.ready {id, n}`, `ompBridge.event {id, n, event}` (the event as the JSON text
//! the extension wrote) and, once disposed, `ompBridge.closed {id, n}` (the last number sent),
//! which bypasses the byte budget. "Lossless" covers a live connection only: a notification
//! sent while no connection is up waits for the same generation to reconnect, but one already
//! queued on a connection that then breaks is gone. So at every resync the stub asks
//! `ompBridge.status {id}` (`{pending, n, closed}`: calls in flight, the last number handed
//! to a connection, whether the closing frame was): a number above what it took is a delivery
//! lost with the pipe (reported as the channel lost), `closed` ends the bridge on its side. The
//! record of an ended bridge stays until its generation ends (at most [`MAX_ENDED`], oldest
//! dropped first). The count of calls in flight also goes as the droppable
//! `ompBridge.pending {id, count}`.
//! The extension's requests reach Node's handler as the reverse call
//! `ompBridge.rpc {id, request}` (the request as JSON text), answered
//! `{ok: true, result}` (JSON text), `{ok: false, code, message}` (a typed refusal) or
//! `{ok: false}`. The host's own deadline answers `omp_bridge_rpc_timeout`, a failed reverse
//! call `omp_bridge_rpc_failed`, as Node's handler would.
//!
//! Admission order (§12b.2): the synchronous part of every call (binding, validating and
//! writing a prompt, writing an abort or a question) runs in the RPC read loop; it never
//! waits on IO.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::future::Future;
use std::io::Write as _;
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use pa_os::omp_bridge::{
    BridgeConfig, BridgeError, DEFAULT_HANDSHAKE_TIMEOUT, DEFAULT_RPC_TIMEOUT, Delivery, OmpBridge,
    RpcHandler, RpcOutcome,
};
use pa_rpc::{BoxFuture, Hub, Registry, RpcError, Service};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::slices::SliceHandles;

/// The slice name: RPC prefix and `PIXEL_AGENTS_RUST_SERVICES` token.
pub const NAME: &str = "ompBridge";

/// The line that proves a contract run was served by Rust (§12b.1.6).
const ATTACHED_LINE: &str = "pa-services: ompBridge attached";
/// Slack of the reverse call over the host's own deadline, which answers first.
const RPC_MARGIN: Duration = Duration::from_secs(5);
/// Deliveries one bridge may hold before its pipe reader waits (backpressure).
const DELIVERY_BUFFER: usize = 64;
/// How often an undelivered notification checks whether its generation is back.
const RECONNECT_POLL: Duration = Duration::from_millis(50);
/// Records of ended bridges kept for `status` and to refuse late calls; past this many the
/// oldest is dropped (a stub that has not resynced by then learns nothing more of it).
const MAX_ENDED: usize = 1024;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

type Key = (u64, String);

/// One bridge Node opened, per (generation, id).
#[derive(Default)]
struct Entry {
    /// None once Node disposed it; the entry stays so a late call is refused rather than
    /// reopening the bridge.
    bridge: Option<OmpBridge>,
    /// The last delivery number handed to a connection.
    sent: u64,
    /// The closing frame was handed to a connection.
    closed: bool,
    /// Counted in `State::ended`.
    ended: bool,
}

/// Bridges by (generation, id), kept until their generation ends.
#[derive(Default)]
struct State {
    bridges: HashMap<Key, Entry>,
    /// Ended bridges (disposed or closed), oldest first.
    ended: VecDeque<Key>,
    /// Generations that ended.
    closed: BTreeSet<u64>,
}

impl State {
    /// Counts `key` as ended (once) and drops the oldest ended records past [`MAX_ENDED`];
    /// returns the bridges of dropped records for the caller to dispose outside the lock.
    fn end(&mut self, key: &Key) -> Vec<OmpBridge> {
        if let Some(entry) = self.bridges.get_mut(key).filter(|entry| !entry.ended) {
            entry.ended = true;
            self.ended.push_back(key.clone());
        }
        let mut dropped = Vec::new();
        while self.ended.len() > MAX_ENDED {
            let Some(oldest) = self.ended.pop_front() else {
                break;
            };
            dropped.extend(self.bridges.remove(&oldest).and_then(|entry| entry.bridge));
        }
        dropped
    }
}

/// The bridges Node opened.
pub struct OmpBridges {
    hub: Hub,
    state: Arc<Mutex<State>>,
}

impl OmpBridges {
    /// No bridges yet.
    #[must_use]
    pub fn new(hub: Hub) -> Self {
        Self {
            hub,
            state: Arc::default(),
        }
    }

    /// Disposes every bridge of `generation` (its Node child ended).
    pub fn close_generation(&self, generation: u64) -> BoxFuture<()> {
        let ended: Vec<OmpBridge> = {
            let mut state = lock(&self.state);
            state.closed.insert(generation);
            state.ended.retain(|(g, _)| *g != generation);
            let keys: Vec<Key> = state
                .bridges
                .keys()
                .filter(|(g, _)| *g == generation)
                .cloned()
                .collect();
            keys.iter()
                .filter_map(|key| state.bridges.remove(key).and_then(|entry| entry.bridge))
                .collect()
        };
        for bridge in ended {
            bridge.dispose();
        }
        Box::pin(async {})
    }

    /// The connected generation, unless it has closed.
    fn generation(&self) -> Result<u64, RpcError> {
        let generation = self.hub.generation().ok_or(RpcError::NotConnected)?;
        if lock(&self.state).closed.contains(&generation) {
            return Err(RpcError::NotConnected);
        }
        Ok(generation)
    }

    fn live(&self, generation: u64, id: &str) -> Result<OmpBridge, RpcError> {
        let state = lock(&self.state);
        let bridge = state
            .bridges
            .get(&(generation, id.to_owned()))
            .and_then(|entry| entry.bridge.clone());
        bridge.ok_or_else(|| {
            company(&BridgeError::new(
                "omp_bridge_disconnected",
                "the bridge is closed",
            ))
        })
    }

    /// The synchronous part of one call; the future only waits.
    fn dispatch(
        &self,
        method: &str,
        params: &Value,
    ) -> Result<BoxFuture<Result<Value, RpcError>>, RpcError> {
        let generation = self.generation()?;
        let id = text(params, "id")?;
        match method {
            "open" => {
                return self
                    .open(generation, id, params)
                    .map(|()| ready(Ok(Value::Null)));
            }
            "dispose" => {
                // Idempotent; an id never opened leaves nothing behind.
                let key = (generation, id.to_owned());
                let ended: Vec<OmpBridge> = {
                    let mut state = lock(&self.state);
                    let bridge = state
                        .bridges
                        .get_mut(&key)
                        .and_then(|entry| entry.bridge.take());
                    let dropped = state.end(&key);
                    bridge.into_iter().chain(dropped).collect()
                };
                for bridge in ended {
                    bridge.dispose();
                }
                return Ok(ready(Ok(Value::Null)));
            }
            "status" => {
                let state = lock(&self.state);
                let entry = state.bridges.get(&(generation, id.to_owned()));
                // An id this generation never opened (or whose record was dropped): nothing known.
                let status = entry.map_or_else(
                    || json!({ "pending": 0, "n": 0, "closed": false }),
                    |entry| {
                        let pending = entry.bridge.as_ref().map_or(0, OmpBridge::pending_rpcs);
                        json!({ "pending": pending, "n": entry.sent, "closed": entry.closed })
                    },
                );
                return Ok(ready(Ok(status)));
            }
            _ => {}
        }
        let bridge = self.live(generation, id)?;
        Ok(match method {
            "sendPrompt" => {
                let input = text(params, "input")?.to_owned();
                admit(async move { unit(bridge.send_prompt(&input).await) })
            }
            "abort" => admit(async move { unit(bridge.abort().await) }),
            "answerQuestion" => {
                let input = text(params, "input")?.to_owned();
                admit(async move { unit(bridge.answer_question(&input).await) })
            }
            "cancelQuestion" => {
                let input = text(params, "input")?.to_owned();
                admit(async move { unit(bridge.cancel_question(&input).await) })
            }
            "requestModelCatalog" => admit(async move {
                bridge
                    .request_model_catalog()
                    .await
                    .map(Value::String)
                    .map_err(|e| company(&e))
            }),
            "requestSessionInfo" => admit(async move {
                bridge
                    .request_session_info()
                    .await
                    .map(Value::String)
                    .map_err(|e| company(&e))
            }),
            other => return Err(RpcError::MethodNotFound(format!("{NAME}.{other}"))),
        })
    }

    /// Binds one bridge; a repeated open of the same id (a reply the pipe lost) is a no-op.
    fn open(&self, generation: u64, id: &str, params: &Value) -> Result<(), RpcError> {
        let key = (generation, id.to_owned());
        if lock(&self.state).bridges.contains_key(&key) {
            return Ok(());
        }
        let millis = |field: &str, default: Duration| {
            params[field]
                .as_u64()
                .map_or(default, Duration::from_millis)
        };
        let config = BridgeConfig {
            session_id: text(params, "sessionId")?.to_owned(),
            run_epoch: params["runEpoch"].as_u64().ok_or_else(|| {
                RpcError::InvalidParams(format!("{NAME}.open takes a numeric runEpoch"))
            })?,
            role: text(params, "role")?.to_owned(),
            endpoint: text(params, "endpoint")?.to_owned(),
            nonce: text(params, "nonce")?.to_owned(),
            rpc_timeout: millis("rpcTimeoutMs", DEFAULT_RPC_TIMEOUT),
            handshake_timeout: millis("handshakeTimeoutMs", DEFAULT_HANDSHAKE_TIMEOUT),
        };
        let handler = Arc::new(NodeRpc {
            hub: self.hub.clone(),
            generation,
            id: id.to_owned(),
            deadline: config.rpc_timeout + RPC_MARGIN,
        });
        let (tx, rx) = mpsc::channel(DELIVERY_BUFFER);
        // Node's net server reports a failed listen as the bridge being closed.
        let bridge = OmpBridge::bind(config, handler, tx).map_err(|_| {
            company(&BridgeError::new(
                "omp_bridge_disconnected",
                "the bridge is closed",
            ))
        })?;
        let entry = Entry {
            bridge: Some(bridge),
            ..Entry::default()
        };
        lock(&self.state).bridges.insert(key, entry);
        let forwarder = Forwarder {
            hub: self.hub.clone(),
            state: Arc::clone(&self.state),
            generation,
            id: id.to_owned(),
        };
        tokio::spawn(forwarder.run(rx));
        Ok(())
    }
}

impl Service for OmpBridges {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        static ATTACHED: Once = Once::new();
        ATTACHED.call_once(|| {
            // The host's stdout may be closed; the line is evidence, not a duty.
            let _ = writeln!(std::io::stdout(), "{ATTACHED_LINE}");
        });
        match self.dispatch(method, &params) {
            Ok(future) => future,
            Err(error) => ready(Err(error)),
        }
    }
}

/// Node's rpcHandler, reached as a reverse call.
struct NodeRpc {
    hub: Hub,
    generation: u64,
    id: String,
    deadline: Duration,
}

impl RpcHandler for NodeRpc {
    fn call(&self, request: String) -> pa_os::omp_bridge::BoxFuture<RpcOutcome> {
        let (hub, generation, deadline) = (self.hub.clone(), self.generation, self.deadline);
        let params = json!({ "id": self.id, "request": request });
        Box::pin(async move {
            // A request of an ended generation must never reach the next Node child.
            if hub.generation() != Some(generation) {
                return RpcOutcome::Failed;
            }
            match hub.call(&format!("{NAME}.rpc"), params, deadline).await {
                Ok(answer) => outcome(&answer),
                Err(_) => RpcOutcome::Failed,
            }
        })
    }

    fn pending(&self, count: usize) {
        if self.hub.generation() == Some(self.generation) {
            self.hub.notify(
                &format!("{NAME}.pending"),
                &json!({ "id": self.id, "count": count }),
            );
        }
    }
}

/// The stub's answer to one request.
fn outcome(answer: &Value) -> RpcOutcome {
    if answer["ok"] == Value::Bool(true) {
        return RpcOutcome::Answered(answer["result"].as_str().unwrap_or("null").to_owned());
    }
    match (answer["code"].as_str(), answer["message"].as_str()) {
        (Some(code), Some(message)) => RpcOutcome::Refused {
            code: code.to_owned(),
            message: message.to_owned(),
        },
        _ => RpcOutcome::Failed,
    }
}

/// Sends one bridge's deliveries to Node, in order, without losing one.
struct Forwarder {
    hub: Hub,
    state: Arc<Mutex<State>>,
    generation: u64,
    id: String,
}

impl Forwarder {
    async fn run(self, mut deliveries: mpsc::Receiver<Delivery>) {
        let mut n: u64 = 0;
        while let Some(delivery) = deliveries.recv().await {
            n += 1;
            let (method, params) = match delivery {
                Delivery::Ready => ("ready", json!({ "id": self.id, "n": n })),
                Delivery::Event(event) => {
                    ("event", json!({ "id": self.id, "n": n, "event": event }))
                }
            };
            if !self.send(method, &params, false).await {
                return;
            }
            // Recorded in the same poll that queued the frame: a status read by the next
            // connection (after this one detached and the client reconnected) sees it.
            self.record(|entry| entry.sent = n);
        }
        if self
            .send("closed", &json!({ "id": self.id, "n": n }), true)
            .await
        {
            self.record(|entry| entry.closed = true);
        }
    }

    /// Updates this bridge's record (gone once its generation ended); a closed bridge also
    /// counts as ended.
    fn record(&self, update: impl FnOnce(&mut Entry)) {
        let key = (self.generation, self.id.clone());
        let dropped = {
            let mut state = lock(&self.state);
            let Some(entry) = state.bridges.get_mut(&key) else {
                return;
            };
            update(entry);
            if entry.closed {
                state.end(&key)
            } else {
                Vec::new()
            }
        };
        for bridge in dropped {
            bridge.dispose();
        }
    }

    /// Sends until delivered or the generation ends; false when it ended.
    async fn send(&self, event: &str, params: &Value, close: bool) -> bool {
        let method = format!("{NAME}.{event}");
        loop {
            if lock(&self.state).closed.contains(&self.generation) {
                return false;
            }
            if self.hub.generation() == Some(self.generation) {
                let sent = if close {
                    self.hub.notify_lossless_close(&method, params)
                } else {
                    self.hub.notify_lossless(&method, params, None).await
                };
                if sent.is_ok() {
                    return true;
                }
            }
            tokio::time::sleep(RECONNECT_POLL).await;
        }
    }
}

fn unit(result: Result<(), BridgeError>) -> Result<Value, RpcError> {
    result
        .map(|()| Value::Null)
        .map_err(|error| company(&error))
}

/// A refusal as the `CompanyError` Node throws.
fn company(error: &BridgeError) -> RpcError {
    RpcError::service("CompanyError", Some(&error.code), error.message.clone())
}

fn ready(answer: Result<Value, RpcError>) -> BoxFuture<Result<Value, RpcError>> {
    Box::pin(async move { answer })
}

/// Polls `future` once now, so its synchronous part (a write to the pipe) runs in
/// admission order; the rest runs when the call's task polls it.
fn admit<F>(future: F) -> BoxFuture<Result<Value, RpcError>>
where
    F: Future<Output = Result<Value, RpcError>> + Send + 'static,
{
    let mut future: BoxFuture<Result<Value, RpcError>> = Box::pin(future);
    match future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(answer) => ready(answer),
        Poll::Pending => future,
    }
}

fn text<'a>(params: &'a Value, field: &str) -> Result<&'a str, RpcError> {
    params[field]
        .as_str()
        .ok_or_else(|| RpcError::InvalidParams(format!("{NAME} calls take {{{field}}}")))
}

/// Adds this slice's service to `registry` and disposes a generation's bridges when that
/// Node child ends.
#[must_use]
pub fn register(registry: Registry, handles: &mut SliceHandles) -> Registry {
    let service = Arc::new(OmpBridges::new(registry.hub()));
    let closing = Arc::clone(&service);
    handles.on_generation_closed(Box::new(move |generation| {
        closing.close_generation(generation)
    }));
    registry.with(NAME, service)
}

#[cfg(test)]
mod tests;
