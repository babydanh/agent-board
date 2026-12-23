//! The F families `fleet` and `projects` under `--engine rust` (the stubs
//! `server/src/rust/fleet.ts` and `server/src/rust/projects.ts`): each privileged
//! request gets a call id and goes to `<slice>.handle`; the slice's replies come back
//! as `<slice>.reply {callId, index, message?, final}` and go out through the asking
//! socket in index order, each once. The pipe is in process and never drops, so
//! the stubs' resend and `status` read-back have nothing to recover here; a
//! `handle` that fails gets the type's generic failure, as in the stubs.
//!
//! Also here: the projects replica (`{version, folders, agents, natives, nodePid}`,
//! carried by a call when it changed since the last one sent) and the local git
//! guard (`fleet.localGuardStart`, Node's `LocalGuardScanner` start in `server.ts`).
//!
//! Scope: one [`Families`] per board process; calls per socket (forgotten when it
//! closes); the replica and its version counter per board.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::company::registry::Registry;
use crate::company::services::Services;
use crate::ingress::{Outbound, SocketInfo};

/// The largest request sent to a slice, as UTF-8 JSON (`MAX_REQUEST_BYTES` of both stubs).
const MAX_REQUEST_BYTES: usize = 15 * 1024 * 1024;
/// No deadline in the stubs (`null`); a day bounds a handle the slice never answers.
const HANDLE_WAIT: Duration = Duration::from_hours(24);
/// `FLEET_REASON_COMMAND_FAILED` (`fleet/constants.ts:15`).
const FLEET_COMMAND_FAILED: &str = "Không thể tải dữ liệu Cloud từ hub.";

/// A family the slices answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Slice {
    /// `fleet*` requests.
    Fleet,
    /// `project*` requests.
    Projects,
}

impl Slice {
    const fn name(self) -> &'static str {
        match self {
            Self::Fleet => "fleet",
            Self::Projects => "projects",
        }
    }
}

/// The family of a client message type, if a slice answers it.
#[must_use]
pub fn slice_of(kind: &str) -> Option<Slice> {
    if crate::ingress::FLEET_TYPES.contains(&kind) {
        Some(Slice::Fleet)
    } else if crate::ingress::PROJECT_TYPES.contains(&kind) {
        Some(Slice::Projects)
    } else {
        None
    }
}

/// One request in flight.
struct Call {
    socket_id: String,
    out: Arc<dyn Outbound>,
    next: u64,
    early: BTreeMap<u64, Value>,
}

/// The fleet and projects families of one board.
pub struct Families {
    services: Arc<Services>,
    registry: Weak<Registry>,
    calls: Mutex<HashMap<String, Call>>,
    /// Which slices know each socket (told `socketClosed` when it closes).
    sockets: Mutex<HashMap<String, HashSet<Slice>>>,
    /// The last projects replica body sent (`lastSent`).
    last_replica: Mutex<Option<String>>,
    /// One counter per board, never reset (design §12b.2 RR item 1).
    version: AtomicU64,
    /// Whether this board runs terminals (Node's `ptyManager?.isAvailable()`).
    terminal: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Families {
    /// The families, with their reply routes wired.
    #[must_use]
    pub fn new(services: Arc<Services>, registry: &Arc<Registry>) -> Arc<Self> {
        let families = Arc::new(Self {
            services,
            registry: Arc::downgrade(registry),
            calls: Mutex::default(),
            sockets: Mutex::default(),
            last_replica: Mutex::default(),
            version: AtomicU64::new(0),
            terminal: AtomicBool::new(false),
        });
        for slice in [Slice::Fleet, Slice::Projects] {
            let route = Arc::downgrade(&families);
            families.services.on(
                &format!("{}.reply", slice.name()),
                Arc::new(move |frame: &Value| {
                    if let Some(families) = route.upgrade() {
                        families.deliver(frame);
                    }
                }),
            );
        }
        families
    }

    /// Tells the fleet slice whether cloud terminals may open (task 3.10 c).
    pub fn set_terminal(&self, available: bool) {
        self.terminal.store(available, Ordering::Relaxed);
    }

    /// Admits one privileged request of `slice`; `permit` (the socket's in-flight slot) is held
    /// until the slice has admitted it.
    pub fn handle(
        self: &Arc<Self>,
        slice: Slice,
        socket: &SocketInfo,
        msg: &Map<String, Value>,
        out: &Arc<dyn Outbound>,
        permit: Arc<dyn Outbound>,
    ) {
        let request_id = msg
            .get("requestId")
            .and_then(Value::as_str)
            .unwrap_or(crate::ingress::FALLBACK_REQUEST_ID)
            .to_owned();
        if serde_json::to_vec(msg).map_or(usize::MAX, |b| b.len()) > MAX_REQUEST_BYTES {
            out.reply(failure(slice, msg, &request_id));
            return;
        }
        let Ok(call_id) = crate::discovery::random_uuid() else {
            out.reply(failure(slice, msg, &request_id));
            return;
        };
        lock(&self.sockets)
            .entry(socket.socket_id.clone())
            .or_default()
            .insert(slice);
        let mut params = json!({ "callId": call_id, "socketId": socket.socket_id, "msg": msg });
        match slice {
            // Node's `ptyManager?.isAvailable() === true`.
            Slice::Fleet => params["terminal"] = json!(self.terminal.load(Ordering::Relaxed)),
            Slice::Projects => {
                if let Some(replica) = self.carried() {
                    params["replica"] = replica;
                }
            }
        }
        lock(&self.calls).insert(
            call_id.clone(),
            Call {
                socket_id: socket.socket_id.clone(),
                out: Arc::clone(out),
                next: 0,
                early: BTreeMap::new(),
            },
        );
        let families = Arc::clone(self);
        let msg = msg.clone();
        tokio::spawn(async move {
            let method = format!("{}.handle", slice.name());
            let answer = families.services.call(&method, params, HANDLE_WAIT).await;
            // The socket's in-flight permit ends with the admitting call, not with the last
            // reply frame: a request the slice keeps open (fleet analysis) must not hold it.
            drop(permit);
            if answer.is_err() {
                // The next projects call carries the replica again (`carryFailed`).
                if slice == Slice::Projects {
                    *lock(&families.last_replica) = None;
                }
                if let Some(call) = lock(&families.calls).remove(&call_id) {
                    call.out.reply(failure(slice, &msg, &request_id));
                }
            }
        });
    }

    /// One reply frame: delivered in index order, each once; `final` ends the request.
    fn deliver(&self, frame: &Value) {
        let (Some(call_id), Some(index)) = (
            frame.get("callId").and_then(Value::as_str),
            frame.get("index").and_then(Value::as_u64),
        ) else {
            return;
        };
        let (ready, out) = {
            let mut calls = lock(&self.calls);
            let Some(call) = calls.get_mut(call_id) else {
                return;
            };
            let (ready, ended) = take_ready(&mut call.next, &mut call.early, index, frame);
            let out = Arc::clone(&call.out);
            if ended {
                calls.remove(call_id);
            }
            (ready, out)
        };
        for message in ready {
            out.reply(message);
        }
    }

    /// The socket closed: its requests are forgotten and each slice that knew it is told.
    pub fn socket_closed(self: &Arc<Self>, socket_id: &str) {
        let Some(slices) = lock(&self.sockets).remove(socket_id) else {
            return;
        };
        lock(&self.calls).retain(|_, call| call.socket_id != socket_id);
        let services = Arc::clone(&self.services);
        let params = json!({ "socketId": socket_id });
        tokio::spawn(async move {
            for slice in slices {
                let method = format!("{}.socketClosed", slice.name());
                let _ = services
                    .call(&method, params.clone(), Duration::from_secs(10))
                    .await;
            }
        });
    }

    /// `readReplica` of `rust/projects.ts`: the folders, the board agents (none: the Rust
    /// board runs no legacy office) and the native → board session pairs of the open folders.
    fn replica_body(&self) -> Value {
        let Some(registry) = self.registry.upgrade() else {
            return json!({ "folders": [], "agents": [], "natives": [], "nodePid": std::process::id() });
        };
        let folders: Vec<Value> = registry
            .entries()
            .iter()
            .map(|e| json!({ "path": e["path"], "open": e["open"] }))
            .collect();
        let natives: Vec<Value> = registry
            .open_folders()
            .iter()
            .flat_map(|f| f.native_sessions())
            .map(|(native, board)| json!([native, board]))
            .collect();
        json!({ "folders": folders, "agents": [], "natives": natives, "nodePid": std::process::id() })
    }

    fn versioned(&self, mut body: Value) -> Value {
        body["version"] = json!(self.version.fetch_add(1, Ordering::SeqCst) + 1);
        body
    }

    /// The replica when it changed since the last one carried (`carried`).
    fn carried(&self) -> Option<Value> {
        let body = self.replica_body();
        let text = body.to_string();
        let mut last = lock(&self.last_replica);
        if last.as_deref() == Some(text.as_str()) {
            return None;
        }
        *last = Some(text);
        Some(self.versioned(body))
    }

    /// A fresh replica, always (`fresh`): what reverse-call answers carry.
    #[must_use]
    pub fn fresh(&self) -> Value {
        let body = self.replica_body();
        *lock(&self.last_replica) = Some(body.to_string());
        self.versioned(body)
    }

    /// `projects.$nodeReplica` (the stub's attach).
    pub async fn push_replica(&self) {
        let replica = self.fresh();
        if self
            .services
            .call("projects.$nodeReplica", replica, Duration::from_secs(30))
            .await
            .is_err()
        {
            *lock(&self.last_replica) = None;
        }
    }

    /// `projects.refreshSettings` (`onFoldersChanged` of `cli.ts`), with the replica when it changed.
    pub async fn refresh_settings(&self) {
        let Ok(call_id) = crate::discovery::random_uuid() else {
            return;
        };
        let mut params = json!({ "callId": call_id });
        if let Some(replica) = self.carried() {
            params["replica"] = replica;
        }
        if let Err(error) = self
            .services
            .call("projects.refreshSettings", params, HANDLE_WAIT)
            .await
        {
            *lock(&self.last_replica) = None;
            eprintln!("[Pixel Agents] Project settings refresh failed: {error}");
        }
    }

    /// Starts the local git guard (`localGuard?.start()` of `server.ts`).
    pub async fn start_local_guard(&self, dist_dir: &Path) {
        let package_root = dist_dir.parent().unwrap_or(dist_dir);
        let script = package_root.join("fleet").join("git-guard.mjs");
        if !script.is_file() {
            eprintln!(
                "[Pixel Agents] No git guard: {} is missing.",
                script.display()
            );
        }
        let params = json!({
            "scriptPath": script.to_string_lossy(),
            "roots": local_guard_roots(),
            "node": std::env::var("PIXEL_AGENTS_NODE").unwrap_or_else(|_| "node".to_owned()),
        });
        if let Err(error) = self
            .services
            .call("fleet.localGuardStart", params, Duration::from_secs(30))
            .await
        {
            eprintln!("[Pixel Agents] rust fleet.localGuardStart failed: {error}");
        }
    }
}

/// Files `frame` at `index` and takes the messages now in order from `next`; true once the
/// final frame was taken. A repeat or an index already delivered changes nothing.
fn take_ready(
    next: &mut u64,
    early: &mut BTreeMap<u64, Value>,
    index: u64,
    frame: &Value,
) -> (Vec<Value>, bool) {
    let mut ready = Vec::new();
    if index < *next {
        return (ready, false);
    }
    early.insert(index, frame.clone());
    while let Some(taken) = early.remove(next) {
        *next += 1;
        // A fleet frame may carry its last message with `final`; a projects one never does.
        if let Some(message) = taken.get("message").filter(|m| m.is_object()) {
            ready.push(message.clone());
        }
        if taken.get("final") == Some(&Value::Bool(true)) {
            return (ready, true);
        }
    }
    (ready, false)
}

/// `localGuardRoots` (`fleet/localGuard.ts:24`): the env list, none under a test runner,
/// else the operator's repos (Windows) or the working folder.
fn local_guard_roots() -> Vec<String> {
    if let Ok(value) = std::env::var("PIXEL_AGENTS_GIT_GUARD_ROOTS") {
        return split_roots(&value);
    }
    let under_test = std::env::var_os("VITEST").is_some()
        || std::env::var("NODE_ENV").is_ok_and(|v| v == "test");
    if under_test {
        return Vec::new();
    }
    if cfg!(windows) {
        let mut roots = vec![
            "V:/Duancanhan/Project_QuanLyGiaiDau".to_owned(),
            "V:/pixel-agents".to_owned(),
        ];
        if let Some(home) = crate::engine::home_dir() {
            roots.push(home.join(".omp").to_string_lossy().into_owned());
        }
        return roots;
    }
    std::env::current_dir().map_or_else(|_| Vec::new(), |d| vec![d.to_string_lossy().into_owned()])
}

/// `value.split(path.delimiter).map(trim).filter(Boolean)`.
fn split_roots(value: &str) -> Vec<String> {
    let delimiter = if cfg!(windows) { ';' } else { ':' };
    value
        .split(delimiter)
        .map(str::trim)
        .filter(|root| !root.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The type's generic failure: `commandFailed` (fleet) or `projectRequestFailure` (projects).
fn failure(slice: Slice, msg: &Map<String, Value>, request_id: &str) -> Value {
    match slice {
        Slice::Fleet => json!({
            "type": "fleetCommandResult", "requestId": request_id, "ok": false,
            "code": "failed", "reason": FLEET_COMMAND_FAILED,
        }),
        Slice::Projects => crate::ingress::project_request_failure(msg, request_id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_go_out_in_index_order_once_and_final_may_carry_the_last() {
        let (mut next, mut early) = (0, BTreeMap::new());
        let frame = |i: u64, fin: bool, m: Option<&str>| {
            let mut f = json!({ "callId": "c", "index": i, "final": fin });
            if let Some(m) = m {
                f["message"] = json!({ "type": m });
            }
            f
        };
        assert_eq!(
            take_ready(&mut next, &mut early, 1, &frame(1, false, Some("b"))),
            (vec![], false)
        );
        let (ready, ended) = take_ready(&mut next, &mut early, 0, &frame(0, false, Some("a")));
        assert_eq!((ready.len(), ended), (2, false));
        assert_eq!(ready[1]["type"], "b");
        assert_eq!(
            take_ready(&mut next, &mut early, 0, &frame(0, false, Some("a"))),
            (vec![], false)
        );
        let (ready, ended) = take_ready(&mut next, &mut early, 2, &frame(2, true, Some("c")));
        assert_eq!((ready.len(), ended), (1, true));
        let (mut next, mut early) = (0, BTreeMap::new());
        assert_eq!(
            take_ready(&mut next, &mut early, 0, &frame(0, true, None)),
            (vec![], true)
        );
    }

    #[test]
    fn guard_roots_split_like_node() {
        let delimiter = if cfg!(windows) { ";" } else { ":" };
        assert_eq!(
            split_roots(&format!(" /a {delimiter}{delimiter}/b")),
            ["/a", "/b"]
        );
    }

    #[test]
    fn families_follow_the_ingress_lists() {
        assert_eq!(slice_of("fleetRequest"), Some(Slice::Fleet));
        assert_eq!(slice_of("projectTreeRequest"), Some(Slice::Projects));
        assert_eq!(slice_of("companySnapshotRequest"), None);
    }

    #[test]
    fn a_failed_fleet_handle_is_command_failed() {
        let msg = json!({ "type": "fleetRequest" });
        let reply = failure(Slice::Fleet, msg.as_object().expect("object"), "r1");
        assert_eq!(reply["code"], "failed");
        assert_eq!(reply["requestId"], "r1");
    }
}
