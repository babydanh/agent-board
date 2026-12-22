//! The ported services, in process (design §12b.4 item 10): the
//! `pa-services` registry served on a private loopback endpoint and one
//! client that plays the part Node's stubs play under `--engine node`.
//! Every `<slice>.<method>` call, every notification and every reverse call
//! keeps the protocol the conformance suites pin, so each slice runs exactly
//! the code the contract already checked against Node.
//!
//! Scope: one [`Services`] per board process (per front door); the endpoint
//! and its secret are minted per launch and never leave the process.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use pa_rpc::{Endpoint, Registry, RpcClient, RpcError, RpcServer, Secret};
use serde_json::Value;

/// Every service and slice `pa-services` serves: under `--engine rust` all of them run.
pub const ALL_SERVICES: &str = "folderPicker,herdr,ledger,usage,voice,reaper,supervisor,ompBridge,runners,library,terminal,fleet,projects,workItems,squad";

/// The generation the in-process client announces: there is one, for the whole run.
const GENERATION: u64 = 1;

/// A handler for one notification method.
pub type Listener = Arc<dyn Fn(&Value) + Send + Sync>;

/// The in-process services: the server, its one client and the notification routes.
pub struct Services {
    client: Arc<RpcClient>,
    listeners: Arc<Mutex<HashMap<String, Vec<Listener>>>>,
    // Dropping it closes the endpoint; held for the run.
    _server: RpcServer,
}

impl std::fmt::Debug for Services {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Services").finish_non_exhaustive()
    }
}

impl Services {
    /// Serves the services in `list` and connects to them; `handlers` answer
    /// their reverse calls (what Node answered before).
    ///
    /// # Errors
    /// When the loopback endpoint cannot be created or the handshake fails.
    pub async fn start(
        list: &str,
        settings: &pa_services::Settings,
        handlers: Registry,
    ) -> io::Result<Self> {
        let endpoint = Endpoint::fresh()?;
        let secret = Secret::generate()?;
        let (registry, _hooks) = pa_services::register_slices_with(Registry::new(), list, settings);
        let server = RpcServer::serve(&endpoint, secret.clone(), registry)?;
        let mut client = RpcClient::connect_as(&endpoint, secret, handlers, GENERATION)
            .await
            .map_err(|e| io::Error::other(e.to_string()))?;
        let mut notes = client.take_notifications();
        let listeners: Arc<Mutex<HashMap<String, Vec<Listener>>>> = Arc::default();
        let routes = Arc::clone(&listeners);
        tokio::spawn(async move {
            while let Some(note) = notes.recv().await {
                let targets = routes
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .get(&note.method)
                    .cloned()
                    .unwrap_or_default();
                for listener in targets {
                    listener(&note.params);
                }
            }
        });
        Ok(Self {
            client: Arc::new(client),
            listeners,
            _server: server,
        })
    }

    /// Runs `listener` for every `method` notification, in arrival order.
    pub fn on(&self, method: &str, listener: Listener) {
        self.listeners
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(method.to_owned())
            .or_default()
            .push(listener);
    }

    /// Calls `<service>.<method>`.
    ///
    /// # Errors
    /// The service's error, `Timeout` past `timeout`, or a lost connection.
    /// Follows `<service>.$replica`: subscribes, then fetches the current state.
    pub async fn mirror(&self, service: &str) -> Mirror {
        let mirror: Mirror = Arc::new(Mutex::new((-1, Value::Object(serde_json::Map::new()))));
        let method = format!("{service}.{}", pa_rpc::REPLICA_METHOD);
        let follow = Arc::clone(&mirror);
        self.on(
            &method,
            Arc::new(move |payload: &Value| apply(&follow, payload)),
        );
        match self
            .call(&method, Value::Null, Duration::from_secs(10))
            .await
        {
            Ok(payload) => apply(&mirror, &payload),
            Err(error) => eprintln!("[Pixel Agents] rust {service} replica fetch failed: {error}"),
        }
        mirror
    }

    /// Calls one method of a slice.
    ///
    /// # Errors
    /// The slice's error, or the loopback's.
    pub async fn call(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, RpcError> {
        self.client.call(method, params, timeout).await
    }
}

/// A replica the Rust services keep: the members of the newest `state` (Node's `mirror`).
pub type Mirror = Arc<Mutex<(i64, Value)>>;

fn apply(mirror: &Mirror, payload: &Value) {
    let Some(version) = payload.get("version").and_then(Value::as_i64) else {
        return;
    };
    let mut current = mirror.lock().unwrap_or_else(PoisonError::into_inner);
    if version < current.0 {
        return;
    }
    current.0 = version;
    if let (Some(target), Some(state)) = (
        current.1.as_object_mut(),
        payload.get("state").and_then(Value::as_object),
    ) {
        for (key, value) in state {
            target.insert(key.clone(), value.clone());
        }
    }
}

/// One member of a mirror (`Value::Null` before the first state).
#[must_use]
pub fn member(mirror: &Mirror, key: &str) -> Value {
    mirror
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .1
        .get(key)
        .cloned()
        .unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use serde_json::json;

    use super::*;

    #[tokio::test]
    async fn a_family_reply_comes_back_as_a_routed_notification() {
        let services = Services::start(
            "library",
            &pa_services::Settings::default(),
            Registry::new(),
        )
        .await
        .expect("loopback");
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        services.on(
            "library.reply",
            Arc::new(move |params: &Value| {
                let _ = tx.send(params.clone());
            }),
        );
        let msg = json!({ "type": "libraryAccountLogin", "requestId": "r1", "tool": "bash" });
        services
            .call(
                "library.handle",
                json!({ "socketId": "s1", "privileged": true, "msg": msg }),
                Duration::from_secs(10),
            )
            .await
            .expect("admitted");
        let reply = tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .expect("in time")
            .expect("a reply");
        assert_eq!(reply["socketId"], "s1");
        // openLogin (server/src/library/accounts.ts:98) refuses any other OS before it reads the tool.
        let reason = if cfg!(windows) {
            "Công cụ đăng nhập không hợp lệ."
        } else {
            "Mở cửa sổ đăng nhập chỉ được hỗ trợ trên Windows."
        };
        assert_eq!(
            reply["message"],
            json!({ "type": "libraryCommandResult", "requestId": "r1", "command": "login", "ok": false, "reason": reason })
        );
    }

    /// Latency of one light call over the in-process pipe (3.10 b item 8): 1000 round trips
    /// answered by the server without slice work. Run with `--ignored --nocapture`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "measurement, prints p50/p99"]
    async fn measure_light_call_latency() {
        let services = Services::start("", &pa_services::Settings::default(), Registry::new())
            .await
            .expect("loopback");
        let mut samples = Vec::with_capacity(1000);
        for _ in 0..1100 {
            let started = std::time::Instant::now();
            let _ = services
                .call("none.ping", json!([]), Duration::from_secs(5))
                .await;
            samples.push(started.elapsed());
        }
        let mut samples = samples.split_off(100); // warm-up dropped
        samples.sort();
        let at = |q: usize| samples[(samples.len() * q / 100).min(samples.len() - 1)];
        println!(
            "[latency] n={} p50={:?} p99={:?} max={:?}",
            samples.len(),
            at(50),
            at(99),
            samples[samples.len() - 1]
        );
    }

    #[tokio::test]
    async fn an_unlisted_service_is_not_served() {
        let services = Services::start("", &pa_services::Settings::default(), Registry::new())
            .await
            .expect("loopback");
        let error = services
            .call("library.handle", json!({}), Duration::from_secs(5))
            .await
            .expect_err("not listed");
        assert!(matches!(error, RpcError::MethodNotFound(_)), "{error:?}");
    }
}
