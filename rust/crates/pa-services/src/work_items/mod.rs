//! The `workItems` slice: one folder's work items per `namespaceDir` (task 3.7, design §12b.4.8).
//!
//! Wire (Node's stub is `server/src/rust/workItems.ts`; every method is `workItems.<name>`):
//! - `start {namespaceDir, workspacePath, herdr, prepareWorktree, replica}` loads the folder's
//!   `work-items.json` and answers its state `{version, message, archived, settings}`. It refuses
//!   `work_items_already_open` while a live instance of that folder exists, and waits at most
//!   `CLOSE_WAIT` plus a margin for a closing one before `work_items_closing`.
//! - Every command (`create` … `refreshDeliveries`) is `{namespaceDir, args, replica?}` and answers
//!   `{result, state}`; a command admitted after `dispose` answers `work_items_disposed`.
//! - `scheduleReconcile {namespaceDir, replica}` is void; `$nodeReplica {namespaceDir, version, …}`
//!   (attach and resync) answers the state and runs a pass that a dropped pipe made it skip.
//! - `dispose {namespaceDir}` runs Node's `dispose` in its synchronous part, then a close task outside
//!   the call awaits the instance's tasks and write chain, releases `rust-instance.lock` and answers
//!   `{flushed}`; a re-sent dispose joins that task, a later one reads the tombstone, an unknown
//!   folder answers `{flushed: true}`.
//! - Notifications: `state {namespaceDir, version, message, archived, settings}` after each commit
//!   (publish, then Node's change listeners) and `itemSettled {namespaceDir, item}`.
//! - Reverse calls into Node (B, `{result, replica}` where Node state may change): `submit`,
//!   `openChat`, `park`, `wake`, `setLiveRunnerLimits`, `prepareWorktree`, `judge` and
//!   `judgeCancel` (the judge runner's options live in Node, see the task's Decision).
//!
//! Scope of what this slice creates: an instance per `namespaceDir`, tagged with the Node generation
//! that started it (a generation's end closes its instances as `dispose` does); a tombstone per
//! `(generation, namespaceDir)` until the next `start`; one `rust-instance.lock` share per instance.
//! Nothing is per socket.

mod fs_sources;
mod instance;
mod mcp;
mod ports;
mod publish;
mod real_ports;
mod reply;
mod service;
mod squad_link;

pub use real_ports::free_memory_bytes;
pub(crate) use real_ports::{WorkItemsEvent, random_uuid};
pub(crate) use squad_link::{SquadLink, WorkItemsView};

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError};
use std::time::Duration;

use pa_rpc::{BoxFuture, Hub, Registry, RpcError, Service};
use serde_json::{Value, json};

use crate::herdr::{self, Herdr};
use crate::ledger::{self, Ledger};
use crate::runners::{self, Runners};
use crate::slices::{CLOSE_WAIT, SliceHandles};
use instance::{Instance, StartInput};

/// The slice name: RPC prefix and `PIXEL_AGENTS_RUST_SERVICES` token.
pub const NAME: &str = "workItems";

/// The evidence line the contract tests look for (design §12b.7).
const ATTACHED_LINE: &str = "pa-services: workItems attached";

/// How long `start` waits past `CLOSE_WAIT` for a closing instance of its folder (§12b.4.8 (6)).
const START_MARGIN: Duration = Duration::from_secs(5);

/// Every command the stub sends; each takes `{namespaceDir, args, replica?}`.
const COMMANDS: [&str; 19] = [
    "create",
    "createWorkItems",
    "assign",
    "followUp",
    "mark",
    "pushToCloud",
    "pullCloud",
    "closeCloudIssue",
    "cancel",
    "note",
    "judgeAgain",
    "cleanWorktree",
    "setDependencies",
    "setRole",
    "setSettings",
    "restore",
    "checkClaude",
    "reconcileNow",
    "refreshDeliveries",
];

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn ready(answer: Result<Value, RpcError>) -> BoxFuture<Result<Value, RpcError>> {
    Box::pin(async move { answer })
}

/// A refusal as the `CompanyError` Node throws.
pub(crate) fn company(code: &str, message: impl Into<String>) -> RpcError {
    RpcError::service("CompanyError", Some(code), message)
}

/// What one folder's slot holds.
enum Slot {
    Live(Arc<Instance>),
    /// Node's dispose ran; the close task still awaits the instance's work.
    Closing(Arc<Instance>),
    /// The close ended: its answer for a re-sent dispose of that generation.
    Ended {
        generation: u64,
        flushed: bool,
    },
}

/// Folders by `namespaceDir`, and the generations already closed.
#[derive(Default)]
pub(crate) struct Folders {
    slots: Mutex<HashMap<String, Slot>>,
    closed: Mutex<BTreeSet<u64>>,
}

/// The slices work items require, as their registrations published them.
#[derive(Clone)]
pub(crate) struct Deps {
    pub herdr: Option<Arc<Herdr>>,
    pub ledger: Option<Arc<Ledger>>,
    pub runners: Option<Arc<Runners>>,
}

/// The work items service; it lives as long as the host and serves each Node in turn.
pub struct WorkItems {
    hub: Hub,
    deps: Deps,
    folders: Arc<Folders>,
}

impl WorkItems {
    /// The generation of the connected peer, unless it has none or has closed.
    fn generation(&self) -> Result<u64, RpcError> {
        let generation = self.hub.generation().ok_or(RpcError::NotConnected)?;
        if lock(&self.folders.closed).contains(&generation) {
            return Err(RpcError::NotConnected);
        }
        Ok(generation)
    }

    /// The live instance of `dir` for `generation`, if any.
    fn live(&self, dir: &str, generation: u64) -> Option<Arc<Instance>> {
        match lock(&self.folders.slots).get(dir) {
            Some(Slot::Live(instance)) if instance.generation() == generation => {
                Some(Arc::clone(instance))
            }
            _ => None,
        }
    }

    fn dispatch(
        &self,
        method: &str,
        params: &Value,
    ) -> Result<BoxFuture<Result<Value, RpcError>>, RpcError> {
        let generation = self.generation()?;
        let dir = params["namespaceDir"]
            .as_str()
            .ok_or_else(|| RpcError::InvalidParams(format!("{NAME} calls take {{namespaceDir}}")))?
            .to_owned();
        Ok(match method {
            "start" => self.start(generation, dir, params),
            "dispose" => self.dispose(generation, &dir),
            "scheduleReconcile" => {
                if let Some(instance) = self.live(&dir, generation) {
                    instance.apply_replica(&params["replica"]);
                    instance.schedule_reconcile();
                }
                ready(Ok(Value::Null))
            }
            "$nodeReplica" => match self.live(&dir, generation) {
                Some(instance) => {
                    instance.apply_replica(params);
                    let after = params["settledAfter"].as_u64().unwrap_or(0);
                    // Read before the resume: what the resumed timers and pass settle goes out as
                    // frames of its own, which Node takes in any order around this answer.
                    let state = instance.resync_state(after);
                    instance.resume();
                    ready(Ok(state))
                }
                None => ready(Ok(Value::Null)),
            },
            member if COMMANDS.contains(&member) => {
                let live = self.live(&dir, generation).filter(|i| !i.is_disposed());
                if live.is_none() && member == "reconcileNow" {
                    // Node's reconcileNow after dispose answers at once without a pass (§12b.4.8 (1)).
                    return Ok(ready(Ok(json!({ "result": null }))));
                }
                let Some(instance) = live else {
                    return Ok(ready(Err(company(
                        "work_items_disposed",
                        "Việc của thư mục này đã đóng.",
                    ))));
                };
                if let Some(replica) = params.get("replica") {
                    instance.apply_replica(replica);
                }
                let args = match params.get("args") {
                    Some(Value::Array(args)) => args.clone(),
                    _ => Vec::new(),
                };
                instance.command(member, args)
            }
            other => return Err(RpcError::MethodNotFound(format!("{NAME}.{other}"))),
        })
    }

    /// `start`: a live folder is refused, a closing one is awaited a bounded time, then retried once.
    fn start(
        &self,
        generation: u64,
        dir: String,
        params: &Value,
    ) -> BoxFuture<Result<Value, RpcError>> {
        let input = match StartInput::parse(params) {
            Ok(input) => input,
            Err(error) => return ready(Err(error)),
        };
        let closing = match lock(&self.folders.slots).get(&dir) {
            Some(Slot::Live(_)) => {
                return ready(Err(company(
                    "work_items_already_open",
                    "Việc của thư mục này đang mở.",
                )));
            }
            Some(Slot::Closing(instance)) => Some(instance.closed()),
            _ => None,
        };
        let (hub, deps, folders) = (
            self.hub.clone(),
            self.deps.clone(),
            Arc::clone(&self.folders),
        );
        Box::pin(async move {
            if let Some(mut closed) = closing {
                let _ = tokio::time::timeout(
                    CLOSE_WAIT + START_MARGIN,
                    closed.wait_for(Option::is_some),
                )
                .await;
            }
            let share = instance::share_folder(&dir).await?;
            let instance = Instance::open(&folders, hub, deps, generation, dir, input, share)?;
            instance.load(&folders).await
        })
    }

    /// `dispose`: Node's dispose now; the answer once the close task ended.
    fn dispose(&self, generation: u64, dir: &str) -> BoxFuture<Result<Value, RpcError>> {
        let closed = {
            let mut slots = lock(&self.folders.slots);
            match slots.get(dir) {
                Some(Slot::Live(instance) | Slot::Closing(instance))
                    if instance.generation() == generation =>
                {
                    let instance = Arc::clone(instance);
                    instance::begin_close(&self.folders, &mut slots, &instance)
                }
                Some(Slot::Ended {
                    generation: ended,
                    flushed,
                }) if *ended == generation => {
                    return ready(Ok(json!({ "flushed": *flushed })));
                }
                _ => return ready(Ok(json!({ "flushed": true }))),
            }
        };
        Box::pin(async move { Ok(json!({ "flushed": instance::flushed(closed).await })) })
    }

    /// A Node generation ended: its folders close as `dispose` closes them.
    fn close_generation(&self, generation: u64) -> BoxFuture<()> {
        lock(&self.folders.closed).insert(generation);
        let waits: Vec<_> = {
            let mut slots = lock(&self.folders.slots);
            let ours: Vec<Arc<Instance>> = slots
                .values()
                .filter_map(|slot| match slot {
                    Slot::Live(instance) | Slot::Closing(instance)
                        if instance.generation() == generation =>
                    {
                        Some(Arc::clone(instance))
                    }
                    _ => None,
                })
                .collect();
            ours.iter()
                .map(|instance| instance::begin_close(&self.folders, &mut slots, instance))
                .collect()
        };
        Box::pin(async move {
            for closed in waits {
                instance::flushed(closed).await;
            }
        })
    }
}

impl Service for WorkItems {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        static ATTACHED: Once = Once::new();
        ATTACHED.call_once(|| {
            // The host's stdout may be closed; the line is evidence, not a duty.
            use std::io::Write as _;
            let _ = writeln!(std::io::stdout(), "{ATTACHED_LINE}");
        });
        match self.dispatch(method, &params) {
            Ok(future) => future,
            Err(error) => ready(Err(error)),
        }
    }
}

/// Adds this slice's service to `registry` (the one registration path) and closes a generation's
/// folders when that Node child ends.
#[must_use]
pub fn register(registry: Registry, handles: &mut SliceHandles) -> Registry {
    let service = Arc::new(WorkItems {
        hub: registry.hub(),
        deps: Deps {
            herdr: handles.get::<Herdr>(herdr::NAME),
            ledger: handles.get::<Ledger>(ledger::NAME),
            runners: handles.get::<Runners>(runners::NAME),
        },
        folders: Arc::default(),
    });
    let closing = Arc::clone(&service);
    handles.on_generation_closed(Box::new(move |generation| {
        closing.close_generation(generation)
    }));
    // The squad of each folder reaches its work items in process (task 3.8).
    handles.insert(NAME, Arc::clone(&service));
    registry.with(NAME, service)
}
