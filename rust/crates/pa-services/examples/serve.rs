//! Serves the ported services of this crate on their own, for the TypeScript
//! conformance suites (`server/__tests__/conformance/*.test.ts`).
//!
//! Env: `PIXEL_AGENTS_RPC` (endpoint; a fresh one when unset),
//! `PIXEL_AGENTS_RPC_SECRET` (required), `PIXEL_AGENTS_RUST_SERVICES` (the
//! services to serve, as the host reads it), `PA_VOICE_GROQ_URL` (the fake
//! Groq the voice suite runs on loopback). Prints `READY <endpoint>` once
//! listening and exits when stdin closes, so a dead test runner never leaves
//! it behind.
//!
//! The herdr suite adds `PA_HERDR_SLEEP_REGISTRY` (registry file),
//! `PA_HERDR_GIT` (JSON argv of the fake git) and `PA_HERDR_MANUAL_CLOCK=1`:
//! the link's timers then run on a manual clock the test drives through the
//! `herdrClock` service (`herdrClock.scheduled`/`removed` notifications,
//! `herdrClock.fire [delayMs]` and `herdrClock.sync []`).
//!
//! Every listed P3 slice is registered too (`register_slices_with`); the
//! suites end a generation with `serve.closeGeneration [generation]`, which
//! runs the slices' generation-closed hooks as the host does when a Node
//! child exits. The hello reply carries `closeWaitMs` as the host's does.
//!
//! The terminal suite adds `PA_SERVE_ORDERED_KEY_CAP` (bytes of one ordered key's queue),
//! `PA_SERVE_IN_FLIGHT` (in-flight permits of the connection), `serve.hold [ms]` (a call that
//! holds a permit that long) and `serve.resync []` (sends `rpc.resync`).
//!
//! The ledger suite adds `PA_LEDGER_GIT` and `PA_LEDGER_PYTHON` (JSON argv of the
//! fake git and the fake python) and `PA_LEDGER_POLL_MS` (a shorter poll).

use std::collections::BTreeMap;
use std::error::Error;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use pa_rpc::{
    BoxFuture, Endpoint, Hub, Registry, RpcError, RpcServer, Secret, ServeOptions, Service,
};
use pa_services::herdr::{Callback, Cancel, Scheduler};
use pa_services::slices::{CLOSE_WAIT, SliceHooks};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const CLOCK_SERVICE: &str = "herdrClock";

/// The last id handed out, and the live timers by id with their delay in ms.
type Timers = (u64, BTreeMap<u64, (u128, Callback)>);

/// Timers that run only when the test fires their delay.
struct ManualClock {
    hub: Hub,
    live: Mutex<Timers>,
}

impl ManualClock {
    fn take(&self, id: u64) -> Option<Callback> {
        let entry = self
            .live
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .1
            .remove(&id);
        entry.map(|(_, callback)| {
            self.hub
                .notify(&format!("{CLOCK_SERVICE}.removed"), &json!({ "id": id }));
            callback
        })
    }
}

/// The link's handle on the clock; cancels reach back through it.
struct ClockHandle(Arc<ManualClock>);

impl Scheduler for ClockHandle {
    fn schedule(&self, delay: Duration, callback: Callback) -> Cancel {
        let delay_ms = delay.as_millis();
        let id = {
            let mut live = self.0.live.lock().unwrap_or_else(PoisonError::into_inner);
            live.0 += 1;
            let id = live.0;
            live.1.insert(id, (delay_ms, callback));
            // Sent under the lock, so a cancel's `removed` can never overtake it.
            self.0.hub.notify(
                &format!("{CLOCK_SERVICE}.scheduled"),
                &json!({ "id": id, "delayMs": delay_ms }),
            );
            id
        };
        let clock = Arc::clone(&self.0);
        Cancel::new(move || drop(clock.take(id)))
    }
}

/// `fire [delayMs]` runs the callbacks live with that delay; `sync []` only answers.
struct ClockService(Arc<ManualClock>);

impl Service for ClockService {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        if method == "fire" {
            let delay = params.get(0).and_then(Value::as_u64).map(u128::from);
            let due: Vec<u64> = {
                let live = self.0.live.lock().unwrap_or_else(PoisonError::into_inner);
                live.1
                    .iter()
                    .filter(|(_, (ms, _))| Some(*ms) == delay)
                    .map(|(id, _)| *id)
                    .collect()
            };
            for id in due {
                if let Some(callback) = self.0.take(id) {
                    callback();
                }
            }
        }
        Box::pin(async { Ok(Value::Null) })
    }
}

/// `closeGeneration [generation]`: runs the slices' hooks for that generation; `hold [ms]`
/// answers after that long; `resync []` sends `rpc.resync`.
struct ServeControl(Arc<SliceHooks>, Hub);

impl Service for ServeControl {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        let generation = params.get(0).and_then(Value::as_u64);
        match (method, generation) {
            ("hold", Some(ms)) => Box::pin(async move {
                tokio::time::sleep(Duration::from_millis(ms)).await;
                Ok(Value::Null)
            }),
            ("resync", None) => {
                self.1.notify(pa_rpc::RESYNC, &Value::Null);
                Box::pin(async { Ok(Value::Null) })
            }
            ("closeGeneration", Some(generation)) => {
                let close = self.0.close_generation(generation);
                Box::pin(async move {
                    close.await;
                    Ok(Value::Null)
                })
            }
            _ => Box::pin(async move {
                Err(RpcError::InvalidParams(
                    "serve.closeGeneration takes [generation]".to_owned(),
                ))
            }),
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let secret = Secret::new(std::env::var("PIXEL_AGENTS_RPC_SECRET")?);
    let endpoint = match std::env::var("PIXEL_AGENTS_RPC") {
        Ok(value) => Endpoint::new(value),
        Err(_) => Endpoint::fresh()?,
    };
    let listed = std::env::var(pa_services::RUST_SERVICES_ENV).unwrap_or_default();
    let mut settings = pa_services::Settings::from_env();
    if let Ok(url) = std::env::var("PA_VOICE_GROQ_URL") {
        settings.groq_url = url;
    }
    let mut registry = Registry::new();
    if let Ok(file) = std::env::var("PA_HERDR_SLEEP_REGISTRY") {
        settings.herdr.sleep_registry_file = Some(file.into());
    }
    if let Ok(git) = std::env::var("PA_HERDR_GIT") {
        settings.herdr.git = serde_json::from_str(&git)?;
    }
    if let Ok(git) = std::env::var("PA_LEDGER_GIT") {
        settings.ledger.git = serde_json::from_str(&git)?;
    }
    if let Ok(python) = std::env::var("PA_LEDGER_PYTHON") {
        settings.ledger.python = serde_json::from_str(&python)?;
    }
    if let Ok(poll) = std::env::var("PA_LEDGER_POLL_MS") {
        settings.ledger.poll_interval = Some(Duration::from_millis(poll.parse()?));
    }
    if std::env::var("PA_HERDR_MANUAL_CLOCK").is_ok_and(|value| value == "1") {
        let clock = Arc::new(ManualClock {
            hub: registry.hub(),
            live: Mutex::new((0, BTreeMap::new())),
        });
        settings.herdr.scheduler = Some(Arc::new(ClockHandle(Arc::clone(&clock))));
        registry = registry.with(CLOCK_SERVICE, Arc::new(ClockService(clock)));
    }
    let (registry, hooks) = pa_services::register_slices_with(registry, &listed, &settings);
    let hub = registry.hub();
    let registry = registry.with("serve", Arc::new(ServeControl(Arc::new(hooks), hub)));
    let mut options = ServeOptions {
        close_wait: Some(CLOSE_WAIT),
        ..ServeOptions::default()
    };
    // The terminal suite shrinks the per-key input queue to make it overflow.
    if let Ok(cap) = std::env::var("PA_SERVE_ORDERED_KEY_CAP") {
        options.ordered_key_cap_bytes = cap.parse()?;
    }
    if let Ok(permits) = std::env::var("PA_SERVE_IN_FLIGHT") {
        options.max_in_flight = permits.parse()?;
    }
    let _server = RpcServer::serve_with(&endpoint, secret, registry, options)?;

    let mut stdout = tokio::io::stdout();
    stdout
        .write_all(format!("READY {}\n", endpoint.as_str()).as_bytes())
        .await?;
    stdout.flush().await?;
    let mut sink = Vec::new();
    tokio::io::stdin().read_to_end(&mut sink).await?;
    Ok(())
}
