//! The connection side: accepting the extension, reading its frames, answering its requests.

use std::sync::{Arc, Weak};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use serde_json::{Map, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

use super::frame::{FrameFault, FrameReader};
use super::json::Obj;
use super::listener::{BoxStream, Listener};
use super::parse::{Identity, Line, deep_rpc, js_len, non_empty, rpc_request};
use super::requests::Read;
use super::{
    Conn, Delivery, Flow, Inner, MAX_PENDING_RPCS, MAX_REQUEST_ID, Orphans, Out, PROTOCOL_VERSION,
    READ_CHUNK, RpcOutcome, lock, rpc_error_frame, same_run, secrets_match, text_of, tool_owner,
};

/// Accepts connections until the bridge is disposed (which aborts this task).
pub(super) async fn accept_loop(inner: Weak<Inner>, mut listener: Listener) {
    loop {
        let accepted = listener.accept().await;
        let Some(inner) = inner.upgrade() else {
            return;
        };
        match accepted {
            Ok(stream) => inner.accept(stream).await,
            // A client that vanished between connect and accept costs nothing; a short pause
            // keeps a failing endpoint from spinning.
            Err(_) => tokio::time::sleep(Duration::from_millis(10)).await,
        }
    }
}

/// Fires the handshake deadline (aborted once the extension authenticates).
pub(super) async fn handshake_timer(inner: Weak<Inner>, deadline: Duration) {
    tokio::time::sleep(deadline).await;
    let Some(inner) = inner.upgrade() else {
        return;
    };
    inner.report_key("handshake_timeout").await;
    inner.dispose();
}

/// Writes the frames of one connection in order; acks report whether each write drained.
async fn write_loop(
    mut writer: tokio::io::WriteHalf<BoxStream>,
    mut out: mpsc::UnboundedReceiver<Out>,
) {
    while let Some(item) = out.recv().await {
        match item {
            Out::Frame(text, ack) => {
                let written =
                    writer.write_all(text.as_bytes()).await.is_ok() && writer.flush().await.is_ok();
                if let Some(ack) = ack {
                    let _ = ack.send(written);
                }
                if !written {
                    return;
                }
            }
            Out::Close => break,
        }
    }
    let _ = writer.shutdown().await;
}

impl Inner {
    async fn accept(self: &Arc<Self>, stream: BoxStream) {
        let duplicate = {
            let mut state = lock(&self.state);
            if state.disposed {
                return;
            }
            if state.conn.is_some() {
                true
            } else {
                state.next_conn += 1;
                let id = state.next_conn;
                let (reader, writer) = tokio::io::split(stream);
                let (out, rx) = mpsc::unbounded_channel();
                tokio::spawn(write_loop(writer, rx));
                let task = tokio::spawn(read_loop(Arc::downgrade(self), id, reader));
                state.conn = Some(Conn {
                    id,
                    out,
                    reader: task.abort_handle(),
                });
                return;
            }
        };
        // A second connection cannot be the extension this run launched.
        if duplicate {
            self.report_key("duplicate_client").await;
        }
    }

    /// The connection went away (Node's drop): everything waiting on it is released.
    pub(super) async fn drop_conn(&self, conn_id: u64) {
        let orphans = {
            let mut state = lock(&self.state);
            if state.disposed || state.conn.as_ref().map(|c| c.id) != Some(conn_id) {
                return;
            }
            state.conn = None;
            state.authenticated = false;
            let orphans = Orphans::take(&mut state);
            self.set_pending(&state);
            orphans
        };
        orphans.fail();
        self.report_key("disconnected").await;
    }

    async fn receive_line(self: &Arc<Self>, conn_id: u64, text: &str) -> Flow {
        let Some(line) = Line::parse(text) else {
            self.receive_unparsed(text).await;
            return Flow::Continue;
        };
        let Some(frame) = line.value.as_object() else {
            self.report_key("malformed_frame").await;
            return Flow::Continue;
        };
        let version_ok = super::parse::same_number(frame.get("v"), PROTOCOL_VERSION);
        let Some(kind) = non_empty(frame.get("t")).filter(|_| version_ok) else {
            self.report_key("malformed_frame").await;
            return Flow::Continue;
        };
        if kind == "hello" {
            return self.receive_hello(conn_id, frame).await;
        }
        if !lock(&self.state).authenticated {
            self.report_key("unauthenticated").await;
            return Flow::Continue;
        }
        match kind {
            "rpc" => self.receive_rpc(frame, &line).await,
            "abort_result" => self.receive_abort_result(frame).await,
            "prompt_result" => self.receive_prompt_result(frame).await,
            "models_result" => self.receive_read_result(Read::Catalog, frame).await,
            "info_result" => self.receive_read_result(Read::Info, frame).await,
            "event" => self.receive_event(frame, &line).await,
            _ => self.report_key("unknown_frame").await,
        }
        Flow::Continue
    }

    /// A line `serde_json` refused. An authenticated `rpc` nested past its depth limit is one Node
    /// would serve, so it is answered with the host's failure code instead of leaving the extension
    /// waiting for its own timeout (Decision: the limit stays, a deeper parse could overflow the
    /// stack); anything else is malformed, as in Node.
    async fn receive_unparsed(&self, text: &str) {
        let rpc = deep_rpc(text).filter(|rpc| {
            super::parse::same_number(rpc.frame.get("v"), PROTOCOL_VERSION)
                && same_run(&rpc.params, &self.config)
        });
        let id = rpc
            .as_ref()
            .and_then(|rpc| non_empty(rpc.frame.get("id")))
            .filter(|id| js_len(id) <= MAX_REQUEST_ID);
        let key = id.map(|id| {
            let state = lock(&self.state);
            match (state.authenticated, state.pending.contains_key(id)) {
                (false, _) => None,
                (true, true) => Some("duplicate_request_id"),
                (true, false) => Some("rpc_failed"),
            }
        });
        match (id, key.flatten()) {
            (Some(id), Some(key)) => self.answer_error(id, key),
            _ => self.report_key("malformed_frame").await,
        }
    }

    async fn receive_hello(&self, conn_id: u64, frame: &Map<String, Value>) -> Flow {
        let first_ready = {
            let mut state = lock(&self.state);
            let accepted = !state.authenticated
                && same_run(frame, &self.config)
                && secrets_match(&self.config.nonce, frame.get("nonce"));
            if accepted {
                state.authenticated = true;
                if let Some(timer) = state.handshake.take() {
                    timer.abort();
                }
                let ack = Obj::new()
                    .num("v", PROTOCOL_VERSION)
                    .str("t", "ack")
                    .str("sessionId", &self.config.session_id)
                    .num("runEpoch", self.config.run_epoch)
                    .frame();
                state.write(ack, None);
                Some(!std::mem::replace(&mut state.ready_sent, true))
            } else {
                None
            }
        };
        match first_ready {
            Some(true) => self.deliver(Delivery::Ready).await,
            Some(false) => {}
            None => {
                self.report_key("bad_handshake").await;
                self.drop_conn(conn_id).await;
                return Flow::Close;
            }
        }
        Flow::Continue
    }

    async fn receive_event(&self, frame: &Map<String, Value>, line: &Line<'_>) {
        let event = frame.get("event").and_then(Value::as_object);
        if event.and_then(|event| non_empty(event.get("k"))).is_none() {
            self.report_key("malformed_frame").await;
            return;
        }
        if let Some(raw) = line.fields().get("event") {
            self.deliver(Delivery::Event((*raw).to_owned())).await;
        }
    }

    async fn receive_rpc(self: &Arc<Self>, frame: &Map<String, Value>, line: &Line<'_>) {
        let id = non_empty(frame.get("id")).filter(|id| js_len(id) <= MAX_REQUEST_ID);
        let (Some(id), Some(params)) = (id, frame.get("params").and_then(Value::as_object)) else {
            self.report_key("malformed_frame").await;
            return;
        };
        if !same_run(params, &self.config) {
            self.report_key("stale_run_identity").await;
            return;
        }
        let refusal = {
            let state = lock(&self.state);
            if state.pending.contains_key(id) {
                Some("duplicate_request_id")
            } else if state.pending.len() >= MAX_PENDING_RPCS {
                Some("too_many_pending")
            } else {
                None
            }
        };
        if let Some(key) = refusal {
            self.answer_error(id, key);
            return;
        }
        let identity = Identity {
            session_id: &self.config.session_id,
            run_epoch: self.config.run_epoch,
            id,
        };
        let raw = line.fields_of("params");
        let Some(request) = rpc_request(&identity, frame.get("method"), params, &raw) else {
            self.report_key("malformed_frame").await;
            return;
        };
        if let Some((role, tool)) = &request.company_tool {
            // The peer is not the authority: the claimed role must be this run's role, and the
            // tool must belong to that role.
            let refusal = match tool_owner(tool) {
                _ if *role != self.config.role => Some("role_mismatch"),
                None => Some("unknown_tool"),
                Some(owner) if owner != "*" && owner != self.config.role => {
                    Some("tool_role_forbidden")
                }
                Some(_) => None,
            };
            if let Some(key) = refusal {
                self.answer_error(id, key);
                return;
            }
        }
        self.dispatch(id, request.json);
    }

    /// Starts one correlated call with its own deadline.
    fn dispatch(self: &Arc<Self>, id: &str, request: String) {
        // The slot is taken before the handler runs, so a fast answer always finds it; the
        // handler itself runs outside the lock.
        let token = {
            let mut state = lock(&self.state);
            let token = state.token();
            state.pending.insert(id.to_owned(), (token, None));
            self.set_pending(&state);
            token
        };
        // The handler's first step (handing the request on) runs now, so requests reach the
        // owner in frame order, as Node calls its handler synchronously per frame.
        let mut call = self.rpc.call(request);
        if let Poll::Ready(outcome) = call.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            self.settle_call(id, token, answer_frame(id, Some(outcome)));
            return;
        }
        let task = tokio::spawn(run_call(Arc::downgrade(self), id.to_owned(), token, call));
        let mut state = lock(&self.state);
        match state.pending.get_mut(id) {
            Some(entry) if entry.0 == token => entry.1 = Some(task.abort_handle()),
            _ => task.abort(),
        }
    }

    fn answer_error(&self, id: &str, key: &str) {
        let frame = rpc_error_frame(id, &format!("omp_bridge_{key}"), text_of(key));
        lock(&self.state).write(frame, None);
    }

    /// Settles one call if it is still pending under this token.
    fn settle_call(&self, id: &str, token: u64, frame: String) {
        let mut state = lock(&self.state);
        if state.pending.get(id).map(|(t, _)| *t) != Some(token) {
            return;
        }
        state.pending.remove(id);
        self.set_pending(&state);
        state.write(frame, None);
    }
}

async fn run_call(inner: Weak<Inner>, id: String, token: u64, call: super::BoxFuture<RpcOutcome>) {
    let deadline = match inner.upgrade() {
        Some(inner) => inner.config.rpc_timeout,
        None => return,
    };
    let outcome = tokio::time::timeout(deadline, call).await.ok();
    if let Some(inner) = inner.upgrade() {
        inner.settle_call(&id, token, answer_frame(&id, outcome));
    }
}

/// The `rpc_result` frame of one call; None is the host's deadline passing.
fn answer_frame(id: &str, outcome: Option<RpcOutcome>) -> String {
    match outcome {
        None => rpc_error_frame(id, "omp_bridge_rpc_timeout", text_of("rpc_timeout")),
        Some(RpcOutcome::Answered(result)) => Obj::new()
            .num("v", PROTOCOL_VERSION)
            .str("t", "rpc_result")
            .str("id", id)
            .bool("ok", true)
            .raw("result", &result)
            .frame(),
        Some(RpcOutcome::Refused { code, message }) => rpc_error_frame(id, &code, &message),
        Some(RpcOutcome::Failed) => {
            rpc_error_frame(id, "omp_bridge_rpc_failed", text_of("rpc_failed"))
        }
    }
}

/// Reads one connection's frames until it closes, the handshake fails or the bridge is disposed.
async fn read_loop(inner: Weak<Inner>, conn_id: u64, mut reader: tokio::io::ReadHalf<BoxStream>) {
    let mut frames = FrameReader::default();
    let mut buffer = vec![0_u8; READ_CHUNK];
    loop {
        let read = reader.read(&mut buffer).await;
        let Some(inner) = inner.upgrade() else {
            return;
        };
        let count = match read {
            Ok(0) | Err(_) => {
                inner.drop_conn(conn_id).await;
                return;
            }
            Ok(count) => count,
        };
        for item in frames.push(&buffer[..count]) {
            let flow = match item {
                Ok(text) => inner.receive_line(conn_id, &text).await,
                Err(FrameFault::TooLarge) => {
                    inner.report_key("frame_too_large").await;
                    Flow::Continue
                }
            };
            if flow == Flow::Close {
                return;
            }
        }
    }
}
