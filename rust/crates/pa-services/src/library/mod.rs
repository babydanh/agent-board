//! The `library` slice: the library message family (task 3.4, design §12b.2 kind F, §12b.4.4).
//!
//! Node keeps the socket, the privilege decision and the claim of the message; it sends
//! `library.handle {socketId, privileged, msg}` and gets `{}` at once. Each reply then comes as the
//! lossless notification `library.reply {socketId, message}`. `library.socketClosed {socketId}`
//! stops the requests of that socket. The archive of the work items stays in Node: it is read and
//! restored through the reverse calls `library.workItemArchive` and `library.workItemRestore`. The
//! proof route's HTTP and bearer check stay in Node; `library.resolveProof {proofId}` answers the
//! real path of a proof file or an error.

mod accounts;
mod claude_settings;
mod error;
mod exec;
mod handler;
pub(crate) mod jsre;
mod mcp;
mod ojson;
mod paths;
mod roles;
mod skills;
mod storage;
mod tasks;

#[cfg(test)]
mod test_support;

#[cfg(test)]
mod accounts_tests;
#[cfg(test)]
mod claude_settings_tests;
#[cfg(test)]
mod handler_tests;
#[cfg(test)]
mod jsre_tests;
#[cfg(test)]
mod mcp_tests;
#[cfg(test)]
mod ojson_tests;
#[cfg(test)]
mod paths_tests;
#[cfg(test)]
mod roles_tests;
#[cfg(test)]
mod service_tests;
#[cfg(test)]
mod skills_tests;
#[cfg(test)]
mod storage_tests;
#[cfg(test)]
mod tasks_tests;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pa_rpc::{BoxFuture, Hub, Registry, RpcError, Service};
use serde_json::{Value, json};

use self::error::OPERATION_FAILED_REASON;
use self::handler::State;
use self::tasks::Tasks;
use crate::slices::SliceHandles;

/// The slice name: RPC prefix and `PIXEL_AGENTS_RUST_SERVICES` token.
pub const NAME: &str = "library";

/// Replaces the `cmd.exe` the login window opens with (absolute path only; the contract fakes set it).
pub const CMD_EXE_ENV: &str = "PIXEL_AGENTS_CMD_EXE";

/// The folder whose repos hold the proof files (Node's `LIBRARY_PROOF_PROJECT_ROOT`).
const PROOF_PROJECT_ROOT: &str = "V:/Duancanhan/Project_QuanLyGiaiDau";

/// How long one reply may wait for room in the connection's lossless budget.
const REPLY_DEADLINE: Duration = Duration::from_secs(30);

/// Set when the first call arrives: the marker the contract tests look for is printed once.
static ATTACHED: AtomicBool = AtomicBool::new(false);

/// The `library` service.
pub struct Library {
    state: Arc<State>,
    hub: Hub,
    tasks: Tasks,
}

impl std::fmt::Debug for Library {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Library")
            .field("tasks", &self.tasks)
            .finish_non_exhaustive()
    }
}

fn cmd_exe() -> PathBuf {
    std::env::var(CMD_EXE_ENV)
        .ok()
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| pa_os::system::system_program("cmd.exe"))
}

impl Library {
    fn new(hub: Hub) -> Self {
        let state = State {
            accounts: accounts::Accounts::default(),
            skills: skills::Skills::default(),
            mcp: mcp::Mcp::default(),
            proofs: storage::Proofs::new(PROOF_PROJECT_ROOT.to_owned()),
            cmd_exe: cmd_exe(),
        };
        Self {
            state: Arc::new(state),
            hub,
            tasks: Tasks::default(),
        }
    }

    /// What a Node restart clears in Node's own module state: the generation's requests and caches.
    fn generation_closed(&self, generation: u64) {
        self.tasks.close_generation(generation);
        self.state.clear();
    }

    fn handle(&self, params: &Value) -> Result<Value, RpcError> {
        let invalid = || RpcError::InvalidParams("Tham số không hợp lệ.".to_owned());
        let socket = params
            .get("socketId")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?
            .to_owned();
        let msg = params
            .get("msg")
            .filter(|msg| msg.is_object())
            .ok_or_else(invalid)?
            .clone();
        // Node claims only for a privileged socket; an unprivileged message is never run here.
        if params.get("privileged") != Some(&Value::Bool(true)) {
            return Ok(json!({}));
        }
        // A peer without a generation is refused so Node answers the request at once; a generation
        // that has closed gets `{}` and nothing runs (its Node child and sockets are gone).
        let generation = self.hub.generation().ok_or(RpcError::NotConnected)?;
        let (state, hub) = (Arc::clone(&self.state), self.hub.clone());
        self.tasks.spawn(
            socket.clone(),
            Some(generation),
            run(state, hub, socket, msg),
        );
        Ok(json!({}))
    }

    /// Resolves on the blocking pool: the realpath and folder reads must not hold up the RPC read
    /// loop, which runs the synchronous part of every call.
    fn resolve_proof(&self, params: &Value) -> BoxFuture<Result<Value, RpcError>> {
        let state = Arc::clone(&self.state);
        let proof_id = params
            .get("proofId")
            .and_then(Value::as_str)
            .map(str::to_owned);
        Box::pin(async move {
            let proof_id = proof_id
                .ok_or_else(|| RpcError::InvalidParams("Tham số không hợp lệ.".to_owned()))?;
            let resolved = tokio::task::spawn_blocking(move || state.proofs.resolve(&proof_id))
                .await
                .unwrap_or_else(|_| Err(error::LibraryError::other("proof lookup ended early")));
            resolved.map(Value::String).map_err(|error| {
                let message = match error {
                    error::LibraryError::User(sentence) => sentence,
                    error::LibraryError::Other(_) => OPERATION_FAILED_REASON.to_owned(),
                };
                RpcError::service("LibraryUserError", None, message)
            })
        })
    }
}

/// Runs one request and sends its replies in order; a failure sends one correlated error reply.
async fn run(state: Arc<State>, hub: Hub, socket: String, msg: Value) {
    let id = handler::request_id(&msg);
    let (mut replies, mut logs) = (Vec::new(), Vec::new());
    let outcome = handler::process(&state, &hub, &msg, &id, &mut replies, &mut logs).await;
    for line in logs {
        hub.notify("library.log", &json!({"message": line}));
    }
    if let Err(error) = outcome {
        replies.push(handler::failure_reply(&msg, &id, &error));
    }
    for reply in replies {
        let frame = json!({"socketId": socket, "message": reply});
        let Err(error) = hub
            .notify_lossless("library.reply", &frame, Some(REPLY_DEADLINE))
            .await
        else {
            continue;
        };
        // `NotConnected`/`Disconnected`: the pipe blinked and the reply is lost; the stub answers
        // every request still without a reply when the client resyncs (design §12b.2).
        if matches!(error, RpcError::Timeout(_)) {
            // The budget stayed full: end this request with a reply that bypasses it.
            let failed = handler::error_message(&msg, &id, OPERATION_FAILED_REASON);
            let _ = hub.notify_lossless_close(
                "library.reply",
                &json!({"socketId": socket, "message": failed}),
            );
        }
        return;
    }
}

impl Service for Library {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        if !ATTACHED.swap(true, Ordering::SeqCst) {
            println!("pa-services: {NAME} attached");
        }
        let answer = match method {
            "handle" => self.handle(&params),
            "socketClosed" => {
                if let Some(socket) = params.get("socketId").and_then(Value::as_str) {
                    self.tasks.close_socket(socket);
                }
                Ok(Value::Null)
            }
            "resolveProof" => return self.resolve_proof(&params),
            other => Err(RpcError::MethodNotFound(other.to_owned())),
        };
        Box::pin(async move { answer })
    }
}

/// Adds this slice's service to `registry` (the one registration path).
#[must_use]
pub fn register(registry: Registry, handles: &mut SliceHandles) -> Registry {
    let library = Arc::new(Library::new(registry.hub()));
    let closing = Arc::clone(&library);
    handles.on_generation_closed(Box::new(move |generation| {
        closing.generation_closed(generation);
        Box::pin(async {})
    }));
    registry.with(NAME, library)
}
