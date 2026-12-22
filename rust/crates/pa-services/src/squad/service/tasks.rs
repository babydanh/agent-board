//! The squad service's tracked tasks and its write chain (Node's `writeChain`), as the work items
//! keep theirs: close waits for every task, then seals the saves.

use std::collections::VecDeque;
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use pa_domain::company::squad::model::SquadFile;
use tokio::sync::watch;

use super::super::lock;
use crate::squad::ports::SquadPorts;

/// Counts running tasks, so close can wait until none runs.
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
    pub(super) fn spawn<F>(self: &Arc<Self>, task: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.count.send_modify(|count| *count += 1);
        let guard = Guard(Arc::clone(self));
        tokio::spawn(async move {
            task.await;
            drop(guard);
        });
    }

    /// Resolves once no tracked task is running.
    pub(super) async fn quiet(&self) {
        let mut seen = self.count.subscribe();
        let _ = seen.wait_for(|count| *count == 0).await;
    }
}

struct Queue {
    files: VecDeque<SquadFile>,
    active: bool,
}

/// Saves go through `ports.save` one at a time, in the order they were made.
pub(super) struct Writer {
    queue: Mutex<Queue>,
    enqueued: AtomicU64,
    done: watch::Sender<u64>,
    failed: AtomicBool,
    error: Mutex<Option<String>>,
    /// Set once the close's tasks ended: later saves are dropped.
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
        file: SquadFile,
        ports: &Arc<dyn SquadPorts>,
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

    async fn drain(self: Arc<Self>, ports: Arc<dyn SquadPorts>) {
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

    /// Drops every later save (under the queue lock: a push is either queued before it or dropped).
    pub(super) fn seal(&self) {
        let _queue = lock(&self.queue);
        self.sealed.store(true, Ordering::SeqCst);
    }

    /// Whether the newest save failed.
    pub(super) fn last_failed(&self) -> bool {
        self.failed.load(Ordering::SeqCst)
    }

    /// The error a failed save left, once (`saveError`).
    pub(super) fn take_error(&self) -> Option<String> {
        lock(&self.error).take()
    }
}
