//! Host-to-Node RPC: JSON-RPC 2.0 over NDJSON on a named pipe or unix socket.
//!
//! One connection carries both directions. Every frame a side sends goes
//! through one FIFO, so a reply never overtakes a notification sent before it.
//! The first frame must be `rpc.hello` with the per-launch secret; the server
//! proves it knows the secret too, and serves one authenticated peer at a time.

#[cfg(test)]
mod alloc_probe;
mod codec;
mod error;
mod handshake;
mod peer;
mod replica;
mod transport;

use std::collections::HashMap;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use tokio::io::{BufReader, ReadHalf, WriteHalf};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

pub use error::{RpcError, UNAUTHORIZED};
pub use handshake::{HELLO, PROTOCOL_VERSION, Secret};
pub use peer::RESYNC;
pub use replica::{REPLICA_METHOD, Replica};
#[cfg(windows)]
pub use transport::security;
#[cfg(unix)]
pub use transport::user_socket_dir;
pub use transport::{AsyncStream, Endpoint, RpcStream};

/// Keys a request of a service registered with [`Registry::with_ordered`]:
/// called with the method (the part after `<name>.`) and its params;
/// `None` means not ordered (admission order only).
pub type OrderKey = fn(&str, &Value) -> Option<String>;

/// Called with the key whose ordered queue overflowed (it closes that handle).
pub type OverflowHook = Arc<dyn Fn(&str) + Send + Sync>;

use handshake::Hello;
use peer::{Inbound, Limits, Peer, lock};
use transport::Listener;

/// A boxed, sendable future, as returned by [`Service::call`].
pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

/// A service reachable as `<name>.<method>`.
pub trait Service: Send + Sync + 'static {
    /// Handles `method` (the part after `<name>.`).
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>>;
}

/// A notification received from the other end.
#[derive(Debug, Clone, PartialEq)]
pub struct Notification {
    /// `<service>.<event>`.
    pub method: String,
    /// Event payload.
    pub params: Value,
}

/// How one service orders its keyed requests.
struct Ordered {
    key: OrderKey,
    on_overflow: OverflowHook,
}

/// Where an ordered request queues.
pub(crate) struct OrderedRoute {
    pub(crate) service: String,
    pub(crate) key: String,
    pub(crate) on_overflow: OverflowHook,
}

/// Services by name, plus the [`Hub`] they use to reach connected peers.
#[derive(Clone, Default)]
pub struct Registry {
    services: HashMap<String, Arc<dyn Service>>,
    ordered: HashMap<String, Arc<Ordered>>,
    hub: Hub,
}

impl Registry {
    /// An empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `service` under `name`.
    #[must_use]
    pub fn with(mut self, name: &str, service: Arc<dyn Service>) -> Self {
        self.services.insert(name.to_owned(), service);
        self
    }

    /// Adds `service` under `name` with FIFO-to-completion per key: requests
    /// for which `key` returns a key wait in that key's queue and run one at a
    /// time in arrival order (their synchronous part included); only the head
    /// holds an in-flight permit, so a stuck key blocks only itself. A request
    /// that would overflow its key's byte cap runs `on_overflow` and fails,
    /// with the queued ones, as [`RpcError::Overflow`].
    #[must_use]
    pub fn with_ordered(
        mut self,
        name: &str,
        service: Arc<dyn Service>,
        key: OrderKey,
        on_overflow: OverflowHook,
    ) -> Self {
        self.ordered
            .insert(name.to_owned(), Arc::new(Ordered { key, on_overflow }));
        self.with(name, service)
    }

    /// The hub that notifies and calls the peers of the server serving this registry.
    #[must_use]
    pub fn hub(&self) -> Hub {
        self.hub.clone()
    }

    pub(crate) fn order_key(&self, method: &str, params: &Value) -> Option<OrderedRoute> {
        let (name, rest) = method.split_once('.')?;
        let ordered = self.ordered.get(name)?;
        let key = (ordered.key)(rest, params)?;
        Some(OrderedRoute {
            service: name.to_owned(),
            key,
            on_overflow: Arc::clone(&ordered.on_overflow),
        })
    }

    pub(crate) fn route(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        let service = method
            .split_once('.')
            .and_then(|(name, rest)| Some((self.services.get(name)?, rest)));
        if let Some((service, rest)) = service {
            return service.call(rest, params);
        }
        let missing = RpcError::MethodNotFound(method.to_owned());
        Box::pin(async move { Err(missing) })
    }
}

/// Reaches the one authenticated peer. A second client is refused while the
/// first is alive, so notifications and reverse calls never reach anyone else.
#[derive(Clone, Default)]
pub struct Hub {
    peer: Arc<Mutex<Option<Arc<Peer>>>>,
}

impl Hub {
    /// Queues a notification on the peer's connection; it is written after
    /// anything queued before it and before any reply queued after it.
    pub fn notify<P: Serialize + ?Sized>(&self, method: &str, params: &P) {
        if let Some(peer) = self.live() {
            peer.push_notification(codec::notification(method, params));
        }
    }

    /// Queues a lossless notification: it is never dropped, and the returned
    /// future waits until the connection's lossless byte budget has room
    /// (backpressure). Run it outside RPC handlers.
    ///
    /// # Errors
    /// `NotConnected` without a peer, `Disconnected` when the connection
    /// closes while waiting, `Timeout(deadline)` past `deadline` (`None`: no deadline).
    pub fn notify_lossless<P: Serialize + ?Sized>(
        &self,
        method: &str,
        params: &P,
        deadline: Option<Duration>,
    ) -> BoxFuture<Result<(), RpcError>> {
        let frame = codec::notification(method, params);
        let peer = self.live();
        Box::pin(async move {
            let peer = peer.ok_or(RpcError::NotConnected)?;
            let push = peer.push_lossless(frame);
            match deadline {
                None => push.await,
                Some(after) => tokio::time::timeout(after, push)
                    .await
                    .map_err(|_| RpcError::Timeout(after))?,
            }
        })
    }

    /// Queues the lossless frame that closes a handle (one per handle) at
    /// once: it bypasses the byte budget, so a stream stuck on a full budget
    /// can still end, and it is written after the lossless frames queued before it.
    ///
    /// # Errors
    /// `NotConnected` without a peer, `Disconnected` once the connection closed.
    pub fn notify_lossless_close(&self, method: &str, params: &Value) -> Result<(), RpcError> {
        let peer = self.live().ok_or(RpcError::NotConnected)?;
        peer.push_lossless_close(codec::notification(method, params))
    }

    /// The generation the connected peer announced in its hello.
    #[must_use]
    pub fn generation(&self) -> Option<u64> {
        self.live().and_then(|peer| peer.generation())
    }

    /// Answers `null` to the requests queued behind `key` of the ordered
    /// service `name` without running them; other keys keep running.
    pub fn drop_ordered(&self, name: &str, key: &str) {
        if let Some(peer) = self.live() {
            peer.drop_ordered(name, key);
        }
    }

    /// Reverse call into the connected peer. A call made from a request's
    /// future gives its in-flight permit back while it waits.
    ///
    /// # Errors
    /// `NotConnected` without a peer, `Timeout` past `timeout`, `Disconnected`
    /// when the peer goes away, or the error the peer returned.
    pub async fn call(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, RpcError> {
        let peer = self.live().ok_or(RpcError::NotConnected)?;
        peer::parked(peer.call(method, &params, timeout)).await
    }

    fn live(&self) -> Option<Arc<Peer>> {
        lock(&self.peer)
            .as_ref()
            .filter(|peer| !peer.is_closed())
            .cloned()
    }

    /// Starts the connection as the peer, `hello_reply` first, unless a live
    /// peer exists; then the writer comes back for the refusal.
    fn attach(
        &self,
        reader: BufReader<ReadHalf<RpcStream>>,
        writer: WriteHalf<RpcStream>,
        inbound: Inbound,
        limits: &Limits,
        hello_reply: String,
        generation: Option<u64>,
    ) -> Option<WriteHalf<RpcStream>> {
        let mut slot = lock(&self.peer);
        if slot.as_ref().is_some_and(|peer| !peer.is_closed()) {
            return Some(writer);
        }
        *slot = Some(Peer::start(
            reader,
            writer,
            inbound,
            limits,
            Some(hello_reply),
            generation,
        ));
        None
    }

    fn close_all(&self) {
        if let Some(peer) = lock(&self.peer).take() {
            peer.close();
        }
    }
}

/// Server limits.
#[derive(Debug, Clone)]
pub struct ServeOptions {
    /// Notifications queued per connection before the overflow/resync path.
    pub queue_capacity: usize,
    /// Calls running at once per connection. Every request is admitted (its
    /// synchronous part runs in read order); later futures wait for a permit.
    pub max_in_flight: usize,
    /// Longest accepted frame in bytes.
    pub max_frame_bytes: usize,
    /// Time a new connection has to complete the handshake.
    pub handshake_timeout: Duration,
    /// Bytes of lossless notifications queued before their producers wait.
    pub lossless_budget_bytes: usize,
    /// Bytes queued behind the running request of one ordered key.
    pub ordered_key_cap_bytes: usize,
    /// Bytes of admitted requests waiting for a permit before the connection
    /// is closed as a protocol fault (ordered queues do not count).
    pub pending_bytes_cap: usize,
    /// Sent as `closeWaitMs` in the hello reply when set.
    pub close_wait: Option<Duration>,
}

impl Default for ServeOptions {
    fn default() -> Self {
        Self {
            queue_capacity: 16_384,
            max_in_flight: 256,
            // Attachments reach 8 MiB of base64 on the browser side; leave headroom.
            max_frame_bytes: 16 * 1024 * 1024,
            handshake_timeout: Duration::from_secs(5),
            lossless_budget_bytes: 32 * 1024 * 1024,
            ordered_key_cap_bytes: 16 * 1024 * 1024,
            pending_bytes_cap: 256 * 1024 * 1024,
            close_wait: None,
        }
    }
}

impl ServeOptions {
    fn limits(&self) -> Limits {
        Limits {
            queue_capacity: self.queue_capacity,
            max_in_flight: self.max_in_flight,
            max_frame_bytes: self.max_frame_bytes,
            lossless_budget_bytes: self.lossless_budget_bytes,
            ordered_key_cap_bytes: self.ordered_key_cap_bytes,
            pending_bytes_cap: self.pending_bytes_cap,
        }
    }
}

/// A listening RPC server. Dropping it (or [`RpcServer::shutdown`]) stops
/// accepting and closes every connection.
pub struct RpcServer {
    hub: Hub,
    accept: AbortHandle,
}

impl RpcServer {
    /// Listens on `endpoint` with default limits. Must run inside a tokio runtime.
    ///
    /// # Errors
    /// When the endpoint cannot be created (e.g. the pipe name is taken).
    pub fn serve(endpoint: &Endpoint, secret: Secret, registry: Registry) -> io::Result<Self> {
        Self::serve_with(endpoint, secret, registry, ServeOptions::default())
    }

    /// Listens on `endpoint` with explicit limits. Must run inside a tokio runtime.
    ///
    /// # Errors
    /// When the endpoint cannot be created (e.g. the pipe name is taken).
    pub fn serve_with(
        endpoint: &Endpoint,
        secret: Secret,
        registry: Registry,
        options: ServeOptions,
    ) -> io::Result<Self> {
        let listener = Listener::bind(endpoint)?;
        let hub = registry.hub();
        let accept = tokio::spawn(accept_loop(listener, secret, registry, options)).abort_handle();
        Ok(Self { hub, accept })
    }

    /// The hub of the served registry.
    #[must_use]
    pub fn hub(&self) -> Hub {
        self.hub.clone()
    }

    /// Stops the server now; pending calls on both ends fail with `Disconnected`.
    pub fn shutdown(self) {}
}

impl std::fmt::Debug for RpcServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RpcServer").finish_non_exhaustive()
    }
}

impl Drop for RpcServer {
    fn drop(&mut self) {
        self.accept.abort();
        self.hub.close_all();
    }
}

/// Pause after a failed accept so a broken endpoint cannot spin the CPU.
const ACCEPT_RETRY: Duration = Duration::from_millis(100);

async fn accept_loop(
    mut listener: Listener,
    secret: Secret,
    registry: Registry,
    options: ServeOptions,
) {
    loop {
        match listener.accept().await {
            Ok(stream) => {
                tokio::spawn(admit(
                    stream,
                    secret.clone(),
                    registry.clone(),
                    options.clone(),
                ));
            }
            Err(_) => tokio::time::sleep(ACCEPT_RETRY).await,
        }
    }
}

/// Runs the handshake; only an authenticated connection, while no other peer
/// is alive, becomes the peer. Refusals are answered, then the stream closes.
async fn admit(stream: RpcStream, secret: Secret, registry: Registry, options: ServeOptions) {
    let (read, mut writer) = tokio::io::split(stream);
    let mut reader = BufReader::new(read);
    let hello = tokio::time::timeout(
        options.handshake_timeout,
        handshake::read_hello(&mut reader, &secret, options.close_wait),
    )
    .await;
    let (id, reply, generation) = match hello {
        Ok(Some(Hello::Accepted {
            id,
            reply,
            generation,
        })) => (id, reply, generation),
        Ok(Some(Hello::Refused { id })) => {
            return handshake::refuse(&mut writer, &id, RpcError::Unauthorized).await;
        }
        Ok(None) | Err(_) => return,
    };
    let hub = registry.hub();
    let inbound = Inbound {
        registry,
        notifications: None,
    };
    let hello_reply = codec::response(&id, &Ok(reply));
    let attached = hub.attach(
        reader,
        writer,
        inbound,
        &options.limits(),
        hello_reply,
        generation,
    );
    if let Some(mut writer) = attached {
        handshake::refuse(&mut writer, &id, RpcError::Busy).await;
    }
}

/// The connecting end (Node in production; Rust in tests and tools).
pub struct RpcClient {
    peer: Arc<Peer>,
    notifications: mpsc::UnboundedReceiver<Notification>,
}

/// Time the server has to answer the hello.
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);

impl RpcClient {
    /// Connects and authenticates both ways; `handlers` serve reverse calls.
    ///
    /// # Errors
    /// `NotConnected` when nothing listens, `Unauthorized` on a wrong secret
    /// or when the server cannot prove it knows the secret, `Busy` while the
    /// server already serves another peer.
    pub async fn connect(
        endpoint: &Endpoint,
        secret: Secret,
        handlers: Registry,
    ) -> Result<Self, RpcError> {
        Self::open(endpoint, secret, handlers, None).await
    }

    /// [`RpcClient::connect`], announcing `generation` in the hello.
    ///
    /// # Errors
    /// As [`RpcClient::connect`].
    pub async fn connect_as(
        endpoint: &Endpoint,
        secret: Secret,
        handlers: Registry,
        generation: u64,
    ) -> Result<Self, RpcError> {
        Self::open(endpoint, secret, handlers, Some(generation)).await
    }

    async fn open(
        endpoint: &Endpoint,
        secret: Secret,
        handlers: Registry,
        generation: Option<u64>,
    ) -> Result<Self, RpcError> {
        let stream = endpoint
            .connect()
            .await
            .map_err(|_| RpcError::NotConnected)?;
        let (read, mut writer) = tokio::io::split(stream);
        let mut reader = BufReader::new(read);
        handshake::offer(&mut reader, &mut writer, &secret, generation, HELLO_TIMEOUT).await?;
        let (sink, notifications) = mpsc::unbounded_channel();
        let inbound = Inbound {
            registry: handlers,
            notifications: Some(sink),
        };
        let peer = Peer::start(
            reader,
            writer,
            inbound,
            &ServeOptions::default().limits(),
            None,
            None,
        );
        Ok(Self {
            peer,
            notifications,
        })
    }

    /// Calls `<service>.<method>` on the server.
    ///
    /// # Errors
    /// `Timeout`, `Disconnected`, or the error the service returned.
    pub async fn call(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, RpcError> {
        self.peer.call(method, &params, timeout).await
    }

    /// The next notification, in send order; `None` once the connection closed.
    pub async fn next_notification(&mut self) -> Option<Notification> {
        self.notifications.recv().await
    }

    /// A notification already received, without waiting.
    pub fn try_next_notification(&mut self) -> Option<Notification> {
        self.notifications.try_recv().ok()
    }

    /// Moves the notification stream out, so one task reads it while the
    /// client is shared for calls; the client itself then receives none.
    pub fn take_notifications(&mut self) -> mpsc::UnboundedReceiver<Notification> {
        let (_, empty) = mpsc::unbounded_channel();
        std::mem::replace(&mut self.notifications, empty)
    }
}

impl std::fmt::Debug for RpcClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RpcClient")
            .field("closed", &self.peer.is_closed())
            .finish_non_exhaustive()
    }
}

impl Drop for RpcClient {
    fn drop(&mut self) {
        self.peer.close();
    }
}
