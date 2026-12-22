//! The herdr link (`server/src/herdr/herdrLink.ts`), served to Node as the
//! `herdr` service: `snapshot()` is the replica, `onAgents`/`onScreen` are
//! the `herdr.agents`/`herdr.screen` notifications, and Node answers the
//! reverse call `herdr.workspaceFor [cwd]` (design §5.5-5.8).

mod error;
mod info;
mod json;
mod link;
pub(crate) mod node_path;
mod roster;
mod schedule;
mod sleep;
mod transcript;
mod validate;
mod wire;

use std::path::PathBuf;
use std::sync::Arc;

use pa_rpc::{BoxFuture, Hub, RpcError, Service};
use serde_json::Value;

pub use schedule::{Callback, Cancel, Scheduler};
// For the slices that require herdr (work items start agents and map its failures, §12b.3).
pub(crate) use link::AgentStart as HerdrAgentStart;

pub(crate) use self::error::HerdrError;
use self::link::{AgentStart, CliStart, Link, LinkOptions};
use self::node_path::Style;

/// The service name: RPC prefix and `PIXEL_AGENTS_RUST_SERVICES` token.
pub const NAME: &str = "herdr";

/// Where the link reaches herdr, git and the omp files; production uses the defaults.
#[derive(Clone, Default)]
pub struct HerdrSettings {
    /// herdr socket path; resolved from the environment as herdr's CLI does when unset.
    pub socket_path: Option<String>,
    /// The sleep registry; `~/.omp/agent/omp-ngu.json` when unset.
    pub sleep_registry_file: Option<PathBuf>,
    /// The wake script a deep-slept session reopens with; `~/.omp/scripts/cho-omp.ps1` when unset.
    pub wake_stub_file: Option<String>,
    /// The git program and its leading arguments; `git` on PATH when empty.
    pub git: Vec<String>,
    /// Runs every timer of the link; tokio's clock when unset.
    pub scheduler: Option<Arc<dyn Scheduler>>,
}

impl std::fmt::Debug for HerdrSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HerdrSettings")
            .field("socket_path", &self.socket_path)
            .field("sleep_registry_file", &self.sleep_registry_file)
            .field("wake_stub_file", &self.wake_stub_file)
            .field("git", &self.git)
            .field("scheduler", &self.scheduler.is_some())
            .finish()
    }
}

/// The `herdr` service.
pub struct Herdr {
    link: Arc<Link>,
}

impl std::fmt::Debug for Herdr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Herdr").finish_non_exhaustive()
    }
}

impl Herdr {
    /// A stopped link; Node's `start` connects it.
    #[must_use]
    pub fn new(hub: Hub, settings: &HerdrSettings) -> Self {
        let home = std::env::home_dir().unwrap_or_default();
        let home_text = home.to_string_lossy().into_owned();
        let env = |key: &str| std::env::var(key).ok();
        let socket_path = settings
            .socket_path
            .clone()
            .unwrap_or_else(|| wire::resolve_socket_path(&env, Style::NATIVE, &home_text));
        let omp = home.join(".omp");
        let options = LinkOptions {
            endpoint: wire::endpoint(&socket_path, Style::NATIVE),
            scheduler: settings
                .scheduler
                .clone()
                .unwrap_or_else(|| Arc::new(schedule::TokioScheduler)),
            git: if settings.git.is_empty() {
                vec!["git".to_owned()]
            } else {
                settings.git.clone()
            },
            sleep_registry_file: settings
                .sleep_registry_file
                .clone()
                .unwrap_or_else(|| omp.join("agent").join("omp-ngu.json")),
            wake_stub_file: settings.wake_stub_file.clone().unwrap_or_else(|| {
                omp.join("scripts")
                    .join("cho-omp.ps1")
                    .to_string_lossy()
                    .into_owned()
            }),
        };
        Self {
            link: Link::new(hub, options),
        }
    }

    /// The link, for the slices that require herdr (work items, §12b.3).
    pub(crate) fn link(&self) -> &Arc<Link> {
        &self.link
    }
}

/// What the projects engine asks of herdr in process (task 3.6).
impl Herdr {
    /// The herdr roster Node's `herdr.snapshot()` returns (`{agents, sleeping, …}`), if read yet.
    pub(crate) fn roster(&self) -> Value {
        self.link
            .replica_snapshot()
            .pointer("/state/snapshot")
            .cloned()
            .unwrap_or(Value::Null)
    }

    /// `startAgent {cwd, kind, name, args?, prompt?}`, checked as the RPC call is: the pane id, or
    /// the refusal's message.
    pub(crate) async fn start_agent_with(&self, input: Value) -> Result<String, String> {
        let start = agent_start(&Value::Array(vec![input])).map_err(|error| error.message)?;
        self.link
            .start_agent(start)
            .await
            .map_err(|error| error.message)
    }

    /// `startCli {cwd, name, command, prompt?}`, checked as the RPC call is.
    pub(crate) async fn start_cli_with(&self, input: Value) -> Result<String, String> {
        let start = cli_start(&Value::Array(vec![input])).map_err(|error| error.message)?;
        self.link
            .start_cli(start)
            .await
            .map_err(|error| error.message)
    }
}

/// Positional argument `index` of a call.
fn arg(params: &Value, index: usize) -> Option<&Value> {
    params.get(index).filter(|value| !value.is_null())
}

fn text_arg(params: &Value, index: usize) -> Result<String, HerdrError> {
    arg(params, index)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| HerdrError::invalid("Tham số không hợp lệ."))
}

fn optional_text(params: &Value, index: usize) -> Result<Option<String>, HerdrError> {
    match arg(params, index) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(HerdrError::invalid("Tham số không hợp lệ.")),
    }
}

fn input_text(input: &Value, key: &str) -> Result<String, HerdrError> {
    text_arg(
        &Value::from(vec![input.get(key).cloned().unwrap_or_default()]),
        0,
    )
}

fn input_prompt(input: &Value) -> Result<Option<String>, HerdrError> {
    let prompt = optional_text(
        &Value::from(vec![input.get("prompt").cloned().unwrap_or_default()]),
        0,
    )?;
    if let Some(text) = &prompt {
        validate::prompt(text)?;
    }
    Ok(prompt)
}

fn agent_start(params: &Value) -> Result<AgentStart, HerdrError> {
    let input = arg(params, 0).cloned().unwrap_or_default();
    let name = input_text(&input, "name")?;
    validate::agent_name(&name)?;
    let prompt = input_prompt(&input)?;
    let args = match input.get("args").filter(|args| !args.is_null()) {
        None => Vec::new(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| HerdrError::invalid("Tham số không hợp lệ."))?,
        Some(_) => return Err(HerdrError::invalid("Tham số không hợp lệ.")),
    };
    Ok(AgentStart {
        cwd: input_text(&input, "cwd")?,
        kind: input_text(&input, "kind")?,
        name,
        args,
        prompt,
    })
}

fn cli_start(params: &Value) -> Result<CliStart, HerdrError> {
    let input = arg(params, 0).cloned().unwrap_or_default();
    let name = input_text(&input, "name")?;
    validate::agent_name(&name)?;
    let command = input_text(&input, "command")?;
    validate::cli_command(&command)?;
    Ok(CliStart {
        cwd: input_text(&input, "cwd")?,
        name,
        command,
        prompt: input_prompt(&input)?,
    })
}

/// Runs `work` as the reply future, its `HerdrError` mapped onto the wire.
fn reply<F>(work: F) -> BoxFuture<Result<Value, RpcError>>
where
    F: std::future::Future<Output = Result<Value, HerdrError>> + Send + 'static,
{
    Box::pin(async move { work.await.map_err(RpcError::from) })
}

fn done(outcome: Result<(), HerdrError>) -> Result<Value, HerdrError> {
    outcome.map(|()| Value::Null)
}

impl Service for Herdr {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        let link = Arc::clone(&self.link);
        match method {
            pa_rpc::REPLICA_METHOD => {
                let snapshot = link.replica_snapshot();
                Box::pin(async move { Ok(snapshot) })
            }
            // start, stop and watch change state here, in frame order (§5.8.2).
            "start" => {
                link.start();
                reply(async { Ok(Value::Null) })
            }
            "stop" => {
                link.stop();
                reply(async { Ok(Value::Null) })
            }
            "watch" => {
                let outcome = validate::pane_id(arg(&params, 0)).map(|pane| {
                    let watching = arg(&params, 1).and_then(Value::as_bool).unwrap_or(false);
                    link.watch(&pane, watching);
                });
                reply(async move { done(outcome) })
            }
            "rescope" => reply(async move {
                link.rescope().await;
                Ok(Value::Null)
            }),
            _ => Self::pane_call(link, method, params),
        }
    }
}

impl Herdr {
    fn pane_call(
        link: Arc<Link>,
        method: &str,
        params: Value,
    ) -> BoxFuture<Result<Value, RpcError>> {
        match method {
            "read" => reply(async move {
                let pane = validate::pane_id(arg(&params, 0))?;
                let lines = validate::lines(arg(&params, 1))?;
                link.read(&pane, lines).await
            }),
            "prompt" => reply(async move {
                let pane = validate::pane_id(arg(&params, 0))?;
                let text = text_arg(&params, 1)?;
                validate::prompt(&text)?;
                done(link.prompt(&pane, &text).await)
            }),
            "keys" => reply(async move {
                let pane = validate::pane_id(arg(&params, 0))?;
                let keys = validate::keys(arg(&params, 1))?;
                done(link.keys(&pane, keys).await)
            }),
            "focus" => reply(async move {
                let pane = validate::pane_id(arg(&params, 0))?;
                done(link.focus(&pane).await)
            }),
            "rename" => reply(async move {
                let pane = validate::pane_id(arg(&params, 0))?;
                let name = text_arg(&params, 1)?;
                validate::agent_name(&name)?;
                done(link.rename(&pane, &name).await)
            }),
            "info" => reply(async move {
                let pane = validate::pane_id(arg(&params, 0))?;
                link.info(&pane).await
            }),
            "close" => reply(async move {
                let pane = validate::pane_id(arg(&params, 0))?;
                done(link.close(&pane).await)
            }),
            _ => Self::start_call(link, method, params),
        }
    }

    fn start_call(
        link: Arc<Link>,
        method: &str,
        params: Value,
    ) -> BoxFuture<Result<Value, RpcError>> {
        match method {
            "wake" => reply(async move {
                let pane = validate::pane_id(arg(&params, 0))?;
                let prompt = optional_text(&params, 1)?;
                if let Some(text) = &prompt {
                    validate::wake_prompt(text)?;
                }
                link.wake(&pane, prompt.as_deref()).await.map(Value::from)
            }),
            "startAgent" => reply(async move {
                let input = agent_start(&params)?;
                link.start_agent(input).await.map(Value::from)
            }),
            "startCli" => reply(async move {
                let input = cli_start(&params)?;
                link.start_cli(input).await.map(Value::from)
            }),
            other => {
                let missing = RpcError::MethodNotFound(other.to_owned());
                Box::pin(async move { Err(missing) })
            }
        }
    }
}
