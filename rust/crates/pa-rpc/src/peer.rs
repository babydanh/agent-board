//! One live connection: an ordered outbox, pending calls and the reader/writer tasks.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncWriteExt, BufReader, ReadHalf, WriteHalf};
use tokio::sync::{Notify, Semaphore, mpsc, oneshot};
use tokio::task::AbortHandle;

use crate::codec::{self, Frame};
use crate::{Notification, Registry, RpcError, RpcStream};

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
}

/// Outbound frames in one FIFO, so a reply never overtakes a notification
/// queued before it. Notifications are bounded; on overflow they are dropped
/// until the queued ones drain, then one `rpc.resync` is sent.
struct Outbox {
    state: Mutex<OutboxState>,
    wake: Notify,
    capacity: usize,
}

#[derive(Default)]
struct OutboxState {
    frames: VecDeque<(String, bool)>,
    queued_notifications: usize,
    overflowed: bool,
    closed: bool,
}

impl Outbox {
    fn push(&self, frame: String) {
        let mut state = lock(&self.state);
        if !state.closed {
            state.frames.push_back((frame, false));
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
        state.frames.push_back((frame.to_owned(), true));
        self.wake.notify_one();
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
                if let Some((frame, is_notification)) = state.frames.pop_front() {
                    state.queued_notifications -= usize::from(is_notification);
                    return Some(frame);
                }
            }
            self.wake.notified().await;
        }
    }

    fn close(&self) {
        lock(&self.state).closed = true;
        self.wake.notify_one();
    }
}

type Pending = HashMap<u64, oneshot::Sender<Result<Value, RpcError>>>;

/// One authenticated connection, either end.
pub(crate) struct Peer {
    outbox: Outbox,
    /// `None` once closed, so a late call fails instead of waiting forever.
    pending: Mutex<Option<Pending>>,
    next_id: AtomicU64,
    tasks: Mutex<Vec<AbortHandle>>,
    /// Calls the other end made that are still running, by a local key;
    /// `None` once closed. `close` aborts them so a dropped connection drops
    /// their futures (a picker's busy flag, a running probe) instead of
    /// letting them run on with nobody to answer.
    calls: Mutex<Option<HashMap<u64, AbortHandle>>>,
    next_call: AtomicU64,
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
    ) -> Arc<Self> {
        let peer = Arc::new(Self {
            outbox: Outbox {
                state: Mutex::default(),
                wake: Notify::new(),
                capacity: limits.queue_capacity,
            },
            pending: Mutex::new(Some(HashMap::new())),
            // Id 0 is the handshake.
            next_id: AtomicU64::new(1),
            tasks: Mutex::default(),
            calls: Mutex::new(Some(HashMap::new())),
            next_call: AtomicU64::new(0),
        });
        if let Some(frame) = first {
            peer.outbox.push(frame);
        }
        let read = tokio::spawn(read_loop(
            Arc::clone(&peer),
            reader,
            inbound,
            limits.clone(),
        ));
        let write = tokio::spawn(write_loop(Arc::clone(&peer), writer));
        lock(&peer.tasks).extend([read.abort_handle(), write.abort_handle()]);
        peer
    }

    pub(crate) fn is_closed(&self) -> bool {
        lock(&self.pending).is_none()
    }

    pub(crate) fn push_notification(&self, frame: &str) {
        self.outbox.push_notification(frame);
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

    /// Fails every pending call with `Disconnected` and stops both tasks.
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
    }

    fn dispatch(
        self: &Arc<Self>,
        registry: &Registry,
        in_flight: &Arc<Semaphore>,
        id: Value,
        method: &str,
        params: Value,
    ) {
        let Ok(permit) = Arc::clone(in_flight).try_acquire_owned() else {
            self.outbox.push(codec::response(&id, &Err(RpcError::Busy)));
            return;
        };
        let call = registry.route(method, params);
        let key = self.next_call.fetch_add(1, Ordering::Relaxed);
        let peer = Arc::clone(self);
        // Held across the spawn so the task cannot remove its key before it is inserted.
        let mut calls = lock(&self.calls);
        let Some(running) = calls.as_mut() else {
            return;
        };
        let task = tokio::spawn(async move {
            let result = call.await;
            peer.outbox.push(codec::response(&id, &result));
            if let Some(running) = lock(&peer.calls).as_mut() {
                running.remove(&key);
            }
            drop(permit);
        });
        running.insert(key, task.abort_handle());
    }
}

async fn read_loop(
    peer: Arc<Peer>,
    mut reader: BufReader<ReadHalf<RpcStream>>,
    inbound: Inbound,
    limits: Limits,
) {
    let in_flight = Arc::new(Semaphore::new(limits.max_in_flight));
    while let Ok(Some(line)) = codec::read_line(&mut reader, limits.max_frame_bytes).await {
        match codec::decode(&line) {
            Ok(Frame::Request { id, method, params }) => {
                peer.dispatch(&inbound.registry, &in_flight, id, &method, params);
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
