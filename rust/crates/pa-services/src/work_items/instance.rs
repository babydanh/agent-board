//! One folder's instance: its service, its Node replica, its lock share and its close (§12b.4.8).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use pa_rpc::{BoxFuture, Hub, RpcError};
use serde_json::{Value, json};
use tokio::sync::watch;

use super::real_ports::RealPorts;
use super::service::WorkItemService;
use super::{Deps, Folders, Slot, company, lock};
use crate::slices::{FolderLock, FolderLockShare};

/// Bytes of settle frames one resync answer carries; Node asks again for the rest. Far below the
/// 16 Mi characters Node accepts in one line (`rpcClient.ts`), whatever the state adds.
const SETTLED_REPLY_MAX_BYTES: usize = 4 * 1024 * 1024;

/// What `start` carries besides `namespaceDir`.
pub(super) struct StartInput {
    pub workspace_path: String,
    /// Whether Node has a herdr link (absent: herdr assignees are refused, as in Node).
    pub herdr: bool,
    /// Whether Node has a `prepareWorktree` hook.
    pub prepare_worktree: bool,
    pub replica: Value,
}

impl StartInput {
    pub(super) fn parse(params: &Value) -> Result<Self, RpcError> {
        let workspace_path = params["workspacePath"]
            .as_str()
            .ok_or_else(|| RpcError::InvalidParams("start takes {workspacePath}".to_owned()))?;
        Ok(Self {
            workspace_path: workspace_path.to_owned(),
            herdr: params["herdr"].as_bool().unwrap_or(false),
            prepare_worktree: params["prepareWorktree"].as_bool().unwrap_or(false),
            replica: params["replica"].clone(),
        })
    }
}

/// One folder's work items, tagged with the Node generation that started it.
pub(super) struct Instance {
    generation: u64,
    dir: String,
    ports: Arc<RealPorts>,
    service: Arc<WorkItemService>,
    disposed: AtomicBool,
    share: Mutex<Option<FolderLockShare>>,
    /// `Some(flushed)` once the close task ended.
    closed: watch::Sender<Option<bool>>,
}

impl Instance {
    /// A new live instance in `dir`'s slot, holding a share of the folder's lock.
    pub(super) fn open(
        folders: &Folders,
        hub: Hub,
        deps: Deps,
        generation: u64,
        dir: String,
        input: StartInput,
        share: FolderLockShare,
    ) -> Result<Arc<Self>, RpcError> {
        let mut slots = lock(&folders.slots);
        // A generation that closed while this start waited creates nothing (checked under the slots
        // lock, which `close_generation` takes after marking the generation closed).
        if lock(&folders.closed).contains(&generation) {
            return Err(RpcError::NotConnected);
        }
        match slots.get(&dir) {
            Some(Slot::Live(_)) => {
                return Err(company(
                    "work_items_already_open",
                    "Việc của thư mục này đang mở.",
                ));
            }
            Some(Slot::Closing(_)) => return Err(closing_error()),
            _ => {}
        }
        let runners = deps.runners.clone();
        let ports = RealPorts::new(hub, deps, generation, &dir, &input);
        ports.apply_replica(generation, &input.replica);
        let service = WorkItemService::new(input.workspace_path, Arc::clone(&ports) as _);
        let instance = Arc::new(Self {
            generation,
            dir: dir.clone(),
            ports,
            service,
            disposed: AtomicBool::new(false),
            share: Mutex::new(Some(share)),
            closed: watch::Sender::new(None),
        });
        instance.ports.bind(Arc::downgrade(&instance.service));
        slots.insert(dir, Slot::Live(Arc::clone(&instance)));
        drop(slots);
        if let Some(runners) = runners {
            // This folder's Claude Code and agy runs are the Rust runners' from now on (printed
            // outside the folders' lock: a write to stdout may block).
            runners.note_attached();
        }
        Ok(instance)
    }

    /// Loads the folder's file and answers its state; a failed load gives the folder back.
    pub(super) async fn load(self: Arc<Self>, folders: &Folders) -> Result<Value, RpcError> {
        if let Err(error) = self.service.load().await {
            let mut slots = lock(&folders.slots);
            if matches!(slots.get(&self.dir), Some(Slot::Live(live)) if Arc::ptr_eq(live, &self)) {
                slots.remove(&self.dir);
            }
            self.service.dispose();
            self.release();
            return Err(error);
        }
        Ok(self.state())
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn is_disposed(&self) -> bool {
        self.disposed.load(Ordering::SeqCst)
    }

    /// Applies a replica Node sent (synchronous part of the call, §12b.2 RR).
    pub(super) fn apply_replica(&self, replica: &Value) {
        self.ports.apply_replica(self.generation, replica);
    }

    /// A pass, unless no peer of this generation is connected (then one runs at the resync).
    pub(super) fn schedule_reconcile(&self) {
        if self.is_disposed() {
            return;
        }
        self.ports.trigger(&self.service);
    }

    /// The resync after a reconnect: a pass the dropped pipe made the instance skip runs now.
    pub(super) fn resume(&self) {
        if !self.is_disposed() {
            self.ports.resume(&self.service);
        }
    }

    /// `{version, message, archived, settings}`.
    pub(super) fn state(&self) -> Value {
        self.service.state_with(|| self.ports.version())
    }

    /// The resync answer: the state plus the settle frames newer than `after` (`{seq, item}`, oldest
    /// first), at most `SETTLED_REPLY_MAX_BYTES` of them; `settledMore` when more are kept;
    /// `settledOldest` the oldest seq kept (frames before it are gone for good).
    pub(super) fn resync_state(&self, after: u64) -> Value {
        let mut state = self.state();
        let (frames, more) = self.ports.settled_frames(after, SETTLED_REPLY_MAX_BYTES);
        state["settled"] = frames;
        state["settledMore"] = json!(more);
        state["settledOldest"] = json!(self.ports.settled_oldest());
        state
    }

    /// One command; its answer carries the state it left. It starts now, in arrival order, and runs
    /// to its end even if the caller goes away (see `WorkItemService::call_then`).
    pub(super) fn command(
        self: Arc<Self>,
        member: &str,
        args: Vec<Value>,
    ) -> BoxFuture<Result<Value, RpcError>> {
        let me = Arc::clone(&self);
        self.service.call_then(
            member,
            args,
            move |result| json!({ "result": result, "state": me.state() }),
        )
    }

    /// Changes and settles for the folder's squad (task 3.8).
    pub(super) fn squad_subscribe(
        &self,
    ) -> tokio::sync::mpsc::UnboundedReceiver<super::real_ports::WorkItemsEvent> {
        self.ports.squad_subscribe()
    }

    /// The squad's compact proposals (task 3.8).
    pub(super) fn set_squad_compact(&self, ids: std::collections::HashSet<String>) {
        self.ports.set_squad_compact(ids);
    }

    /// The coordinator's sessions with their code and name (task 3.8).
    pub(super) fn squad_sessions(&self) -> Vec<(String, String, String, String)> {
        self.ports.squad_sessions()
    }

    pub(super) fn closed(&self) -> watch::Receiver<Option<bool>> {
        self.closed.subscribe()
    }

    fn release(&self) {
        drop(lock(&self.share).take());
    }
}

/// Takes a share of `dir`'s `rust-instance.lock` off the runtime threads (the first share creates
/// the file). A file another live process holds means that process still saves this folder.
pub(super) async fn share_folder(dir: &str) -> Result<FolderLockShare, RpcError> {
    let path = std::path::PathBuf::from(dir);
    match tokio::task::spawn_blocking(move || FolderLock::share(&path)).await {
        Ok(Ok(share)) => Ok(share),
        _ => Err(closing_error()),
    }
}

fn closing_error() -> RpcError {
    company(
        "work_items_closing",
        "Thư mục này vẫn đang lưu việc. Thử mở lại sau, hoặc khởi động lại bảng nếu vẫn vậy.",
    )
}

/// Node's dispose in the caller's synchronous part, then (once) the close task outside the call:
/// it awaits the instance's work and write chain, gives the lock share back and leaves a tombstone.
pub(super) fn begin_close(
    folders: &Arc<Folders>,
    slots: &mut MutexGuard<'_, std::collections::HashMap<String, Slot>>,
    instance: &Arc<Instance>,
) -> watch::Receiver<Option<bool>> {
    let receiver = instance.closed();
    if instance.disposed.swap(true, Ordering::SeqCst) {
        return receiver;
    }
    instance.service.dispose();
    instance.ports.dispose();
    if let Some(share) = lock(&instance.share).as_ref() {
        share.closing();
    }
    slots.insert(instance.dir.clone(), Slot::Closing(Arc::clone(instance)));
    let (folders, instance) = (Arc::clone(folders), Arc::clone(instance));
    // Spawned, not tied to the call: a peer that leaves cannot abort the close.
    tokio::spawn(async move {
        let flushed = instance.service.idle().await;
        instance.release();
        {
            let mut slots = lock(&folders.slots);
            if matches!(slots.get(&instance.dir), Some(Slot::Closing(c)) if Arc::ptr_eq(c, &instance))
            {
                slots.insert(
                    instance.dir.clone(),
                    Slot::Ended {
                        generation: instance.generation,
                        flushed,
                    },
                );
            }
        }
        instance.closed.send_replace(Some(flushed));
    });
    receiver
}

/// The close's answer once it ended.
pub(super) async fn flushed(mut closed: watch::Receiver<Option<bool>>) -> bool {
    match closed.wait_for(Option::is_some).await {
        Ok(value) => value.unwrap_or(true),
        // The sender lives in the instance, which the close task holds until it sent.
        Err(_) => true,
    }
}
