//! Host-to-Node RPC: JSON-RPC 2.0 over NDJSON on a named pipe or unix socket.
//!
//! One connection carries both directions. Every frame a side sends goes
//! through one FIFO, so a reply never overtakes a notification sent before it.
//! The first frame must be `rpc.hello` with the per-launch secret.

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
use tokio::io::BufReader;
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

pub use error::{RpcError, UNAUTHORIZED};
pub use handshake::{HELLO, PROTOCOL_VERSION, Secret};
pub use peer::RESYNC;
pub use replica::{REPLICA_METHOD, Replica};
pub use transport::{AsyncStream, Endpoint, RpcStream};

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

/// Reaches every connected peer: notifications go to all, reverse calls to
/// the newest live one.
#[derive(Clone, Default)]
pub struct Hub {
    peers: Arc<Mutex<Vec<Arc<Peer>>>>,
}

impl Hub {
    /// Queues a notification on every connection; it is written after anything
    /// queued before it and before any reply queued after it.
    pub fn notify(&self, method: &str, params: &Value) {
        let frame = codec::notification(method, params);
        let mut peers = lock(&self.peers);
        peers.retain(|peer| !peer.is_closed());
        for peer in peers.iter() {
            peer.push_notification(&frame);
        }
    }

    /// Reverse call into the newest connected peer.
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
        let peer = lock(&self.peers)
            .iter()
            .rev()
            .find(|peer| !peer.is_closed())
            .cloned();
        peer.ok_or(RpcError::NotConnected)?
            .call(method, &params, timeout)
            .await
    }

    fn attach(&self, peer: Arc<Peer>) {
        lock(&self.peers).push(peer);
    }

    fn close_all(&self) {
        for peer in lock(&self.peers).drain(..) {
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

/// Runs the handshake; only an authenticated connection becomes a peer.
async fn admit(stream: RpcStream, secret: Secret, registry: Registry, options: ServeOptions) {
    let (read, mut writer) = tokio::io::split(stream);
    let mut reader = BufReader::new(read);
    let verdict = tokio::time::timeout(
        options.handshake_timeout,
        handshake::accept(&mut reader, &mut writer, &secret),
    )
    .await;
    if !matches!(verdict, Ok(Ok(()))) {
        return;
    }
    let hub = registry.hub();
    let inbound = Inbound {
        registry,
        notifications: None,
    };
    Peer::start(reader, writer, inbound, &options.limits(), Some(&hub));
}

/// The connecting end (Node in production; Rust in tests and tools).
pub struct RpcClient {
    peer: Arc<Peer>,
    notifications: mpsc::UnboundedReceiver<Notification>,
}

/// Time the server has to answer the hello.
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);

impl RpcClient {
    /// Connects and authenticates; `handlers` serve reverse calls.
    ///
    /// # Errors
    /// `NotConnected` when nothing listens, `Unauthorized` on a wrong secret.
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
