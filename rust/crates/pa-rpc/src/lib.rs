//! Host-to-Node RPC: JSON-RPC 2.0 over NDJSON on a named pipe or unix socket.
//!
//! One connection carries both directions. Every frame a side sends goes
//! through one FIFO, so a reply never overtakes a notification sent before it.
//! The first frame must be `rpc.hello` with the per-launch secret; the server
//! proves it knows the secret too, and serves one authenticated peer at a time.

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

use serde_json::Value;
use tokio::io::{BufReader, ReadHalf, WriteHalf};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

pub use error::{RpcError, UNAUTHORIZED};
pub use handshake::{HELLO, PROTOCOL_VERSION, Secret};
pub use peer::RESYNC;
pub use replica::{REPLICA_METHOD, Replica};
pub use transport::{AsyncStream, Endpoint, RpcStream};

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

/// Services by name, plus the [`Hub`] they use to reach connected peers.
#[derive(Clone, Default)]
pub struct Registry {
    services: HashMap<String, Arc<dyn Service>>,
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

    /// The hub that notifies and calls the peers of the server serving this registry.
    #[must_use]
    pub fn hub(&self) -> Hub {
        self.hub.clone()
    }

    fn route(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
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
    pub fn notify(&self, method: &str, params: &Value) {
        if let Some(peer) = self.live() {
            peer.push_notification(&codec::notification(method, params));
        }
    }

    /// Reverse call into the connected peer.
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
        peer.call(method, &params, timeout).await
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
    /// Calls running at once per connection; more are answered `Busy`.
    pub max_in_flight: usize,
    /// Longest accepted frame in bytes.
    pub max_frame_bytes: usize,
    /// Time a new connection has to complete the handshake.
    pub handshake_timeout: Duration,
}

impl Default for ServeOptions {
    fn default() -> Self {
        Self {
            queue_capacity: 16_384,
            max_in_flight: 256,
            // Attachments reach 8 MiB of base64 on the browser side; leave headroom.
            max_frame_bytes: 16 * 1024 * 1024,
            handshake_timeout: Duration::from_secs(5),
        }
    }
}

impl ServeOptions {
    fn limits(&self) -> Limits {
        Limits {
            queue_capacity: self.queue_capacity,
            max_in_flight: self.max_in_flight,
            max_frame_bytes: self.max_frame_bytes,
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
        handshake::read_hello(&mut reader, &secret),
    )
    .await;
    let (id, reply) = match hello {
        Ok(Some(Hello::Accepted { id, reply })) => (id, reply),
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
    if let Some(mut writer) = hub.attach(reader, writer, inbound, &options.limits(), hello_reply) {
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
        let stream = endpoint
            .connect()
            .await
            .map_err(|_| RpcError::NotConnected)?;
        let (read, mut writer) = tokio::io::split(stream);
        let mut reader = BufReader::new(read);
        handshake::offer(&mut reader, &mut writer, &secret, HELLO_TIMEOUT).await?;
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
