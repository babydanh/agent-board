//! The projects RPC service (task 3.6, design §12b.2, §12b.4.7): what Node's stub
//! (`server/src/rust/projects.ts`) calls, and the reverse calls this side makes.
//!
//! F: `projects.handle {callId, socketId, msg, replica?}` is admitted at once (`{}`); the
//! request runs in its own task and each reply goes back as the lossless
//! `projects.reply {callId, index, message, final: false}`, then one
//! `{callId, index, final: true}` without a message when the request has answered everything.
//! Frames are kept until then and a while after; `projects.status {calls: [{callId, from}]}`
//! reads them again, paged, after a pipe drop. A call id runs once per generation.
//!
//! C: `prepareWorktree` and `refreshSettings` (sent again under the same call id after a pipe
//! drop: a running one is joined, a finished one answers its result again), `warm` and
//! `sessionNodes`. Every call may carry the reverse replica; it is applied before the request
//! starts, in the order Node sent the calls. `$nodeReplica` carries it alone (attach, resync).
//!
//! B: `openChat`, `reopenBoardChat`, `sendBoardPrompt`, `folderSettings`, `applySettings`,
//! with a key of their own; a pipe drop leaves the outcome unknown, so the call waits for the
//! next `$nodeReplica` of its generation and is sent again under the same key.
//!
//! Scope: the engine and the replica are one per host process; requests, cached C answers and
//! reverse-call waits belong to the Node generation that made them, and its close ends them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use pa_rpc::{BoxFuture, Hub, RpcError, Service};
use serde::Serialize;
use serde_json::value::{RawValue, to_raw_value};
use serde_json::{Value, json};
use tokio::sync::watch;
use tokio::task::AbortHandle;

use super::NAME;
use super::engine::ProjectsEngine;
use super::error::ProjectError;
use super::ports::{FolderSettings, NodePorts, NodeReplica, ReopenedChat, ReplySink};
use super::tree::Fut;
use crate::slices::ReplicaCell;

/// Finished requests whose replies are still readable through `projects.status`.
const FINISHED_KEPT: usize = 256;
/// The bytes of those replies (a tree of a big workspace is a few MB).
const FINISHED_BYTES: usize = 32 * 1024 * 1024;
const CALL_ID_MAX: usize = 64;
/// The replies one `projects.status` answer carries: well under the pipe's 16 MiB frame cap.
const STATUS_PAGE_BYTES: usize = 4 * 1024 * 1024;
/// How long a finished C call answers its result again to a resend.
const ANSWER_TTL: Duration = Duration::from_mins(10);
const ANSWERS_KEPT: usize = 256;
/// Reverse calls that may open or resume a session (a pipe drop ends a send before this).
const SESSION_CALL: Duration = Duration::from_mins(15);
/// Reverse calls Node answers at once.
const QUICK_CALL: Duration = Duration::from_secs(60);

/// Set when the first call arrives: the marker the contract tests look for is printed once.
static ATTACHED: AtomicBool = AtomicBool::new(false);

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn invalid(what: &str) -> RpcError {
    RpcError::InvalidParams(format!("{NAME}: {what}"))
}

fn ready(answer: Result<Value, RpcError>) -> BoxFuture<Result<Value, RpcError>> {
    Box::pin(async move { answer })
}

/// A projects failure as Node's stub rehydrates it (a `LibraryUserError` keeps its class).
fn rpc_error(error: &ProjectError) -> RpcError {
    match error.user_message() {
        Some(message) => RpcError::service("LibraryUserError", None, message.to_owned()),
        None => RpcError::service("Error", None, error.to_string()),
    }
}

/// A reverse call's failure as the engine sees it.
fn project_error(error: &RpcError) -> ProjectError {
    match error {
        RpcError::Service { class, message, .. } if class == "LibraryUserError" => {
            ProjectError::user(message)
        }
        other => ProjectError::plain(&other.to_string()),
    }
}

/// One admitted `projects.handle` request.
struct Record {
    socket: String,
    /// As text: a tree of small values takes many times the room `bytes` counts.
    frames: Vec<Arc<RawValue>>,
    bytes: usize,
    done: bool,
    tasks: Vec<AbortHandle>,
}

/// A C call kept by its call id: running (`None`) or answered.
struct Answer {
    result: watch::Receiver<Option<Result<Value, RpcError>>>,
    settled_at: Option<Instant>,
    task: AbortHandle,
}

#[derive(Default)]
struct Requests {
    by_call: HashMap<(u64, String), Record>,
    finished: VecDeque<(u64, String)>,
    answers: HashMap<(u64, String), Answer>,
    /// Tasks of plain C calls (`warm`, `sessionNodes`), aborted with their generation.
    plain: Vec<(u64, AbortHandle)>,
    closed: HashSet<u64>,
}

impl Requests {
    /// Forgets the oldest finished requests past the count or the byte cap (the newest stays).
    fn trim_finished(&mut self) {
        let size = |requests: &Self, key: &(u64, String)| {
            requests.by_call.get(key).map_or(0, |record| record.bytes)
        };
        let mut bytes: usize = self.finished.iter().map(|key| size(self, key)).sum();
        while self.finished.len() > FINISHED_KEPT
            || (bytes > FINISHED_BYTES && self.finished.len() > 1)
        {
            let Some(old) = self.finished.pop_front() else {
                break;
            };
            bytes -= size(self, &old);
            self.by_call.remove(&old);
        }
    }

    /// Settled answers past their time or the count go; a running one is never let go.
    fn trim_answers(&mut self) {
        let now = Instant::now();
        let mut settled: Vec<((u64, String), Instant)> = self
            .answers
            .iter()
            .filter_map(|(key, answer)| answer.settled_at.map(|at| (key.clone(), at)))
            .collect();
        settled.sort_by_key(|(_, at)| *at);
        let mut over = self.answers.len().saturating_sub(ANSWERS_KEPT);
        for (key, at) in settled {
            if now.duration_since(at) > ANSWER_TTL || over > 0 {
                self.answers.remove(&key);
                over = over.saturating_sub(1);
            }
        }
    }
}

/// Host-wide state of the slice.
pub(crate) struct Shared {
    hub: Hub,
    engine: ProjectsEngine,
    replica: ReplicaCell<NodeReplica>,
    requests: Mutex<Requests>,
    /// Bumped at each `$nodeReplica` (Node's resync) and generation close: reverse calls whose
    /// outcome a dropped pipe left unknown wait on it to be sent again.
    resumed: watch::Sender<u64>,
    next_key: AtomicU64,
}

impl Shared {
    fn closed(&self, generation: u64) -> bool {
        lock(&self.requests).closed.contains(&generation)
    }

    /// Applies the replica a call carried (`{version, ...body}`), in the order calls are read.
    fn apply_replica(&self, generation: u64, replica: Option<&Value>) -> Result<(), RpcError> {
        let Some(replica) = replica.filter(|value| !value.is_null()) else {
            return Ok(());
        };
        let version = replica
            .get("version")
            .and_then(Value::as_u64)
            .ok_or_else(|| invalid("replica version"))?;
        let body: NodeReplica = serde_json::from_value(replica.clone())
            .map_err(|error| invalid(&format!("replica: {error}")))?;
        self.replica.apply(generation, version, body);
        Ok(())
    }

    /// Ends a generation: its requests and C calls stop, its reverse calls give up.
    pub(crate) fn close_generation(&self, generation: u64) {
        let tasks: Vec<AbortHandle> = {
            let mut requests = lock(&self.requests);
            requests.closed.insert(generation);
            let mine = |key: &(u64, String)| key.0 == generation;
            let keys: Vec<(u64, String)> = requests
                .by_call
                .keys()
                .filter(|k| mine(k))
                .cloned()
                .collect();
            let mut tasks: Vec<AbortHandle> = keys
                .iter()
                .filter_map(|key| requests.by_call.remove(key))
                .flat_map(|record| record.tasks)
                .collect();
            requests.finished.retain(|key| key.0 != generation);
            let answered: Vec<(u64, String)> = requests
                .answers
                .keys()
                .filter(|k| mine(k))
                .cloned()
                .collect();
            for key in answered {
                if let Some(answer) = requests.answers.remove(&key) {
                    tasks.push(answer.task);
                }
            }
            let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut requests.plain)
                .into_iter()
                .partition(|(owner, _)| *owner == generation);
            requests.plain = kept;
            tasks.extend(gone.into_iter().map(|(_, task)| task));
            tasks
        };
        for task in tasks {
            task.abort();
        }
        self.resumed.send_modify(|n| *n += 1);
    }
}

/// One request's replies: kept, then sent in order by its own writer task.
struct Out {
    shared: Arc<Shared>,
    key: (u64, String),
    sender: tokio::sync::mpsc::UnboundedSender<Arc<RawValue>>,
}

/// One `projects.reply`; the last one carries no message.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Frame<'a> {
    call_id: &'a str,
    index: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<&'a Value>,
    #[serde(rename = "final")]
    last: bool,
}

impl Out {
    fn push(&self, message: Option<&Value>) {
        let frame = {
            let mut requests = lock(&self.shared.requests);
            let Some(record) = requests
                .by_call
                .get_mut(&self.key)
                .filter(|record| !record.done)
            else {
                return;
            };
            let last = message.is_none();
            let frame = Frame {
                call_id: &self.key.1,
                index: record.frames.len(),
                message,
                last,
            };
            let Ok(frame) = to_raw_value(&frame) else {
                return;
            };
            let frame: Arc<RawValue> = frame.into();
            record.bytes += frame.get().len();
            record.frames.push(Arc::clone(&frame));
            if last {
                record.done = true;
                record.tasks.clear();
                requests.finished.push_back(self.key.clone());
                requests.trim_finished();
            }
            frame
        };
        let _ = self.sender.send(frame);
    }

    /// The request answered everything.
    fn finish(&self) {
        self.push(None);
    }
}

impl ReplySink for Out {
    fn send(&self, message: Value) {
        self.push(Some(&message));
    }
}

/// The reverse calls of one generation (`NodePorts` over the pipe).
struct Ports {
    shared: Arc<Shared>,
    generation: u64,
}

impl Ports {
    fn connected(&self) -> bool {
        self.shared.hub.generation() == Some(self.generation)
    }

    /// A changing reverse call: a key of its own, sent again after a pipe drop until answered,
    /// its replica applied before the result is returned.
    async fn call_keyed(
        &self,
        method: &str,
        mut params: Value,
        timeout: Duration,
    ) -> Result<Value, ProjectError> {
        let n = self.shared.next_key.fetch_add(1, Ordering::SeqCst) + 1;
        params["key"] = json!(format!("{method}-{}-{n}", self.generation));
        self.call_again(method, params, timeout).await
    }

    async fn call_again(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, ProjectError> {
        let method = format!("{NAME}.{method}");
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let mut resumed = self.shared.resumed.subscribe();
            if self.shared.closed(self.generation) {
                return Err(ProjectError::plain(
                    "projects: the board that asked has closed",
                ));
            }
            if self.connected() {
                let left = deadline.saturating_duration_since(tokio::time::Instant::now());
                if left.is_zero() {
                    return Err(project_error(&RpcError::Timeout(timeout)));
                }
                match self.shared.hub.call(&method, params.clone(), left).await {
                    // Lost with the pipe: Node may have run it; the resync sends it again.
                    Err(RpcError::Disconnected | RpcError::NotConnected) => {}
                    Err(error) => return Err(project_error(&error)),
                    Ok(answer) => return self.answered(&method, answer),
                }
            }
            tokio::select! {
                _ = resumed.changed() => {}
                () = tokio::time::sleep_until(deadline) => {
                    return Err(project_error(&RpcError::Timeout(timeout)));
                }
            }
        }
    }

    /// `{result, replica}`: the replica is applied first, so a read after this sees the change.
    fn answered(&self, method: &str, mut answer: Value) -> Result<Value, ProjectError> {
        let Some(object) = answer.as_object_mut() else {
            return Ok(answer);
        };
        if !object.contains_key("result") {
            return Ok(answer);
        }
        let result = object.remove("result").unwrap_or(Value::Null);
        self.shared
            .apply_replica(self.generation, object.get("replica"))
            .map_err(|error| ProjectError::plain(&format!("{method}: {error}")))?;
        Ok(result)
    }
}

impl NodePorts for Ports {
    fn replica(&self) -> Arc<NodeReplica> {
        self.shared.replica.get().unwrap_or_default()
    }

    fn open_chat<'a>(
        &'a self,
        folder: &'a str,
        cwd: &'a str,
        prompt: &'a str,
    ) -> Fut<'a, Result<String, ProjectError>> {
        Box::pin(async move {
            let params = json!({ "folder": folder, "cwd": cwd, "prompt": prompt });
            let result = self.call_keyed("openChat", params, SESSION_CALL).await?;
            result
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| ProjectError::plain("projects.openChat answered no session id"))
        })
    }

    fn reopen_board_chat<'a>(
        &'a self,
        native_session_id: &'a str,
        cwd: &'a str,
        prompt: &'a str,
    ) -> Fut<'a, Result<Option<ReopenedChat>, ProjectError>> {
        Box::pin(async move {
            let params =
                json!({ "nativeSessionId": native_session_id, "cwd": cwd, "prompt": prompt });
            let result = self
                .call_keyed("reopenBoardChat", params, SESSION_CALL)
                .await?;
            if result.is_null() {
                return Ok(None);
            }
            serde_json::from_value(result)
                .map(Some)
                .map_err(|error| ProjectError::plain(&format!("projects.reopenBoardChat: {error}")))
        })
    }

    fn send_board_prompt<'a>(
        &'a self,
        session_id: &'a str,
        text: &'a str,
    ) -> Fut<'a, Result<(), ProjectError>> {
        Box::pin(async move {
            let params = json!({ "sessionId": session_id, "text": text });
            self.call_keyed("sendBoardPrompt", params, SESSION_CALL)
                .await
                .map(|_| ())
        })
    }

    fn folder_settings(&self) -> Fut<'_, Result<Vec<FolderSettings>, ProjectError>> {
        Box::pin(async move {
            let result = self
                .call_again("folderSettings", json!({}), QUICK_CALL)
                .await?;
            serde_json::from_value(result)
                .map_err(|error| ProjectError::plain(&format!("projects.folderSettings: {error}")))
        })
    }

    fn apply_settings<'a>(
        &'a self,
        folder: &'a str,
        settings: &'a Value,
    ) -> Fut<'a, Result<(), ProjectError>> {
        Box::pin(async move {
            let params = json!({ "folder": folder, "settings": settings });
            self.call_keyed("applySettings", params, QUICK_CALL)
                .await
                .map(|_| ())
        })
    }
}

/// The `projects` service.
pub struct Projects {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for Projects {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Projects").finish_non_exhaustive()
    }
}

impl Projects {
    pub(crate) fn new(hub: Hub, engine: ProjectsEngine) -> Self {
        Self {
            shared: Arc::new(Shared {
                hub,
                engine,
                replica: ReplicaCell::default(),
                requests: Mutex::new(Requests::default()),
                resumed: watch::Sender::new(0),
                next_key: AtomicU64::new(0),
            }),
        }
    }

    pub(crate) fn shared(&self) -> Arc<Shared> {
        Arc::clone(&self.shared)
    }

    fn ports(&self, generation: u64) -> Ports {
        Ports {
            shared: Arc::clone(&self.shared),
            generation,
        }
    }

    /// `projects.handle`: admits the request and runs it beside the connection.
    fn handle(&self, generation: u64, params: &Value) -> Result<Value, RpcError> {
        let call = params
            .get("callId")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty() && id.len() <= CALL_ID_MAX)
            .ok_or_else(|| invalid("callId"))?;
        let socket = params
            .get("socketId")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("socketId"))?;
        let msg = params
            .get("msg")
            .filter(|msg| msg.is_object())
            .ok_or_else(|| invalid("msg"))?
            .clone();
        let key = (generation, call.to_owned());
        let mut requests = lock(&self.shared.requests);
        // Checked again under the lock that writes: a close may have run since `call` looked.
        if requests.closed.contains(&generation) {
            return Err(RpcError::NotConnected);
        }
        // A request sent again after a pipe drop runs once.
        if requests.by_call.contains_key(&key) {
            return Ok(json!({}));
        }
        let (sender, mut frames) = tokio::sync::mpsc::unbounded_channel::<Arc<RawValue>>();
        let hub = self.shared.hub.clone();
        let writer = tokio::spawn(async move {
            while let Some(frame) = frames.recv().await {
                if hub.generation() == Some(generation) {
                    // Lost with the pipe: the stub reads it again through `projects.status`.
                    let _ = hub.notify_lossless("projects.reply", &*frame, None).await;
                }
            }
        });
        let out = Out {
            shared: Arc::clone(&self.shared),
            key: key.clone(),
            sender,
        };
        let ports = self.ports(generation);
        let work = tokio::spawn(async move {
            ports.shared.engine.handle(&ports, msg, &out).await;
            out.finish();
        });
        requests.by_call.insert(
            key,
            Record {
                socket: socket.to_owned(),
                frames: Vec::new(),
                bytes: 0,
                done: false,
                tasks: vec![work.abort_handle(), writer.abort_handle()],
            },
        );
        Ok(json!({}))
    }

    /// `projects.status {calls: [{callId, from}]}`: what each request answered from index `from`
    /// on, at most `STATUS_PAGE_BYTES` per answer (at least one frame); `more` asks for the rest.
    fn status(&self, generation: u64, params: &Value) -> Value {
        let requests = lock(&self.shared.requests);
        let mut budget = STATUS_PAGE_BYTES;
        let mut paged = false;
        let calls: Vec<Value> = params
            .get("calls")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let call = entry.get("callId").and_then(Value::as_str)?;
                let from = entry
                    .get("from")
                    .and_then(Value::as_u64)
                    .and_then(|from| usize::try_from(from).ok())
                    .unwrap_or(0);
                Some((call, from))
            })
            .map(|(call, from)| {
                let Some(record) = requests.by_call.get(&(generation, call.to_owned())) else {
                    return json!({ "callId": call, "state": "unknown" });
                };
                let mut replies = Vec::new();
                for frame in record.frames.iter().skip(from) {
                    let size = frame.get().len();
                    if size > budget && paged {
                        break;
                    }
                    budget = budget.saturating_sub(size);
                    paged = true;
                    replies.push(&**frame);
                }
                let more = from + replies.len() < record.frames.len();
                let state = if record.done { "done" } else { "running" };
                json!({ "callId": call, "state": state, "replies": replies, "more": more })
            })
            .collect();
        json!({ "calls": calls })
    }

    /// `projects.socketClosed {socketId}`: the socket's finished requests are forgotten; running
    /// ones go on (Node lets them end) and their replies are dropped by the stub.
    fn socket_closed(&self, generation: u64, params: &Value) {
        let Some(socket) = params.get("socketId").and_then(Value::as_str) else {
            return;
        };
        let mut requests = lock(&self.shared.requests);
        requests.by_call.retain(|(owner, _), record| {
            *owner != generation || record.socket != socket || !record.done
        });
        let Requests {
            by_call, finished, ..
        } = &mut *requests;
        finished.retain(|key| by_call.contains_key(key));
    }

    /// A C call sent again under its call id after a pipe drop: a running one is joined, an
    /// answered one answers again; the body runs once, in its own task.
    fn once(
        &self,
        generation: u64,
        method: &str,
        params: &Value,
    ) -> Result<BoxFuture<Result<Value, RpcError>>, RpcError> {
        let call = params
            .get("callId")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty() && id.len() <= CALL_ID_MAX)
            .ok_or_else(|| invalid("callId"))?;
        let key = (generation, call.to_owned());
        let mut requests = lock(&self.shared.requests);
        if requests.closed.contains(&generation) {
            return Err(RpcError::NotConnected);
        }
        let receiver = if let Some(known) = requests.answers.get(&key) {
            known.result.clone()
        } else {
            let (sender, receiver) = watch::channel(None);
            let ports = self.ports(generation);
            let shared = Arc::clone(&self.shared);
            let (method, params, settle_key) = (method.to_owned(), params.clone(), key.clone());
            let task = tokio::spawn(async move {
                let result = run_c_call(&ports, &method, &params).await;
                let _ = sender.send(Some(result));
                let mut requests = lock(&shared.requests);
                if let Some(answer) = requests.answers.get_mut(&settle_key) {
                    answer.settled_at = Some(Instant::now());
                }
                requests.trim_answers();
            });
            requests.answers.insert(
                key,
                Answer {
                    result: receiver.clone(),
                    settled_at: None,
                    task: task.abort_handle(),
                },
            );
            receiver
        };
        Ok(Box::pin(answer_of(receiver)))
    }

    /// A plain C call: its body runs in its own task (never inside the RPC future).
    fn plain(&self, generation: u64, method: &str) -> BoxFuture<Result<Value, RpcError>> {
        let ports = self.ports(generation);
        let method = method.to_owned();
        let task = tokio::spawn(async move { run_c_call(&ports, &method, &Value::Null).await });
        {
            let mut requests = lock(&self.shared.requests);
            requests.plain.retain(|(_, task)| !task.is_finished());
            requests.plain.push((generation, task.abort_handle()));
        }
        Box::pin(async move { task.await.unwrap_or(Err(RpcError::Disconnected)) })
    }

    fn route(
        &self,
        generation: u64,
        method: &str,
        params: &Value,
    ) -> BoxFuture<Result<Value, RpcError>> {
        match method {
            "handle" => ready(self.handle(generation, params)),
            "status" => ready(Ok(self.status(generation, params))),
            "socketClosed" => {
                self.socket_closed(generation, params);
                ready(Ok(Value::Null))
            }
            "$nodeReplica" => {
                // Node's resync: reverse calls the pipe drop left unknown are sent again.
                self.shared.resumed.send_modify(|n| *n += 1);
                ready(Ok(Value::Null))
            }
            "prepareWorktree" | "refreshSettings" => match self.once(generation, method, params) {
                Ok(answer) => answer,
                Err(error) => ready(Err(error)),
            },
            "warm" | "sessionNodes" => self.plain(generation, method),
            other => ready(Err(RpcError::MethodNotFound(format!("{NAME}.{other}")))),
        }
    }
}

async fn answer_of(
    mut receiver: watch::Receiver<Option<Result<Value, RpcError>>>,
) -> Result<Value, RpcError> {
    match receiver.wait_for(Option::is_some).await {
        Ok(answer) => answer.clone().unwrap_or(Err(RpcError::Disconnected)),
        // The generation closed and its task was aborted.
        Err(_) => Err(RpcError::Disconnected),
    }
}

async fn run_c_call(ports: &Ports, method: &str, params: &Value) -> Result<Value, RpcError> {
    let engine = &ports.shared.engine;
    let text = |key: &str| {
        params
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let answer = match method {
        "prepareWorktree" => engine
            .prepare_worktree(ports, &text("folder"), &text("repo"), &text("worktree"))
            .await
            .map(|()| Value::Null),
        "refreshSettings" => engine.refresh_settings(ports).await.map(|()| Value::Null),
        "warm" => {
            engine.warm(ports).await;
            Ok(Value::Null)
        }
        "sessionNodes" => engine
            .session_nodes(ports)
            .await
            .map(|nodes| json!({ "nodes": nodes })),
        other => return Err(RpcError::MethodNotFound(format!("{NAME}.{other}"))),
    };
    answer.map_err(|error| rpc_error(&error))
}

impl Service for Projects {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        if !ATTACHED.swap(true, Ordering::SeqCst) {
            println!("pa-services: {NAME} attached");
        }
        // Requests belong to a Node generation: none named, or one already closed, runs nothing.
        let Some(generation) = self.shared.hub.generation() else {
            return ready(Err(RpcError::NotConnected));
        };
        if self.shared.closed(generation) {
            return ready(Err(RpcError::NotConnected));
        }
        // The replica a call carries is applied here, in read order, before anything runs.
        if let Err(error) = self.shared.apply_replica(generation, params.get("replica")) {
            return ready(Err(error));
        }
        if method == "$nodeReplica"
            && let Err(error) = self.shared.apply_replica(generation, Some(&params))
        {
            return ready(Err(error));
        }
        self.route(generation, method, &params)
    }
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
