//! Test server for the TypeScript RPC client (`server/__tests__/rustRpc.test.ts`).
//!
//! Env: `PIXEL_AGENTS_RPC` (endpoint; a fresh one when unset),
//! `PIXEL_AGENTS_RPC_SECRET` (required), `ECHO_ROSTER` (comma-separated
//! initial panes). Prints `READY <endpoint>` once listening and exits when
//! stdin closes, so a dead test runner never leaves it behind.

use std::error::Error;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use pa_rpc::{BoxFuture, Endpoint, Hub, Registry, RpcError, RpcServer, Secret, Service};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Reverse calls from the echo service wait this long for Node.
const REVERSE_TIMEOUT: Duration = Duration::from_secs(5);

/// `echo.say`, `echo.sleep`, `echo.fail`, `echo.askNode` (reverse call).
struct Echo {
    hub: Hub,
}

impl Service for Echo {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        let hub = self.hub.clone();
        let method = method.to_owned();
        Box::pin(async move {
            match method.as_str() {
                "say" => Ok(params[0].clone()),
                "sleep" => {
                    tokio::time::sleep(Duration::from_millis(params[0].as_u64().unwrap_or(0)))
                        .await;
                    Ok(Value::Null)
                }
                "fail" => Err(RpcError::service(
                    "TestUserError",
                    Some("nope"),
                    "echo refused",
                )),
                "askNode" => hub.call("echo.whoami", params, REVERSE_TIMEOUT).await,
                other => Err(RpcError::MethodNotFound(other.to_owned())),
            }
        })
    }
}

/// A replica service: `roster.$replica` snapshot, `roster.startAgent`, `roster.changed` event.
struct Roster {
    hub: Hub,
    panes: Mutex<Vec<String>>,
}

impl Roster {
    fn snapshot(&self) -> Value {
        json!({ "snapshot": *self.panes.lock().unwrap_or_else(PoisonError::into_inner) })
    }

    fn start_agent(&self, pane: &str) -> Value {
        self.panes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(pane.to_owned());
        // Replica first, then the event, then (by returning) the reply: one ordered stream.
        self.hub.notify("roster.$replica", &self.snapshot());
        self.hub.notify("roster.changed", &json!({ "pane": pane }));
        json!({ "pane": pane })
    }
}

impl Service for Roster {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        let result = match method {
            "$replica" => Ok(self.snapshot()),
            "startAgent" => match params[0].as_str() {
                Some(pane) => Ok(self.start_agent(pane)),
                None => Err(RpcError::InvalidParams(
                    "startAgent(pane: string)".to_owned(),
                )),
            },
            other => Err(RpcError::MethodNotFound(other.to_owned())),
        };
        Box::pin(async move { result })
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let secret = Secret::new(std::env::var("PIXEL_AGENTS_RPC_SECRET")?);
    let endpoint = match std::env::var("PIXEL_AGENTS_RPC") {
        Ok(value) => Endpoint::new(value),
        Err(_) => Endpoint::fresh()?,
    };
    // A killed predecessor (restart test) can leave its socket file behind.
    #[cfg(unix)]
    let _ = std::fs::remove_file(endpoint.as_str());

    let panes = std::env::var("ECHO_ROSTER")
        .unwrap_or_default()
        .split(',')
        .filter(|pane| !pane.is_empty())
        .map(str::to_owned)
        .collect();
    let registry = Registry::new();
    let hub = registry.hub();
    let registry = registry
        .with("echo", Arc::new(Echo { hub: hub.clone() }))
        .with(
            "roster",
            Arc::new(Roster {
                hub,
                panes: Mutex::new(panes),
            }),
        );
    let _server = RpcServer::serve(&endpoint, secret, registry)?;

    let mut stdout = tokio::io::stdout();
    stdout
        .write_all(format!("READY {}\n", endpoint.as_str()).as_bytes())
        .await?;
    stdout.flush().await?;
    let mut sink = Vec::new();
    tokio::io::stdin().read_to_end(&mut sink).await?;
    Ok(())
}
