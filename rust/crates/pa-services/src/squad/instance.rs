//! One folder's squad instance: its service, its ports, its lock share and its close (§12b.4.8).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use pa_rpc::{BoxFuture, Hub, RpcError};
use serde_json::{Value, json};
use tokio::sync::watch;

use super::real_ports::RealPorts;
use super::service::SquadService;
use super::{Deps, Folders, Slot, company, lock};
use crate::slices::{FolderLock, FolderLockShare};
use crate::work_items::SquadLink;

/// What `start` carries besides `namespaceDir`.
pub(super) struct StartInput {
    pub workspace_path: String,
    /// Whether Node has a herdr link (absent: the team has omp sessions only, as in Node).
    pub herdr: bool,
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
            replica: params["replica"].clone(),
        })
    }
}

pub(super) fn already_open() -> RpcError {
    company("squad_already_open", "Đội của thư mục này đang mở.")
}

fn closing_error() -> RpcError {
    company(
        "squad_closing",
        "Thư mục này vẫn đang lưu đội. Thử mở lại sau, hoặc khởi động lại bảng nếu vẫn vậy.",
    )
}

/// One folder's squad, tagged with the Node generation that started it.
pub(super) struct Instance {
    generation: u64,
    dir: String,
    ports: Arc<RealPorts>,
    service: Arc<SquadService>,
    disposed: AtomicBool,
    share: Mutex<Option<FolderLockShare>>,
    /// `Some(flushed)` once the close task ended.
    closed: watch::Sender<Option<bool>>,
}

impl Instance {
    /// A new live instance in `dir`'s slot, holding a share of the folder's lock.
    #[allow(clippy::too_many_arguments, reason = "one start's inputs, passed once")]
    pub(super) fn open(
        folders: &Folders,
        hub: Hub,
        deps: &Deps,
        generation: u64,
        dir: String,
        input: StartInput,
        link: SquadLink,
        share: FolderLockShare,
    ) -> Result<Arc<Self>, RpcError> {
        let mut slots = lock(&folders.slots);
        // A generation that closed while this start waited creates nothing.
        if lock(&folders.closed).contains(&generation) {
            return Err(RpcError::NotConnected);
        }
        match slots.get(&dir) {
            Some(Slot::Live(_)) => return Err(already_open()),
            Some(Slot::Closing(_)) => return Err(closing_error()),
            _ => {}
        }
        link.apply_replica(&input.replica);
        let herdr = deps.herdr.clone().filter(|_| input.herdr);
        let events = link.subscribe();
        let ports = RealPorts::new(hub, generation, &dir, &input.workspace_path, herdr, link);
        let service = SquadService::new(input.workspace_path, Arc::clone(&ports) as _);
        service.listen(events);
        let instance = Arc::new(Self {
            generation,
            dir: dir.clone(),
            ports,
            service,
            disposed: AtomicBool::new(false),
            share: Mutex::new(Some(share)),
            closed: watch::Sender::new(None),
        });
        slots.insert(dir, Slot::Live(Arc::clone(&instance)));
        Ok(instance)
    }

    /// Loads the folder's file and answers its state; a failed load gives the folder back.
    pub(super) async fn load(self: Arc<Self>, folders: &Folders) -> Result<Value, RpcError> {
        if let Err(error) = self.service.load_tracked().await {
            let mut slots = lock(&folders.slots);
            if matches!(slots.get(&self.dir), Some(Slot::Live(live)) if Arc::ptr_eq(live, &self)) {
                slots.remove(&self.dir);
            }
            drop(slots);
            self.service.dispose();
            self.ports.dispose();
            self.release();
            return Err(error.into());
        }
        Ok(self.service.state())
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn is_disposed(&self) -> bool {
        self.disposed.load(Ordering::SeqCst)
    }

    /// Applies the work items' replica a call carried (synchronous part of the call, §12b.2 RR).
    pub(super) fn apply_replica(&self, replica: &Value) {
        self.ports.apply_replica(replica);
    }

    /// The resync after a reconnect: leader calls a dropped pipe held are sent again.
    pub(super) fn resume(&self) {
        self.ports.resume();
    }

    /// `{version, message, turns}`.
    pub(super) fn resync_state(&self) -> Value {
        self.service.resync_state()
    }

    /// One command; its answer carries the state it left.
    pub(super) fn command(
        self: Arc<Self>,
        member: &str,
        command: Value,
    ) -> BoxFuture<Result<Value, RpcError>> {
        let me = Arc::clone(&self);
        self.service.call_then(member, command, move |result| {
            // A state past the frame bound is left out: the stub keeps its last one.
            let mut answer = json!({ "result": result });
            if let Ok(state) = super::bounded_state(me.service.state()) {
                answer["state"] = state;
            }
            answer
        })
    }

    pub(super) fn closed(&self) -> watch::Receiver<Option<bool>> {
        self.closed.subscribe()
    }

    fn release(&self) {
        drop(lock(&self.share).take());
    }
}

/// Takes a share of `dir`'s `rust-instance.lock` off the runtime threads.
pub(super) async fn share_folder(dir: &str) -> Result<FolderLockShare, RpcError> {
    let path = std::path::PathBuf::from(dir);
    match tokio::task::spawn_blocking(move || FolderLock::share(&path)).await {
        Ok(Ok(share)) => Ok(share),
        _ => Err(closing_error()),
    }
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
        Err(_) => true,
    }
}
