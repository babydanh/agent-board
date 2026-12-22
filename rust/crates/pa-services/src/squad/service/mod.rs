//! The squad service: Node's `SquadService` (`squadService.ts`) on the `SquadPorts` trait.
//!
//! One service owns one folder's squad runs. Commands, leader turns and work item events go through
//! one state behind a mutex that is never held across an await. A command runs up to its first await
//! in the call (so commands change the state in the order they arrive); the rest, every leader turn
//! and every save run as tracked tasks, so close can wait for all of them.
//!
//! Deviations from Node, each kept as close to it as the port allows:
//! - The leader turn runs in Node (a reverse call); a turn whose answer a dropped pipe and a close
//!   left unknown is dropped, as Node drops a turn in flight at dispose.
//! - The work items' change and settle listeners are heard through a queue, in the order the work
//!   items told them, shortly after rather than inside their commit.
//! - A run is found by its id after an await, where Node compares object identity.

mod commands;
mod tasks;
mod turns;

#[cfg(test)]
mod fake;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::task::{Context, Poll, Waker};

use pa_domain::company::squad::model::{
    SQUAD_RUNS_KEEP, SquadCatalog, SquadFile, StoredSquadRun, squad_progress, to_wire_run,
};
use pa_domain::company::work_items::model::status_name;
use pa_protocol::messages::{CompanySquadMessage, SquadRunStatus, WorkItem};
use pa_rpc::{BoxFuture, RpcError};
use serde_json::{Value, json};
use tokio::sync::{oneshot, watch};

use super::lock;
use super::ports::{Abort, SquadPorts};
use crate::work_items::{WorkItemsEvent, WorkItemsView};
use tasks::{Tracker, Writer};

/// Answers to recent commands kept, so a resent command is answered without repeating its work.
const REQUEST_MEMORY_MAX: usize = 256;
/// Settled work items remembered, so one settle starts one leader turn; the oldest fall off.
const SETTLE_MEMORY_MAX: usize = 512;

/// Vietnamese refusals and notices the board shows (Node's `MESSAGE`).
mod message {
    pub(super) const NO_MEMBERS: &str =
        "Chưa có thành viên nào trong thư mục này để đội trưởng giao việc.";
    pub(super) const NOT_FOUND: &str = "Không tìm thấy đội đó.";
    pub(super) const PROPOSAL_NOT_FOUND: &str = "Không tìm thấy đề xuất đó.";
    pub(super) const NOT_RETRYABLE: &str = "Đội này không ở trạng thái cần thử lại.";
    pub(super) const PROPOSAL_DISMISSED: &str = "Đề xuất này đã bỏ.";
    pub(super) const PROPOSAL_APPROVED: &str = "Đề xuất này đã duyệt, không bỏ được.";
    pub(super) const SAVE_FAILED: &str = "Không lưu được đội. Thử lại sau.";
    /// The squad module's own refusal after dispose (`squad/mod.rs`).
    pub(super) const DISPOSED: &str = "Đội của thư mục này đã đóng.";
    pub(super) const INTERRUPTED: &str =
        "Đội trưởng bị gián đoạn khi board tắt. Thử lại để hỏi lại.";
    pub(super) const RETRIED: &str = "Thử lại.";
    pub(super) const DONE_DEFAULT: &str = "Đội đã xong.";
    pub(super) const COMPACT_PLANNED: &str =
        "Đã chia việc. Mỗi phiên tự làm việc của mình tới hết; đội trưởng không được hỏi lại.";
    pub(super) const UNKNOWN_ERROR: &str = "lỗi không rõ";
    pub(super) const REQUEST_SHAPE: &str = "Yêu cầu đội cần đúng một trong hai: nội dung, hoặc việc đã xong để hỏi đội trưởng bước tiếp.";
    pub(super) const ITEM_NOT_FOUND: &str = "Không tìm thấy việc đó.";
    pub(super) const ITEM_NOT_REVIEWABLE: &str =
        "Chỉ hỏi đội trưởng bước tiếp từ việc đã xong (đang chờ duyệt) và không thuộc đội nào.";
    pub(super) const CANCEL_NOT_ACTIVE: &str = "Chỉ huỷ được lượt chưa kết thúc.";
    pub(super) const CANCELLED: &str =
        "Đã huỷ lượt. Các việc đã tạo từ đề xuất được duyệt vẫn tiếp tục.";
    pub(super) const REPLY_NOT_ALLOWED: &str = "Chỉ trả lời được đội gọn đang chờ bạn.";
    pub(super) const CLOSE_NOT_ALLOWED: &str = "Chỉ đóng được bản tổng kết của đội gọn đã xong.";
    pub(super) const REMOVE_NOT_FINISHED: &str = "Hãy huỷ lượt này trước khi xoá.";
}

/// A refusal as the `CompanyError` Node throws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Refusal {
    pub code: String,
    pub message: String,
}

pub(super) type Res<T> = Result<T, Refusal>;

pub(super) fn refuse<T>(code: &str, message: impl Into<String>) -> Res<T> {
    Err(Refusal {
        code: code.to_owned(),
        message: message.into(),
    })
}

impl From<Refusal> for RpcError {
    fn from(refusal: Refusal) -> Self {
        super::company(&refusal.code, refusal.message)
    }
}

/// Finished runs: they can be pruned and hold no turn.
fn is_finished(status: SquadRunStatus) -> bool {
    matches!(
        status,
        SquadRunStatus::Done | SquadRunStatus::Dismissed | SquadRunStatus::Stopped
    )
}

/// What never changes for one service, and its tasks.
struct Core {
    me: Weak<SquadService>,
    ports: Arc<dyn SquadPorts>,
    workspace_path: String,
    folder_name: String,
    track: Arc<Tracker>,
    writer: Arc<Writer>,
    disposed: AtomicBool,
    /// Set at dispose: the work item listener stops.
    stopped: watch::Sender<bool>,
}

/// An approval in flight: its outcome once it ended.
type Approval = watch::Receiver<Option<Res<()>>>;

/// The folder's runs and the memories Node keeps beside them.
struct State {
    runs: Vec<StoredSquadRun>,
    revision: i64,
    /// Numbers the state messages; the command answers carry it.
    version: u64,
    answers: VecDeque<(String, String)>,
    approvals: HashMap<String, Approval>,
    settles: VecDeque<String>,
    /// One async lock per run: its leader turns run one after another.
    turn_locks: HashMap<String, Arc<tokio::sync::Mutex<()>>>,
    /// Leader turns in flight, by run.
    controllers: HashMap<String, Abort>,
}

/// One folder's squad runs.
pub(crate) struct SquadService {
    core: Arc<Core>,
    st: Mutex<State>,
}

impl SquadService {
    /// A service for one folder; call `load` before any command.
    pub(crate) fn new(workspace_path: String, ports: Arc<dyn SquadPorts>) -> Arc<Self> {
        let folder_name = folder_name(&workspace_path);
        Arc::new_cyclic(|me| Self {
            core: Arc::new(Core {
                me: me.clone(),
                ports,
                workspace_path,
                folder_name,
                track: Tracker::new(),
                writer: Writer::new(),
                disposed: AtomicBool::new(false),
                stopped: watch::Sender::new(false),
            }),
            st: Mutex::new(State {
                runs: Vec::new(),
                revision: 0,
                version: 0,
                answers: VecDeque::new(),
                approvals: HashMap::new(),
                settles: VecDeque::new(),
                turn_locks: HashMap::new(),
                controllers: HashMap::new(),
            }),
        })
    }

    fn st(&self) -> MutexGuard<'_, State> {
        lock(&self.st)
    }

    fn this(&self) -> Option<Arc<Self>> {
        self.core.me.upgrade()
    }

    fn is_disposed(&self) -> bool {
        self.core.disposed.load(Ordering::SeqCst)
    }

    /// Reads the folder's file. A turn in flight when the board stopped is marked so it can be
    /// retried.
    pub(crate) async fn load(&self) -> Res<()> {
        let parsed = self
            .core
            .ports
            .load()
            .await
            .or_else(|error| refuse("company_command_failed", error))?;
        let mut st = self.st();
        st.revision = parsed.file.revision;
        st.runs = parsed.file.runs;
        let at = self.iso();
        let mut interrupted = false;
        for run in &mut st.runs {
            let pending = run.status == SquadRunStatus::Working && !run.pending_reviews.is_empty();
            if run.status == SquadRunStatus::Planning || pending {
                turns::set_failed(run, message::INTERRUPTED, &at);
                interrupted = true;
            }
        }
        if interrupted {
            self.commit(&mut st);
        } else {
            // Node's `isCompactProposal` reads the runs right after load; so must the work items.
            self.core.ports.set_compact_proposals(compact_ids(&st));
        }
        Ok(())
    }

    /// [`Self::load`] as a tracked task: a close that starts meanwhile waits for it (and for its
    /// move of a corrupt file) before it releases the folder's lock.
    pub(crate) fn load_tracked(&self) -> BoxFuture<Res<()>> {
        let (done, answer) = oneshot::channel();
        let me = self.this();
        self.core.track.spawn(async move {
            if let Some(me) = me {
                let _ = done.send(me.load().await);
            }
        });
        Box::pin(async move {
            answer
                .await
                .unwrap_or_else(|_| refuse("squad_disposed", message::DISPOSED))
        })
    }

    /// Hears the work items' changes and settles until dispose (Node's two listeners).
    pub(crate) fn listen(&self, mut events: tokio::sync::mpsc::UnboundedReceiver<WorkItemsEvent>) {
        let me = self.core.me.clone();
        let mut stopped = self.core.stopped.subscribe();
        tokio::spawn(async move {
            loop {
                let event = tokio::select! {
                    event = events.recv() => event,
                    _ = stopped.wait_for(|stopped| *stopped) => None,
                };
                let (Some(event), Some(service)) = (event, me.upgrade()) else {
                    return;
                };
                match event {
                    WorkItemsEvent::Changed => service.on_items_changed(),
                    WorkItemsEvent::Settled(item) => {
                        if let Ok(item) = serde_json::from_value::<WorkItem>(item) {
                            service.on_item_settled(&item);
                        }
                    }
                }
            }
        });
    }

    /// `{version, message}`: the folder's squad state as the board receives it.
    pub(crate) fn state(&self) -> Value {
        let st = self.st();
        json!({ "version": st.version, "message": self.snapshot(&st, &self.core.ports.work_items()) })
    }

    /// The resync answer: the state, and the runs whose leader turn is in flight.
    pub(crate) fn resync_state(&self) -> Value {
        let mut state = self.state();
        let st = self.st();
        let mut turns: Vec<&String> = st.controllers.keys().collect();
        turns.sort();
        state["turns"] = json!(turns);
        state
    }

    fn snapshot(&self, st: &State, view: &WorkItemsView) -> Value {
        let items = &view.message.items;
        let message = CompanySquadMessage {
            workspace_path: self.core.workspace_path.clone(),
            revision: st.revision,
            runs: st
                .runs
                .iter()
                .map(|run| {
                    let progress = squad_progress(
                        run,
                        items
                            .iter()
                            .map(|item| (item.squad_run_id.as_deref(), status_name(item.status))),
                    );
                    to_wire_run(run, progress)
                })
                .collect(),
        };
        let mut value = serde_json::to_value(message).unwrap_or(Value::Null);
        value["type"] = json!("companySquad");
        value
    }

    /// Runs one command by its JS name and answers `finish(result)` when it ended. It runs up to its
    /// first await here; the rest runs as a tracked task that a caller who goes away cannot stop.
    pub(crate) fn call_then(
        &self,
        member: &str,
        command: Value,
        finish: impl FnOnce(Value) -> Value + Send + 'static,
    ) -> BoxFuture<Result<Value, RpcError>> {
        let Some(this) = self.this() else {
            return Box::pin(async { Err(RpcError::NotConnected) });
        };
        let member = member.to_owned();
        let mut body: BoxFuture<Result<Value, RpcError>> =
            Box::pin(async move { this.execute(&member, command).await.map(finish) });
        if let Poll::Ready(answer) = body.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            return Box::pin(async move { answer });
        }
        let (answer, answered) = oneshot::channel();
        self.core.track.spawn(async move {
            let _ = answer.send(body.await);
        });
        Box::pin(async move {
            answered
                .await
                .unwrap_or_else(|_| Err(RpcError::Protocol("the squad command stopped".to_owned())))
        })
    }

    /// Runs `task` up to its first await now, as Node runs an unawaited promise, and the rest as a
    /// tracked task.
    fn run_now(&self, task: impl std::future::Future<Output = ()> + Send + 'static) {
        let mut task: BoxFuture<()> = Box::pin(task);
        if task
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_ready()
        {
            return;
        }
        self.core.track.spawn(task);
    }

    /// Stops the leader turns and the listeners. Turns in flight are not saved.
    pub(crate) fn dispose(&self) {
        self.core.disposed.store(true, Ordering::SeqCst);
        self.core.stopped.send_replace(true);
        let controllers: Vec<Abort> = self
            .st()
            .controllers
            .drain()
            .map(|(_, abort)| abort)
            .collect();
        for abort in controllers {
            abort.abort();
        }
    }

    /// Resolves once every task ended, commands included; true when the last save reached the disk.
    /// From then on no commit is saved: the folder's lock is given back next (§12b.4.8).
    pub(crate) fn idle(&self) -> BoxFuture<bool> {
        let core = Arc::clone(&self.core);
        Box::pin(async move {
            core.track.quiet().await;
            core.writer.seal();
            core.track.quiet().await;
            !core.writer.last_failed()
        })
    }

    /// Test fixtures: resolves once no task runs.
    #[cfg(test)]
    pub(crate) async fn quiet(&self) {
        self.core.track.quiet().await;
    }

    // --- commit and flush ---------------------------------------------------------------------

    /// Persists and publishes the current state. Saves run in order, one at a time.
    fn commit(&self, st: &mut State) {
        st.revision += 1;
        prune(st);
        let file = SquadFile {
            version: 1,
            revision: st.revision,
            runs: st.runs.clone(),
        };
        st.version += 1;
        let view = self.core.ports.work_items();
        self.core
            .ports
            .publish_state(st.version, self.snapshot(st, &view));
        self.core.ports.set_compact_proposals(compact_ids(st));
        self.core
            .writer
            .push(file, &self.core.ports, &self.core.track);
    }

    /// Waits for pending saves and reports the last failed one, so a command can say so.
    async fn flush(&self) -> Res<()> {
        self.core.writer.settle().await;
        match self.core.writer.take_error() {
            Some(_) => refuse("company_command_failed", message::SAVE_FAILED),
            None => Ok(()),
        }
    }

    /// After a rollback memory matches the disk: a save that failed while rolling back must not
    /// refuse the next command.
    async fn settle_rollback(&self) {
        self.core.writer.settle().await;
        self.core.writer.take_error();
    }

    fn iso(&self) -> String {
        pa_domain::company::work_items::js::to_iso_string(self.core.ports.now())
    }

    fn catalog(view: &WorkItemsView) -> SquadCatalog {
        SquadCatalog {
            repos: view.message.repos.clone(),
            agents: view.message.agents.clone(),
        }
    }
}

/// The folder's name, as `path.basename` reads it on Windows and POSIX alike.
fn folder_name(workspace_path: &str) -> String {
    let trimmed = workspace_path.trim_end_matches(['/', '\\']);
    trimmed
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(trimmed)
        .to_owned()
}

fn remember(st: &mut State, request_id: &str, run_id: &str) {
    if st.answers.len() >= REQUEST_MEMORY_MAX {
        st.answers.pop_front();
    }
    st.answers
        .push_back((request_id.to_owned(), run_id.to_owned()));
}

fn answered(st: &State, request_id: &str) -> Option<String> {
    st.answers
        .iter()
        .find(|(id, _)| id == request_id)
        .map(|(_, run)| run.clone())
}

fn forget(st: &mut State, request_id: &str) {
    st.answers.retain(|(id, _)| id != request_id);
}

/// The proposals of compact runs: the work items read this set when they dispatch and settle.
fn compact_ids(st: &State) -> HashSet<String> {
    st.runs
        .iter()
        .filter(|run| run.compact)
        .flat_map(|run| run.proposals.iter().map(|proposal| proposal.id.clone()))
        .collect()
}

/// Keeps at most `SQUAD_RUNS_KEEP` runs, dropping the least recently changed finished ones first.
fn prune(st: &mut State) {
    let Some(mut excess) = st
        .runs
        .len()
        .checked_sub(SQUAD_RUNS_KEEP)
        .filter(|n| *n > 0)
    else {
        return;
    };
    let mut finished: Vec<(String, String)> = st
        .runs
        .iter()
        .filter(|run| is_finished(run.status))
        .map(|run| (run.updated_at.clone(), run.id.clone()))
        .collect();
    // A stable sort by `updatedAt`, as `localeCompare` orders ISO times.
    finished.sort_by(|a, b| a.0.cmp(&b.0));
    for (_, id) in finished {
        if excess == 0 {
            break;
        }
        st.runs.retain(|run| run.id != id);
        st.turn_locks.remove(&id);
        excess -= 1;
    }
}
