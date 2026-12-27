//! The `fleet` slice (task 3.5b, design §12b.4.6): the Cloud tab's commands, the hub client,
//! the `InstaBox` cloud control, the branch analysis, the cleanup and the local git guard.
//!
//! Stub kind F for the 16 `FLEET_TYPES`: `fleet.handle {callId, socketId, msg, terminal}` is
//! admitted at once (`{}`) and runs here; each reply goes back as the lossless
//! `fleet.reply {callId, socketId, index, message, final}`. Replies are kept until the request's
//! final one and a while after (`fleet.status {calls}` reads them again after a reconnect), so a
//! reply lost with the pipe is never lost for good. Requests belong to the Node generation that
//! sent them: its close aborts them and a later frame of that generation is refused.
//!
//! Kind C: `guardRiskCounts`, `branchCollisions`, `uploadImage` and `cloud {method, args}` (the
//! rest of `CloudControlPort`). The local guard scanner runs here per generation
//! (`localGuardStart`/`localGuardStop`), its report pushed as `fleet.localGuard {report}`.
//! A cloud terminal opens in the Rust terminal slice; `terminal.opened` reaches Node before the
//! reply that names it. Everything the Node module kept per process (hub cache, cloud control,
//! watches, PR cache, branch analysis, cleanup flag) is one value per Rust host process.

mod analysis;
mod branch_pr;
mod cleanup;
mod cloud;
mod consts;
mod error;
mod guard;
mod handler;
pub(crate) mod hub;
mod instabox;
mod js;
mod scripts;
pub(crate) mod snapshot;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use pa_rpc::{BoxFuture, Hub, Registry, RpcError, Service};
use serde::Serialize;
use serde_json::value::{RawValue, to_raw_value};
use serde_json::{Value, json};

use self::cloud::{CloudControl, Opened, TerminalPort};
use self::error::{CloudCode, FleetError};
use self::guard::Guard;
use self::handler::{Ctx, FLEET_TYPES, Replies};
use crate::ledger::Ledger;
use crate::slices::SliceHandles;
use crate::terminal::Terminal;

/// The slice name: RPC prefix and `PIXEL_AGENTS_RUST_SERVICES` token.
pub const NAME: &str = "fleet";
/// Finished requests whose replies are still readable through `fleet.status`.
const FINISHED_KEPT: usize = 256;
/// The bytes of those replies: a history reply alone can be 1.5 MB.
const FINISHED_BYTES: usize = 32 * 1024 * 1024;
const CALL_ID_MAX: usize = 64;
/// The replies one `fleet.status` answer carries: well under the pipe's 16 MiB frame cap.
const STATUS_PAGE_BYTES: usize = 4 * 1024 * 1024;

/// Set when the first call arrives: the marker the contract tests look for is printed once.
static ATTACHED: AtomicBool = AtomicBool::new(false);
/// Serials of the terminals this slice opens (`r<n>`; Node's own are `n<n>`).
static SERIALS: AtomicU64 = AtomicU64::new(0);

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One admitted request.
struct Record {
    socket: String,
    /// As text: a tree of small values takes many times the room `bytes` counts.
    frames: Vec<Arc<RawValue>>,
    /// What `frames` hold, as sent.
    bytes: usize,
    done: bool,
    tasks: Vec<tokio::task::AbortHandle>,
}

#[derive(Default)]
struct Requests {
    by_call: HashMap<(u64, String), Record>,
    finished: VecDeque<(u64, String)>,
    closed: HashSet<u64>,
    guards: HashMap<u64, Arc<Guard>>,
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
}

/// Host-wide state of the slice.
pub(crate) struct Shared {
    hub: Hub,
    client: hub::HubClient,
    cloud: Arc<CloudControl>,
    watches: Arc<snapshot::Watches>,
    prs: Arc<branch_pr::PullRequests>,
    analysis: Arc<analysis::Analysis>,
    ledger: Option<Arc<Ledger>>,
    terminal: Option<Arc<Terminal>>,
    requests: Mutex<Requests>,
}

impl Shared {
    /// The Rust ledger's view with its open sessions, or `None` when it fails.
    async fn ledger_view_whole(&self) -> Option<Value> {
        self.ledger.as_ref()?.open_view().await
    }

    /// The view as the snapshot waits for it: at most 5 s (a cold view can take a minute).
    async fn ledger_view(&self) -> Option<Value> {
        tokio::time::timeout(handler::LEDGER_WAIT_FOR_VIEW, self.ledger_view_whole())
            .await
            .ok()
            .flatten()
    }

    fn local_guard(&self, generation: u64) -> Option<Value> {
        lock(&self.requests)
            .guards
            .get(&generation)
            .and_then(|guard| guard.snapshot())
    }

    /// Ends a generation: its requests stop, its scanner stops, its frames are refused.
    fn close_generation(&self, generation: u64) {
        let (tasks, guard) = {
            let mut requests = lock(&self.requests);
            requests.closed.insert(generation);
            let keys: Vec<(u64, String)> = requests
                .by_call
                .keys()
                .filter(|(owner, _)| *owner == generation)
                .cloned()
                .collect();
            let tasks: Vec<tokio::task::AbortHandle> = keys
                .iter()
                .filter_map(|key| requests.by_call.remove(key))
                .flat_map(|record| record.tasks)
                .collect();
            requests.finished.retain(|(owner, _)| *owner != generation);
            (tasks, requests.guards.remove(&generation))
        };
        for task in tasks {
            task.abort();
        }
        if let Some(guard) = guard {
            guard.stop();
        }
        // Node closed its port-forwards when its process ended.
        self.cloud.dispose();
    }
}

/// A cloud terminal of one generation, opened in the Rust terminal slice.
pub(crate) struct Terminals {
    shared: Arc<Shared>,
    generation: u64,
}

impl TerminalPort for Terminals {
    fn has(&self, id: u64) -> BoxFuture<bool> {
        let (shared, generation) = (Arc::clone(&self.shared), self.generation);
        Box::pin(async move {
            let Some(terminal) = shared
                .terminal
                .as_ref()
                .filter(|_| shared.hub.generation() == Some(generation))
            else {
                return false;
            };
            let Ok(list) = terminal.call("list", Value::Null).await else {
                return false;
            };
            // Live only: Node's manager forgets a session when it exits, so an ended ssh opens again.
            list.get("live")
                .and_then(Value::as_array)
                .is_some_and(|entries| {
                    entries
                        .iter()
                        .any(|entry| entry.get("id").and_then(Value::as_u64) == Some(id))
                })
        })
    }

    fn open(
        &self,
        id: u64,
        file: String,
        argv: Vec<String>,
        cwd: PathBuf,
        env: BTreeMap<String, String>,
    ) -> BoxFuture<Result<Opened, FleetError>> {
        let (shared, generation) = (Arc::clone(&self.shared), self.generation);
        Box::pin(async move {
            let terminal = shared
                .terminal
                .as_ref()
                .filter(|_| shared.hub.generation() == Some(generation))
                .ok_or_else(|| terminal_failed("no terminal"))?;
            let serial = format!("r{}", SERIALS.fetch_add(1, Ordering::SeqCst) + 1);
            let params = json!({ "id": id, "serial": serial, "file": file, "args": argv, "cwd": cwd.to_string_lossy(), "env": env, "cols": 80, "rows": 24 });
            let answer = terminal
                .call("create", params)
                .await
                .map_err(|error| terminal_failed(&error.to_string()))?;
            let pid = answer
                .get("pid")
                .cloned()
                .ok_or_else(|| terminal_failed("terminal create dropped"))?;
            Ok(Opened { id, serial, pid })
        })
    }

    fn announce(&self, opened: &Opened) -> BoxFuture<Result<(), FleetError>> {
        let hub = self.shared.hub.clone();
        let params = json!({ "id": opened.id, "serial": opened.serial, "pid": opened.pid, "cols": 80, "rows": 24 });
        Box::pin(async move {
            hub.notify_lossless("terminal.opened", &params, None)
                .await
                .map_err(|error| terminal_failed(&error.to_string()))
        })
    }

    fn dispose(&self, opened: &Opened) -> BoxFuture<()> {
        // By the generation it was opened for, not through `Service::call`: the failed announce
        // is mostly a broken pipe, when the hub names no generation and `call` would refuse.
        if let (Some(terminal), Ok(id)) = (&self.shared.terminal, i64::try_from(opened.id)) {
            terminal.dispose_of(self.generation, id, &opened.serial);
        }
        Box::pin(async {})
    }
}

fn terminal_failed(message: &str) -> FleetError {
    FleetError::Other(message.to_owned())
}

/// One request's replies: kept, then sent in order by its own sender task.
struct Out {
    shared: Arc<Shared>,
    key: (u64, String),
    sender: tokio::sync::mpsc::UnboundedSender<Arc<RawValue>>,
}

/// One `fleet.reply`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Frame<'a> {
    call_id: &'a str,
    socket_id: &'a str,
    index: usize,
    message: &'a Value,
    #[serde(rename = "final")]
    last: bool,
}

impl Replies for Out {
    fn send(&self, message: Value, last: bool) {
        let frame = {
            let mut requests = lock(&self.shared.requests);
            let Some(record) = requests
                .by_call
                .get_mut(&self.key)
                .filter(|record| !record.done)
            else {
                return;
            };
            let frame = Frame {
                call_id: &self.key.1,
                socket_id: &record.socket,
                index: record.frames.len(),
                message: &message,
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
}

/// The `fleet` service.
pub struct Fleet {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for Fleet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Fleet").finish_non_exhaustive()
    }
}

fn invalid(what: &str) -> RpcError {
    RpcError::InvalidParams(format!("fleet: {what}"))
}

fn ready(answer: Result<Value, RpcError>) -> BoxFuture<Result<Value, RpcError>> {
    Box::pin(async move { answer })
}

fn cloud_error(error: &FleetError) -> RpcError {
    match error {
        FleetError::Cloud(code, message) => {
            let code = match code {
                CloudCode::BadInput => "bad_input",
                CloudCode::NoMachine => "no_machine",
                CloudCode::Failed => "failed",
            };
            RpcError::service("CloudControlError", Some(code), message.clone())
        }
        other => RpcError::service("Error", None, format!("{other:?}")),
    }
}

impl Fleet {
    /// `sharedCloudControl().uploadImage` for the projects engine (task 3.6): the image's path
    /// on the machine, or the failure's message.
    pub(crate) async fn upload_image(
        &self,
        machine: &str,
        file_name: &str,
        data: &str,
    ) -> Result<String, String> {
        self.shared
            .cloud
            .upload_image(machine, file_name, data)
            .await
            .map_err(|error| match error {
                FleetError::Cloud(_, message) => message,
                other => format!("{other:?}"),
            })
    }

    fn new(hub: Hub, ledger: Option<Arc<Ledger>>, terminal: Option<Arc<Terminal>>) -> Self {
        let home = hub::home_dir();
        Self {
            shared: Arc::new(Shared {
                hub,
                client: hub::HubClient::new(home.clone()),
                cloud: Arc::new(CloudControl::new(home, instabox::Launcher::from_env())),
                watches: Arc::new(snapshot::Watches::default()),
                prs: Arc::new(branch_pr::PullRequests::default()),
                analysis: Arc::new(analysis::Analysis::new()),
                ledger,
                terminal,
                requests: Mutex::new(Requests::default()),
            }),
        }
    }

    /// `fleet.handle`: admits the request and runs it beside the connection.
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
        if !FLEET_TYPES.contains(&msg.get("type").and_then(Value::as_str).unwrap_or_default()) {
            return Err(invalid("type"));
        }
        let terminal = params.get("terminal") == Some(&Value::Bool(true));
        let key = (generation, call.to_owned());
        // Read before the requests lock below: it takes the same lock.
        let local_guard = self.shared.local_guard(generation);
        let mut requests = lock(&self.shared.requests);
        // Checked again under the lock that writes: a close may have run since `call` looked.
        if requests.closed.contains(&generation) {
            return Err(RpcError::NotConnected);
        }
        // A void command re-sent after a reconnect runs once.
        if requests.by_call.contains_key(&key) {
            return Ok(json!({}));
        }
        let (sender, mut frames) = tokio::sync::mpsc::unbounded_channel::<Arc<RawValue>>();
        let hub = self.shared.hub.clone();
        let writer = tokio::spawn(async move {
            while let Some(frame) = frames.recv().await {
                if hub.generation() == Some(generation) {
                    // Lost with the pipe: the stub reads it again through `fleet.status`.
                    let _ = hub.notify_lossless("fleet.reply", &*frame, None).await;
                }
            }
        });
        let out = Arc::new(Out {
            shared: Arc::clone(&self.shared),
            key: key.clone(),
            sender,
        });
        let shared = Arc::clone(&self.shared);
        let work = tokio::spawn(async move {
            let ctx = Ctx {
                shared: &shared,
                generation,
                terminal,
                local_guard,
                out,
            };
            handler::dispatch(&ctx, &msg).await;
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

    /// `fleet.status {calls: [{callId, from}]}`: what each request answered from index `from`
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

    /// `fleet.socketClosed {socketId}`: the socket's finished requests are forgotten; running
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

    fn local_guard_start(&self, generation: u64, params: &Value) -> Result<Value, RpcError> {
        let text = |key: &str| {
            params
                .get(key)
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
                .ok_or_else(|| invalid(key))
        };
        let (script, node) = (text("scriptPath")?, text("node")?);
        let roots: Vec<String> = params
            .get("roots")
            .and_then(Value::as_array)
            .ok_or_else(|| invalid("roots"))?
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        let guard = {
            let mut requests = lock(&self.shared.requests);
            // Checked again under the lock that writes: a close may have run since `call` looked.
            if requests.closed.contains(&generation) {
                return Err(RpcError::NotConnected);
            }
            Arc::clone(
                requests
                    .guards
                    .entry(generation)
                    .or_insert_with(|| Guard::new(hub::home_dir())),
            )
        };
        let hub = self.shared.hub.clone();
        let scan = guard::Scan {
            node: node.to_owned(),
            script: PathBuf::from(script),
            roots,
        };
        guard.start(scan, move |report| {
            if hub.generation() == Some(generation) {
                hub.notify("fleet.localGuard", &json!({ "report": report }));
            }
        });
        Ok(json!({ "report": guard.snapshot() }))
    }

    #[expect(clippy::too_many_lines, reason = "one arm per CloudControlPort method")]
    fn cloud_call(&self, generation: u64, params: &Value) -> BoxFuture<Result<Value, RpcError>> {
        let shared = Arc::clone(&self.shared);
        let method = params
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let args = params
            .get("args")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        Box::pin(async move {
            let text = |at: usize| {
                args.get(at)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            };
            let cloud = &shared.cloud;
            let answer: Result<Value, FleetError> = match method.as_str() {
                "uploadImage" => cloud
                    .upload_image(&text(0), &text(1), &text(2))
                    .await
                    .map(Value::from),
                "openTerminal" => {
                    let port = Terminals {
                        shared: Arc::clone(&shared),
                        generation,
                    };
                    cloud
                        .open_terminal(&port, &text(0), &text(1))
                        .await
                        .map(Value::from)
                }
                "taskShell" => cloud.task_shell(&text(0), &text(1)).await,
                "createTask" => cloud
                    .create_task(
                        &text(0),
                        args.get(1).unwrap_or(&Value::Null),
                        &text(2),
                        &text(3),
                        args.get(4).unwrap_or(&Value::Null),
                        args.get(5).unwrap_or(&Value::Null),
                        args.get(6).unwrap_or(&Value::Null),
                    )
                    .await
                    .map(Value::from),
                "cleanTask" => cloud
                    .clean_task(&text(0), &text(1), args.get(2) == Some(&Value::Bool(true)))
                    .await
                    .map(|()| Value::Null),
                "restartSession" => cloud
                    .restart_session(&text(0), &text(1))
                    .await
                    .map(|()| Value::Null),
                "deleteLavish" => cloud
                    .delete_lavish(&text(0), &text(1))
                    .await
                    .map(|()| Value::Null),
                "openLavish" => cloud.open_lavish(&text(0), &text(1)).await.map(Value::from),
                "wakeMachine" => cloud.wake_machine(&text(0)).await.map(|()| Value::Null),
                "readDiff" => cloud
                    .read_diff(&text(0), &text(1))
                    .await
                    .map(|(text, truncated)| json!({ "text": text, "truncated": truncated })),
                "readHistory" => cloud
                    .read_history(&text(0), &text(1))
                    .await
                    .map(|(text, truncated)| json!({ "text": text, "truncated": truncated })),
                "sendDiffComment" => {
                    let comment = args.get(2).cloned().unwrap_or(Value::Null);
                    let field = |key: &str| {
                        comment
                            .get(key)
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned()
                    };
                    let line = comment
                        .get("line")
                        .and_then(Value::as_f64)
                        .unwrap_or(f64::NAN);
                    cloud
                        .send_diff_comment(
                            &text(0),
                            &text(1),
                            &field("file"),
                            line,
                            &field("snippet"),
                            &field("content"),
                        )
                        .await
                        .map(|()| Value::Null)
                }
                "peekAsking" => {
                    let sessions: Vec<String> = args
                        .get(1)
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect();
                    Ok(json!(cloud.peek_asking(&text(0), &sessions).await))
                }
                "tailTask" => {
                    let offset = args.get(2).and_then(Value::as_u64).unwrap_or(0);
                    cloud
                        .tail_task(&text(0), &text(1), offset)
                        .await
                        .map(|tail| {
                            let changes = tail.changes.map(|[added, removed, files]| {
                                json!({ "added": added, "removed": removed, "files": files })
                            });
                            json!({ "from": tail.from, "text": tail.text, "status": tail.status,
                                "changes": changes })
                        })
                }
                "typeTask" => cloud
                    .type_task(&text(0), &text(1), &text(2))
                    .await
                    .map(|()| Value::Null),
                "doneTask" => cloud
                    .done_task(&text(0), &text(1), &text(2))
                    .await
                    .map(|(done, why, kb)| json!({ "done": done, "why": why, "kb": kb })),
                "readyTask" => cloud
                    .ready_task(&text(0), &text(1))
                    .await
                    .map(|missing| json!(missing)),
                "stopTask" => cloud
                    .stop_task(&text(0), &text(1))
                    .await
                    .map(|()| Value::Null),
                "peekPrompts" => cloud
                    .peek_prompts(&text(0))
                    .await
                    .map(|prompts| json!(prompts)),
                "readRunningTmux" => cloud
                    .read_running_tmux()
                    .await
                    .map(|response| (*response).clone()),
                "gitRunner" => cloud.git_runner(&text(0)).await.map(|_| Value::Null),
                "gitRun" => {
                    let options = args.get(3).cloned().unwrap_or(Value::Null);
                    let ok_codes: Vec<i64> = options
                        .get("okCodes")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_i64)
                        .collect();
                    let git_args: Vec<String> = args
                        .get(2)
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect();
                    let timeout_ms = options
                        .get("timeoutMs")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    let max_bytes = options
                        .get("maxBytes")
                        .and_then(Value::as_u64)
                        .and_then(|bytes| usize::try_from(bytes).ok())
                        .unwrap_or(0);
                    match cloud.woken_git(&text(0)).await {
                        Ok(git) => {
                            let run = git
                                .run(
                                    &text(1),
                                    &git_args,
                                    &cloud::GitOptions {
                                        timeout_ms,
                                        ok_codes: &ok_codes,
                                        max_bytes,
                                    },
                                )
                                .await;
                            Ok(
                                json!({ "ok": run.ok, "code": run.code, "stdout": run.stdout, "stderr": run.stderr, "timedOut": run.timed_out, "truncated": run.truncated }),
                            )
                        }
                        Err(error) => Err(error),
                    }
                }
                other => return Err(RpcError::MethodNotFound(format!("{NAME}.cloud.{other}"))),
            };
            answer.map_err(|error| cloud_error(&error))
        })
    }

    fn route(
        &self,
        generation: u64,
        method: &str,
        params: &Value,
    ) -> BoxFuture<Result<Value, RpcError>> {
        let shared = Arc::clone(&self.shared);
        match method {
            "handle" => ready(self.handle(generation, params)),
            "status" => ready(Ok(self.status(generation, params))),
            "socketClosed" => {
                self.socket_closed(generation, params);
                ready(Ok(Value::Null))
            }
            "guardRiskCounts" => Box::pin(async move {
                let local = shared.local_guard(generation);
                Ok(handler::guard_risk_counts(&shared, local).await)
            }),
            "branchCollisions" => {
                Box::pin(async move { Ok(handler::branch_collisions(&shared).await) })
            }
            "cloud" => self.cloud_call(generation, params),
            "localGuardStart" => ready(self.local_guard_start(generation, params)),
            "localGuardStop" => {
                if let Some(guard) = lock(&shared.requests).guards.remove(&generation) {
                    guard.stop();
                }
                ready(Ok(Value::Null))
            }
            "localGuard" => ready(Ok(json!({ "report": shared.local_guard(generation) }))),
            other => ready(Err(RpcError::MethodNotFound(format!("{NAME}.{other}")))),
        }
    }
}

impl Service for Fleet {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        if !ATTACHED.swap(true, Ordering::SeqCst) {
            println!("pa-services: {NAME} attached");
        }
        // Requests belong to a Node generation: none named, or one already closed, runs nothing.
        let Some(generation) = self.shared.hub.generation() else {
            return ready(Err(RpcError::NotConnected));
        };
        if lock(&self.shared.requests).closed.contains(&generation) {
            return ready(Err(RpcError::NotConnected));
        }
        self.route(generation, method, &params)
    }
}

/// Adds this slice's service to `registry` (the one registration path). It reads the ledger
/// and opens terminals through the slices registered before it.
#[must_use]
pub fn register(registry: Registry, handles: &mut SliceHandles) -> Registry {
    let ledger = handles.get::<Ledger>(crate::ledger::NAME);
    let terminal = handles.get::<Terminal>(crate::terminal::NAME);
    let fleet = Arc::new(Fleet::new(registry.hub(), ledger, terminal));
    // Published for projects: a pasted image goes to a cloud machine through the cloud control.
    handles.insert(NAME, Arc::clone(&fleet));
    let shared = Arc::clone(&fleet.shared);
    handles.on_generation_closed(Box::new(move |generation| {
        shared.close_generation(generation);
        Box::pin(async {})
    }));
    registry.with(NAME, fleet)
}
