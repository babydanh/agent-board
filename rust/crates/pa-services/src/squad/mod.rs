//! The `squad` slice: one folder's squad per `namespaceDir` (task 3.8, design §12b.4.9).
//!
//! Wire (Node's stub is `server/src/rust/squad.ts`; every method is `squad.<name>`):
//! - `start {namespaceDir, workspacePath, herdr, replica?}` loads the folder's `squad-runs.json` and
//!   answers its state `{version, message}`. The folder's work items must be live in this host: the
//!   squad reaches them in process. It refuses `squad_already_open` while a live instance of that
//!   folder exists, and waits at most `CLOSE_WAIT` plus a margin for a closing one before
//!   `squad_closing`.
//! - Every command (`request` … `close`) is `{namespaceDir, args: [command], replica?}` and answers
//!   `{result, state}`; `replica` is the work items' RR of the folder (one RR per folder, §12b.2),
//!   applied before the command. A command admitted after `dispose` answers `squad_disposed`.
//! - `$nodeReplica {namespaceDir, …replica}` (attach and resync) answers the state plus `turns`, the
//!   runs whose leader turn is in flight, and lets the leader calls a dropped pipe held go again.
//! - `dispose {namespaceDir}` runs Node's `dispose` in its synchronous part (leader turns aborted,
//!   not saved), then a close task outside the call awaits the instance's tasks and write chain,
//!   seals the saves, releases its share of `rust-instance.lock` and answers `{flushed}`; a re-sent
//!   dispose joins that task, a later one reads the tombstone, an unknown folder answers
//!   `{flushed: true}`.
//! - Notifications, in order on the one queue: `state {namespaceDir, version, message}` after each
//!   commit and `live {namespaceDir, message}` for a leader turn's progress.
//! - Reverse calls into Node (B): `leader {namespaceDir, id, runId, startedAt, prompt, keepMs}`
//!   answers `{result: {output} | {error: {shown, message}}}` (Node's leader runner; the turn's id is
//!   its key), and `leaderCancel {namespaceDir, id}`.
//!
//! Scope of what this slice creates: an instance per `namespaceDir`, tagged with the Node generation
//! that started it (a generation's end closes its instances as `dispose` does); a tombstone per
//! `(generation, namespaceDir)` until the next `start`; one `rust-instance.lock` share per instance,
//! beside the work items' share of the same folder. Nothing is per socket.

mod instance;
mod ports;
mod real_ports;
mod service;

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError};
use std::time::Duration;

use pa_rpc::{BoxFuture, Hub, Registry, RpcError, Service};
use serde_json::{Value, json};

use crate::herdr::{self, Herdr};
use crate::slices::{CLOSE_WAIT, SliceHandles};
use crate::work_items::{self, WorkItems};
use instance::{Instance, StartInput};

/// The slice name: RPC prefix and `PIXEL_AGENTS_RUST_SERVICES` token.
pub const NAME: &str = "squad";

/// The evidence line the contract tests look for (design §12b.7).
const ATTACHED_LINE: &str = "pa-services: squad attached";

/// How long `start` waits past `CLOSE_WAIT` for a closing instance of its folder (§12b.4.8 (6)).
const START_MARGIN: Duration = Duration::from_secs(5);

/// The largest state frame this slice sends. Node drops the pipe every slice shares on a frame past
/// 16M characters; a squad that grew past this bound is refused (or its notification skipped)
/// instead, so it never takes the other slices down with it.
pub(crate) const STATE_MAX_BYTES: usize = 8 * 1024 * 1024;

/// `state` if it fits in [`STATE_MAX_BYTES`] once serialized, else `squad_state_too_large`.
pub(crate) fn bounded_state(state: Value) -> Result<Value, RpcError> {
    let size = serde_json::to_vec(&state).map_or(usize::MAX, |bytes| bytes.len());
    if size > STATE_MAX_BYTES {
        return Err(company(
            "squad_state_too_large",
            "Dữ liệu đội của thư mục này quá lớn để gửi về board.",
        ));
    }
    Ok(state)
}

/// Every command the stub sends; each takes `{namespaceDir, args: [command], replica?}`.
const COMMANDS: [&str; 8] = [
    "request", "approve", "dismiss", "retry", "cancel", "remove", "reply", "close",
];

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn ready(answer: Result<Value, RpcError>) -> BoxFuture<Result<Value, RpcError>> {
    Box::pin(async move { answer })
}

/// A refusal as the `CompanyError` Node throws.
fn company(code: &str, message: impl Into<String>) -> RpcError {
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
struct Folders {
    slots: Mutex<HashMap<String, Slot>>,
    closed: Mutex<BTreeSet<u64>>,
}

/// The slices the squad requires, as their registrations published them.
#[derive(Clone)]
struct Deps {
    herdr: Option<Arc<Herdr>>,
    work_items: Option<Arc<WorkItems>>,
}

/// The squad service; it lives as long as the host and serves each Node in turn.
pub struct Squad {
    hub: Hub,
    deps: Deps,
    folders: Arc<Folders>,
}

impl Squad {
    /// The generation of the connected peer, unless it has none or has closed.
    fn generation(&self) -> Result<u64, RpcError> {
        let generation = self.hub.generation().ok_or(RpcError::NotConnected)?;
        if lock(&self.folders.closed).contains(&generation) {
            return Err(RpcError::NotConnected);
        }
        Ok(generation)
    }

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
            "$nodeReplica" => match self.live(&dir, generation) {
                Some(instance) => {
                    instance.apply_replica(params);
                    let state = instance.resync_state();
                    instance.resume();
                    ready(bounded_state(state))
                }
                None => ready(Ok(Value::Null)),
            },
            member if COMMANDS.contains(&member) => {
                let Some(instance) = self.live(&dir, generation).filter(|i| !i.is_disposed())
                else {
                    return Ok(ready(Err(company(
                        "squad_disposed",
                        "Đội của thư mục này đã đóng.",
                    ))));
                };
                if let Some(replica) = params.get("replica") {
                    instance.apply_replica(replica);
                }
                let command = params["args"].get(0).cloned().unwrap_or(Value::Null);
                instance.command(member, command)
            }
            other => return Err(RpcError::MethodNotFound(format!("{NAME}.{other}"))),
        })
    }

    /// `start`: a live folder is refused, a closing one is awaited a bounded time.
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
            Some(Slot::Live(_)) => return ready(Err(instance::already_open())),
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
            let link = deps
                .work_items
                .as_ref()
                .and_then(|work_items| work_items.squad_link(&dir, generation))
                .ok_or_else(|| company("squad_no_work_items", "Việc của thư mục này chưa mở."))?;
            let share = instance::share_folder(&dir).await?;
            let instance =
                Instance::open(&folders, hub, &deps, generation, dir, input, link, share)?;
            instance.load(&folders).await.and_then(bounded_state)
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

impl Service for Squad {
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
    let service = Arc::new(Squad {
        hub: registry.hub(),
        deps: Deps {
            herdr: handles.get::<Herdr>(herdr::NAME),
            work_items: handles.get::<WorkItems>(work_items::NAME),
        },
        folders: Arc::default(),
    });
    let closing = Arc::clone(&service);
    handles.on_generation_closed(Box::new(move |generation| {
        closing.close_generation(generation)
    }));
    registry.with(NAME, service)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{STATE_MAX_BYTES, bounded_state};

    #[test]
    fn a_state_within_the_bound_should_go_out_as_it_is() {
        let state = json!({ "version": 1, "message": { "runs": [] } });
        assert_eq!(bounded_state(state.clone()), Ok(state));
    }

    #[test]
    fn a_state_past_the_bound_should_be_refused_instead_of_sent() {
        let state = json!({ "version": 1, "message": { "runs": ["x".repeat(STATE_MAX_BYTES)] } });
        let refused = bounded_state(state).map_err(|error| format!("{error:?}"));
        assert!(
            refused
                .as_ref()
                .is_err_and(|error| error.contains("squad_state_too_large")),
            "{refused:?}"
        );
    }
}
