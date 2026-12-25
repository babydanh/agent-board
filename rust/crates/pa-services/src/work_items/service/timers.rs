//! The plumbing the service shares: tracked tasks (for `idle`), the write chain, and timers.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use pa_domain::company::work_items::model::WorkItemsFile;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use super::{CancelTimer, PortError, Ports, WorkItemService};

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Counts the tasks the service started, so `idle` can wait for all of them.
pub(super) struct Tracker {
    count: watch::Sender<usize>,
}

/// Decrements the tracker when its task ends, however it ends.
struct Guard(Arc<Tracker>);

impl Drop for Guard {
    fn drop(&mut self) {
        self.0
            .count
            .send_modify(|count| *count = count.saturating_sub(1));
    }
}

impl Tracker {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            count: watch::Sender::new(0),
        })
    }

    /// Runs `task` as a tracked tokio task.
    pub(super) fn spawn<F>(self: &Arc<Self>, task: F) -> JoinHandle<()>
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.count.send_modify(|count| *count += 1);
        let guard = Guard(Arc::clone(self));
        tokio::spawn(async move {
            task.await;
            drop(guard);
        })
    }

    /// Resolves once no tracked task is running.
    pub(super) async fn quiet(&self) {
        let mut seen = self.count.subscribe();
        let _ = seen.wait_for(|count| *count == 0).await;
    }
}

struct Queue {
    files: VecDeque<WorkItemsFile>,
    active: bool,
}

/// Node's `writeChain`: saves go through `ports.save` one at a time, in the order they were made.
pub(super) struct Writer {
    queue: Mutex<Queue>,
    enqueued: AtomicU64,
    done: watch::Sender<u64>,
    failed: AtomicBool,
    error: Mutex<Option<PortError>>,
    /// Set once the close ended: later saves are dropped.
    sealed: AtomicBool,
}

impl Writer {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            queue: Mutex::new(Queue {
                files: VecDeque::new(),
                active: false,
            }),
            enqueued: AtomicU64::new(0),
            done: watch::Sender::new(0),
            failed: AtomicBool::new(false),
            error: Mutex::new(None),
            sealed: AtomicBool::new(false),
        })
    }

    /// Chains one save behind the saves already queued.
    pub(super) fn push(
        self: &Arc<Self>,
        file: WorkItemsFile,
        ports: &Arc<dyn Ports>,
        track: &Arc<Tracker>,
    ) {
        let start = {
            let mut queue = lock(&self.queue);
            if self.sealed.load(Ordering::SeqCst) {
                return;
            }
            queue.files.push_back(file);
            self.enqueued.fetch_add(1, Ordering::SeqCst);
            !std::mem::replace(&mut queue.active, true)
        };
        if start {
            let (writer, ports) = (Arc::clone(self), Arc::clone(ports));
            track.spawn(async move { writer.drain(ports).await });
        }
    }

    async fn drain(self: Arc<Self>, ports: Arc<dyn Ports>) {
        loop {
            let next = {
                let mut queue = lock(&self.queue);
                let next = queue.files.pop_front();
                if next.is_none() {
                    queue.active = false;
                }
                next
            };
            let Some(file) = next else { return };
            match ports.save(file).await {
                Ok(()) => self.failed.store(false, Ordering::SeqCst),
                Err(error) => {
                    *lock(&self.error) = Some(error);
                    self.failed.store(true, Ordering::SeqCst);
                }
            }
            self.done.send_modify(|done| *done += 1);
        }
    }

    /// Resolves once every save queued so far has ended (`await this.writeChain`).
    pub(super) async fn settle(&self) {
        let target = self.enqueued.load(Ordering::SeqCst);
        let mut seen = self.done.subscribe();
        let _ = seen.wait_for(|done| *done >= target).await;
    }

    /// Drops every later save (checked under the queue lock, so a push is either queued before the
    /// seal or dropped).
    pub(super) fn seal(&self) {
        let _queue = lock(&self.queue);
        self.sealed.store(true, Ordering::SeqCst);
    }

    /// Whether the newest save failed.
    pub(super) fn last_failed(&self) -> bool {
        self.failed.load(Ordering::SeqCst)
    }

    /// The error a failed save left, once (`saveError`).
    pub(super) fn take_error(&self) -> Option<PortError> {
        lock(&self.error).take()
    }
}

/// What a timer does when it fires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TimerKind {
    /// Re-checks the pass once the grace window after a dispatch has passed.
    Grace,
    /// Runs another pass after the hold delay.
    HoldRetry,
    /// One pass covers a burst of Claude Code run output.
    ClaudeProgress,
    /// The maintenance tick.
    Maintenance,
    /// One publish covers what running sessions reported meanwhile.
    RunProgress,
    /// The delivery check.
    Delivery,
}

/// Every timer the service armed through `ports.schedule`, so `dispose` cancels them all.
pub(super) struct TimerHub {
    ports: Arc<dyn Ports>,
    me: Weak<WorkItemService>,
    armed: Arc<Mutex<HashMap<u64, CancelTimer>>>,
    next: AtomicU64,
}

impl TimerHub {
    pub(super) fn new(ports: Arc<dyn Ports>, me: Weak<WorkItemService>) -> Arc<Self> {
        Arc::new(Self {
            ports,
            me,
            armed: Arc::new(Mutex::new(HashMap::new())),
            next: AtomicU64::new(0),
        })
    }

    /// Arms a timer; the id cancels it.
    pub(super) fn arm(&self, ms: u64, kind: TimerKind) -> u64 {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let (armed, me) = (Arc::clone(&self.armed), self.me.clone());
        let cancel = self.ports.schedule(
            ms,
            Box::new(move || {
                lock(&armed).remove(&id);
                if let Some(service) = me.upgrade() {
                    service.on_timer(kind);
                }
            }),
        );
        lock(&self.armed).insert(id, cancel);
        id
    }

    /// Cancels one timer (a no-op once it fired).
    pub(super) fn cancel(&self, id: u64) {
        let cancel = lock(&self.armed).remove(&id);
        if let Some(cancel) = cancel {
            cancel();
        }
    }

    /// Cancels every armed timer.
    pub(super) fn cancel_all(&self) {
        let all: Vec<CancelTimer> = lock(&self.armed)
            .drain()
            .map(|(_, cancel)| cancel)
            .collect();
        for cancel in all {
            cancel();
        }
    }
}
