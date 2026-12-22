//! One live connection: an ordered outbox, pending calls, admitted calls that
//! wait for an in-flight permit, per-key ordered queues and the reader/writer tasks.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncWriteExt, BufReader, ReadHalf, WriteHalf};
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore, mpsc, oneshot};
use tokio::task::AbortHandle;

use crate::codec::{self, Frame};
use crate::{Notification, OrderedRoute, Registry, RpcError, RpcStream};

/// Sent once after notifications were dropped: the peer must refetch full state.
pub const RESYNC: &str = "rpc.resync";

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Limits of one connection.
#[derive(Debug, Clone)]
pub(crate) struct Limits {
    pub(crate) queue_capacity: usize,
    pub(crate) max_in_flight: usize,
    pub(crate) max_frame_bytes: usize,
    pub(crate) lossless_budget_bytes: usize,
    pub(crate) ordered_key_cap_bytes: usize,
    pub(crate) pending_bytes_cap: usize,
}

/// What an outbound frame counts against.
enum Kind {
    /// Replies and requests: never dropped, never budgeted.
    Plain,
    /// Droppable notification, counted against `capacity`.
    Droppable,
    /// Lossless notification of this many bytes, counted against the byte budget.
    Lossless(usize),
}

/// Outbound frames in one FIFO, so a reply never overtakes a notification
/// queued before it. Droppable notifications are bounded by count; on
/// overflow they are dropped until the queued ones drain, then one
/// `rpc.resync` is sent. Lossless notifications have their own byte budget:
/// their producer waits for space instead of losing the frame.
struct Outbox {
    state: Mutex<OutboxState>,
    wake: Notify,
    /// Woken when lossless bytes leave the queue (or the outbox closes).
    space: Notify,
    capacity: usize,
    lossless_budget: usize,
}

#[derive(Default)]
struct OutboxState {
    frames: VecDeque<(String, Kind)>,
    queued_notifications: usize,
    lossless_bytes: usize,
    overflowed: bool,
    closed: bool,
}

impl Outbox {
    fn push(&self, frame: String) {
        let mut state = lock(&self.state);
        if !state.closed {
            state.frames.push_back((frame, Kind::Plain));
            self.wake.notify_one();
        }
    }

    fn push_notification(&self, frame: &str) {
        let mut state = lock(&self.state);
        if state.closed || state.overflowed {
            return;
        }
        if state.queued_notifications >= self.capacity {
            state.overflowed = true;
            return;
        }
        state.queued_notifications += 1;
        state.frames.push_back((frame.to_owned(), Kind::Droppable));
        self.wake.notify_one();
    }

    /// Queues `frame` once its bytes fit the lossless budget; a frame always
    /// fits when no lossless bytes are queued, so one bigger than the budget
    /// still goes out alone.
    async fn push_lossless(&self, frame: String) -> Result<(), RpcError> {
        let bytes = frame.len();
        loop {
            let mut space = std::pin::pin!(self.space.notified());
            space.as_mut().enable();
            {
                let mut state = lock(&self.state);
                if state.closed {
                    return Err(RpcError::Disconnected);
                }
                let fits = state.lossless_bytes == 0
                    || state.lossless_bytes.saturating_add(bytes) <= self.lossless_budget;
                if fits {
                    state.lossless_bytes += bytes;
                    state.frames.push_back((frame, Kind::Lossless(bytes)));
                    self.wake.notify_one();
                    return Ok(());
                }
            }
            space.await;
        }
    }

    /// Queues the frame that closes a lossless handle without waiting: it
    /// bypasses the budget (one per handle), but its bytes still count, so
    /// later lossless producers wait for it to drain.
    fn push_lossless_close(&self, frame: String) -> Result<(), RpcError> {
        let mut state = lock(&self.state);
        if state.closed {
            return Err(RpcError::Disconnected);
        }
        let bytes = frame.len();
        state.lossless_bytes += bytes;
        state.frames.push_back((frame, Kind::Lossless(bytes)));
        self.wake.notify_one();
        Ok(())
    }

    /// Next frame to write; `None` once closed.
    async fn next(&self) -> Option<String> {
        loop {
            {
                let mut state = lock(&self.state);
                if state.closed {
                    return None;
                }
                if state.overflowed && state.queued_notifications == 0 {
                    state.overflowed = false;
                    return Some(codec::notification(RESYNC, &Value::Null));
                }
                if let Some((frame, kind)) = state.frames.pop_front() {
                    match kind {
                        Kind::Plain => {}
                        Kind::Droppable => state.queued_notifications -= 1,
                        Kind::Lossless(bytes) => {
                            state.lossless_bytes -= bytes;
                            self.space.notify_waiters();
                        }
                    }
                    return Some(frame);
                }
            }
            self.wake.notified().await;
        }
    }

    fn close(&self) {
        lock(&self.state).closed = true;
        self.wake.notify_one();
        self.space.notify_waiters();
    }
}

tokio::task_local! {
    /// The in-flight permit of the call this task runs, if any.
    static PERMIT: PermitSlot;
}

/// A call's permit, handed back while the call waits on a reverse call.
#[derive(Clone)]
struct PermitSlot {
    pool: Arc<Semaphore>,
    held: Arc<Mutex<Option<OwnedSemaphorePermit>>>,
}

/// Runs `call` holding `permit` (released when it ends).
async fn holding<T>(
    pool: &Arc<Semaphore>,
    permit: OwnedSemaphorePermit,
    call: impl Future<Output = T>,
) -> T {
    let slot = PermitSlot {
        pool: Arc::clone(pool),
        held: Arc::new(Mutex::new(Some(permit))),
    };
    PERMIT.scope(slot, call).await
}

/// Awaits `future` (a reverse call) without holding the current call's
/// permit, then takes a permit again, so nested chains (a C call whose B
/// handler makes another C call) cannot exhaust the pool.
pub(crate) async fn parked<T>(future: impl Future<Output = T>) -> T {
    let slot = PERMIT.try_with(Clone::clone).ok();
    if let Some(slot) = &slot {
        drop(lock(&slot.held).take());
    }
    let out = future.await;
    if let Some(slot) = slot
        && let Ok(permit) = Arc::clone(&slot.pool).acquire_owned().await
    {
        *lock(&slot.held) = Some(permit);
    }
    out
}

type Pending = HashMap<u64, oneshot::Sender<Result<Value, RpcError>>>;

/// A request waiting in its key's ordered queue.
struct Queued {
    id: Value,
    method: String,
    params: Value,
    bytes: usize,
}

/// Requests of one ordered key behind the one running; present while a worker runs.
#[derive(Default)]
struct KeyQueue {
    waiting: VecDeque<Queued>,
    bytes: usize,
}

/// `(service, key)` of an ordered queue.
type QueueKey = (String, String);

/// One authenticated connection, either end.
pub(crate) struct Peer {
    outbox: Outbox,
    /// `None` once closed, so a late call fails instead of waiting forever.
    pending: Mutex<Option<Pending>>,
    next_id: AtomicU64,
    tasks: Mutex<Vec<AbortHandle>>,
    /// Calls the other end made that are still running (or waiting for a
    /// permit), by a local key; `None` once closed. `close` aborts them so a
    /// dropped connection drops their futures (a picker's busy flag, a
    /// running probe) instead of letting them run on with nobody to answer.
    /// Tasks a service spawned itself are not here and run on.
    calls: Mutex<Option<HashMap<u64, AbortHandle>>>,
    next_call: AtomicU64,
    /// The generation the other end announced in its hello.
    generation: Option<u64>,
    in_flight: Arc<Semaphore>,
    /// Bytes of admitted requests still waiting for a permit.
    waiting_bytes: AtomicUsize,
    ordered: Mutex<HashMap<QueueKey, KeyQueue>>,
    limits: Limits,
}

/// What the reader does with incoming frames.
pub(crate) struct Inbound {
    pub(crate) registry: Registry,
    pub(crate) notifications: Option<mpsc::UnboundedSender<Notification>>,
}

impl Peer {
    /// Starts the reader and writer tasks; `first` (the server's hello reply)
    /// is written before any other frame.
    pub(crate) fn start(
        reader: BufReader<ReadHalf<RpcStream>>,
        writer: WriteHalf<RpcStream>,
        inbound: Inbound,
        limits: &Limits,
        first: Option<String>,
        generation: Option<u64>,
    ) -> Arc<Self> {
        let peer = Arc::new(Self {
            outbox: Outbox {
                state: Mutex::default(),
                wake: Notify::new(),
                space: Notify::new(),
                capacity: limits.queue_capacity,
                lossless_budget: limits.lossless_budget_bytes,
            },
            pending: Mutex::new(Some(HashMap::new())),
            // Id 0 is the handshake.
            next_id: AtomicU64::new(1),
            tasks: Mutex::default(),
            calls: Mutex::new(Some(HashMap::new())),
            next_call: AtomicU64::new(0),
            generation,
            in_flight: Arc::new(Semaphore::new(limits.max_in_flight)),
            waiting_bytes: AtomicUsize::new(0),
            ordered: Mutex::default(),
            limits: limits.clone(),
        });
        if let Some(frame) = first {
            peer.outbox.push(frame);
        }
        let read = tokio::spawn(read_loop(Arc::clone(&peer), reader, inbound));
        let write = tokio::spawn(write_loop(Arc::clone(&peer), writer));
        lock(&peer.tasks).extend([read.abort_handle(), write.abort_handle()]);
        peer
    }

    pub(crate) fn is_closed(&self) -> bool {
        lock(&self.pending).is_none()
    }

    pub(crate) fn generation(&self) -> Option<u64> {
        self.generation
    }

    pub(crate) fn push_notification(&self, frame: &str) {
        self.outbox.push_notification(frame);
    }

    pub(crate) async fn push_lossless(&self, frame: String) -> Result<(), RpcError> {
        self.outbox.push_lossless(frame).await
    }

    pub(crate) fn push_lossless_close(&self, frame: String) -> Result<(), RpcError> {
        self.outbox.push_lossless_close(frame)
    }

    /// Calls a method on the other end, waiting at most `timeout`.
    pub(crate) async fn call(
        &self,
        method: &str,
        params: &Value,
        timeout: Duration,
    ) -> Result<Value, RpcError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = oneshot::channel();
        lock(&self.pending)
            .as_mut()
            .ok_or(RpcError::Disconnected)?
            .insert(id, sender);
        self.outbox.push(codec::request(id, method, params));
        match tokio::time::timeout(timeout, receiver).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(RpcError::Disconnected),
            Err(_) => {
                if let Some(pending) = lock(&self.pending).as_mut() {
                    pending.remove(&id);
                }
                Err(RpcError::Timeout(timeout))
            }
        }
    }

    fn resolve(&self, id: &Value, result: Result<Value, RpcError>) {
        let sender = id
            .as_u64()
            .and_then(|id| lock(&self.pending).as_mut()?.remove(&id));
        if let Some(sender) = sender {
            // The caller may have timed out and gone; nothing to do then.
            let _ = sender.send(result);
        }
    }

    /// Fails every pending call with `Disconnected`, stops both tasks and
    /// aborts the calls the other end made (queued ones included).
    pub(crate) fn close(&self) {
        let pending = lock(&self.pending).take();
        for (_, sender) in pending.into_iter().flatten() {
            let _ = sender.send(Err(RpcError::Disconnected));
        }
        self.outbox.close();
        for task in lock(&self.tasks).drain(..) {
            task.abort();
        }
        let calls = lock(&self.calls).take();
        for (_, call) in calls.into_iter().flatten() {
            call.abort();
        }
        lock(&self.ordered).clear();
    }

    /// Spawns `work` as a call of the other end, aborted by `close`.
    fn track(self: &Arc<Self>, work: impl Future<Output = ()> + Send + 'static) {
        let key = self.next_call.fetch_add(1, Ordering::Relaxed);
        let peer = Arc::clone(self);
        // Held across the spawn so the task cannot remove its key before it is inserted.
        let mut calls = lock(&self.calls);
        let Some(running) = calls.as_mut() else {
            return;
        };
        let task = tokio::spawn(async move {
            work.await;
            if let Some(running) = lock(&peer.calls).as_mut() {
                running.remove(&key);
            }
        });
        running.insert(key, task.abort_handle());
    }

    /// Admits a request: its synchronous part runs here, in read order; its
    /// future then waits for an in-flight permit. Ordered requests join their
    /// key's queue instead. Past the waiting-bytes cap the connection closes.
    fn dispatch(
        self: &Arc<Self>,
        registry: &Arc<Registry>,
        id: Value,
        method: String,
        params: Value,
        bytes: usize,
    ) {
        if let Some(route) = registry.order_key(&method, &params) {
            let queued = Queued {
                id,
                method,
                params,
                bytes,
            };
            return self.enqueue_ordered(registry, route, queued);
        }
        let call = registry.route(&method, params);
        let waiting = self.waiting_bytes.fetch_add(bytes, Ordering::SeqCst) + bytes;
        if waiting > self.limits.pending_bytes_cap {
            // A protocol fault, handled like a pipe loss; never a per-call Busy.
            return self.close();
        }
        let peer = Arc::clone(self);
        self.track(async move {
            let permit = Arc::clone(&peer.in_flight).acquire_owned().await;
            peer.waiting_bytes.fetch_sub(bytes, Ordering::SeqCst);
            let Ok(permit) = permit else {
                return;
            };
            let result = holding(&peer.in_flight, permit, call).await;
            peer.outbox.push(codec::response(&id, &result));
        });
    }

    fn enqueue_ordered(
        self: &Arc<Self>,
        registry: &Arc<Registry>,
        route: OrderedRoute,
        item: Queued,
    ) {
        let key = (route.service, route.key);
        let (overflowed, start) = {
            let mut queues = lock(&self.ordered);
            let start = !queues.contains_key(&key);
            let queue = queues.entry(key.clone()).or_default();
            let cap = self.limits.ordered_key_cap_bytes;
            if !queue.waiting.is_empty() && queue.bytes.saturating_add(item.bytes) > cap {
                queue.bytes = 0;
                (Some((std::mem::take(&mut queue.waiting), item)), false)
            } else {
                queue.bytes += item.bytes;
                queue.waiting.push_back(item);
                (None, start)
            }
        };
        if let Some((dropped, item)) = overflowed {
            (route.on_overflow)(&key.1);
            let error = Err(RpcError::Overflow { key: key.1 });
            for queued in dropped.into_iter().chain([item]) {
                self.outbox.push(codec::response(&queued.id, &error));
            }
            return;
        }
        if start {
            self.run_key(Arc::clone(registry), key);
        }
    }

    /// Runs one key's queue FIFO to completion: only its head holds a permit.
    fn run_key(self: &Arc<Self>, registry: Arc<Registry>, key: QueueKey) {
        let peer = Arc::clone(self);
        self.track(async move {
            let mut worker = KeyWorker {
                peer: Arc::clone(&peer),
                key,
                running: None,
                drained: false,
            };
            while let Some(next) = peer.next_ordered(&worker.key) {
                worker.running = Some(next.id.clone());
                let Ok(permit) = Arc::clone(&peer.in_flight).acquire_owned().await else {
                    return;
                };
                let call = registry.route(&next.method, next.params);
                let result = holding(&peer.in_flight, permit, call).await;
                worker.running = None;
                peer.outbox.push(codec::response(&next.id, &result));
            }
            worker.drained = true;
        });
    }

    /// The next queued request of `key`; removes the queue when it is empty.
    fn next_ordered(&self, key: &QueueKey) -> Option<Queued> {
        let mut queues = lock(&self.ordered);
        let queue = queues.get_mut(key)?;
        if let Some(next) = queue.waiting.pop_front() {
            queue.bytes -= next.bytes;
            return Some(next);
        }
        queues.remove(key);
        None
    }

    /// Answers `null` to the requests queued behind `key` without running them.
    pub(crate) fn drop_ordered(&self, service: &str, key: &str) {
        let dropped = {
            let mut queues = lock(&self.ordered);
            let Some(queue) = queues.get_mut(&(service.to_owned(), key.to_owned())) else {
                return;
            };
            queue.bytes = 0;
            std::mem::take(&mut queue.waiting)
        };
        for queued in dropped {
            self.outbox
                .push(codec::response(&queued.id, &Ok(Value::Null)));
        }
    }
}

/// The worker of one ordered key. Dropped before its queue drained (its
/// handler panicked, or it was aborted), it removes the key's queue, so the
/// next request of that key starts a new worker, and fails the request it was
/// running and the ones queued behind it instead of leaving them unanswered.
struct KeyWorker {
    peer: Arc<Peer>,
    key: QueueKey,
    running: Option<Value>,
    drained: bool,
}

impl Drop for KeyWorker {
    fn drop(&mut self) {
        if self.drained {
            return;
        }
        let queued = lock(&self.peer.ordered).remove(&self.key);
        let waiting = queued.into_iter().flat_map(|queue| queue.waiting);
        let error = Err(RpcError::service(
            "RpcPanic",
            None,
            format!(
                "ordered handler for {} stopped before answering",
                self.key.1
            ),
        ));
        for id in self.running.take().into_iter().chain(waiting.map(|q| q.id)) {
            self.peer.outbox.push(codec::response(&id, &error));
        }
    }
}

async fn read_loop(peer: Arc<Peer>, mut reader: BufReader<ReadHalf<RpcStream>>, inbound: Inbound) {
    let registry = Arc::new(inbound.registry);
    let max_frame = peer.limits.max_frame_bytes;
    while let Ok(Some(line)) = codec::read_line(&mut reader, max_frame).await {
        match codec::decode(&line) {
            Ok(Frame::Request { id, method, params }) => {
                peer.dispatch(&registry, id, method, params, line.len());
            }
            Ok(Frame::Response { id, result }) => peer.resolve(&id, result),
            Ok(Frame::Notification { method, params }) => {
                if let Some(sink) = &inbound.notifications {
                    let _ = sink.send(Notification { method, params });
                }
            }
            Err(error) => peer.outbox.push(codec::response(&Value::Null, &Err(error))),
        }
    }
    peer.close();
}

async fn write_loop(peer: Arc<Peer>, mut writer: WriteHalf<RpcStream>) {
    while let Some(frame) = peer.outbox.next().await {
        if writer.write_all(frame.as_bytes()).await.is_err() {
            break;
        }
    }
    peer.close();
}
