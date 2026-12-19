//! The `supervisor` slice: the process supervisor (task 3.1, design
//! §12b.4.1). One [`ProcessSupervisor`] per `supervisorId`, which Node mints
//! once per `CompanyRuntime` (one per open folder), so closing folder A never
//! touches folder B's runs. Each instance belongs to the Node generation that
//! created it and is disposed when that generation ends.
//!
//! Methods take `{supervisorId, ...}` and answer the shapes of
//! `server/src/company/processSupervisor.ts`; refusals are `CompanyError`s
//! with Node's codes. A run's ports (`persist`, `shutdownBridge`, `abort`,
//! `closePty`, `isQuiescent`) close over Node's runner, so they are reverse
//! calls `supervisor.port {supervisorId, runId, port, runEpoch, run?}`.
//! `getRun` lets the stub re-read a record after a refused `pause`/`kill`
//! (the refusal leaves the run `blocked`, which Node's `getRun` would show).
//!
//! Admission order (§12b.2): every method runs its synchronous part in the
//! RPC read loop, so `registerRun`/`notifyExit` apply at once and the
//! `pausing`/`stopping` transition of `pause`/`kill` happens before a
//! later request is read (the future is polled once at admission). That is
//! why a `notifyExit` sent while a pause waits for quiescence ends the pause
//! as Node's does (TC-CONF-SUP-ORDER-01). Synchronous parts never read the
//! OS: `registerRun` lists the run at once and reads its lineage on the
//! blocking pool, and every ownership check waits for that read (Node's
//! `settleCapture`); its answer carries the `startTime` it recorded, which
//! the stub sends back when it registers the run again after a reconnect.
//!
//! An instance is created only for the generation of the connected peer and
//! never for one that has closed, so a frame read after its Node child ended
//! cannot leave a supervisor nobody disposes.

use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::io::Write as _;
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, SystemTime};

use chrono::{DateTime, SecondsFormat, Utc};
use pa_os::supervisor::{
    ExitDetail, NativeOs, PortError, PortFuture, ProcessOs, ProcessSupervisor, RegisterRun, Role,
    RunPorts, RunRecord, RunState, ShutdownReport, SupervisorError, SupervisorOptions, Verdict,
};
use pa_rpc::{BoxFuture, Hub, Registry, RpcError, Service};
use serde_json::{Value, json};

use crate::slices::SliceHandles;

/// The slice name: RPC prefix and `PIXEL_AGENTS_RUST_SERVICES` token.
pub const NAME: &str = "supervisor";

/// Deadline of one reverse port call into Node. Node awaits its ports with
/// no deadline; the bridge shutdown is bounded by the dispose grace anyway.
const PORT_DEADLINE: Duration = Duration::from_secs(60);

/// The line that proves a contract run was served by Rust (§12b.1.6).
const ATTACHED_LINE: &str = "pa-services: supervisor attached";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One Node `CompanyRuntime`'s supervisor.
struct Instance {
    generation: u64,
    supervisor: Arc<ProcessSupervisor>,
}

/// Instances by `supervisorId`, and the generations already closed.
#[derive(Default)]
struct State {
    instances: HashMap<String, Instance>,
    closed: BTreeSet<u64>,
}

/// Supervisor instances by `supervisorId`.
pub struct Supervisors {
    hub: Hub,
    os: Arc<dyn ProcessOs>,
    state: Mutex<State>,
}

impl Supervisors {
    /// Supervisors on the real OS.
    #[must_use]
    pub fn new(hub: Hub) -> Self {
        Self::with_os(hub, Arc::new(NativeOs))
    }

    /// Supervisors on `os` (tests inject a fake).
    #[must_use]
    pub fn with_os(hub: Hub, os: Arc<dyn ProcessOs>) -> Self {
        Self {
            hub,
            os,
            state: Mutex::default(),
        }
    }

    /// Disposes every supervisor of `generation` (its Node child ended): the
    /// ports fail at once, so each owned tree is killed after the grace.
    pub fn close_generation(&self, generation: u64) -> BoxFuture<()> {
        let ended: Vec<Arc<ProcessSupervisor>> = {
            let mut state = lock(&self.state);
            state.closed.insert(generation);
            let instances = &mut state.instances;
            let ids: Vec<String> = instances
                .iter()
                .filter(|(_, instance)| instance.generation == generation)
                .map(|(id, _)| id.clone())
                .collect();
            ids.iter()
                .filter_map(|id| instances.remove(id))
                .map(|instance| instance.supervisor)
                .collect()
        };
        Box::pin(async move {
            let tasks: Vec<_> = ended
                .into_iter()
                .map(|supervisor| tokio::spawn(async move { supervisor.dispose(None).await }))
                .collect();
            for task in tasks {
                // A panicking dispose has ended too; the others still count.
                let _ = task.await;
            }
        })
    }

    /// The instance of `id` and its generation, created for the connected
    /// generation on first use.
    ///
    /// # Errors
    /// `NotConnected` without a peer that announced a generation, or when
    /// that generation has closed (a frame read after its Node child ended).
    fn instance(&self, id: &str) -> Result<(Arc<ProcessSupervisor>, u64), RpcError> {
        let generation = self.hub.generation().ok_or(RpcError::NotConnected)?;
        let mut state = lock(&self.state);
        if state.closed.contains(&generation) {
            return Err(RpcError::NotConnected);
        }
        let instance = state
            .instances
            .entry(id.to_owned())
            .or_insert_with(|| Instance {
                generation,
                supervisor: Arc::new(ProcessSupervisor::new(SupervisorOptions {
                    os: Some(Arc::clone(&self.os)),
                    ..SupervisorOptions::default()
                })),
            });
        Ok((Arc::clone(&instance.supervisor), instance.generation))
    }

    /// The synchronous part of one call; the future only waits.
    fn dispatch(
        &self,
        method: &str,
        params: &Value,
    ) -> Result<BoxFuture<Result<Value, RpcError>>, RpcError> {
        let id = text(params, "supervisorId")?;
        let (supervisor, generation) = self.instance(id)?;
        Ok(match method {
            "create" => ready(Ok(Value::Null)),
            "registerRun" => {
                let input = self.register_input(id, generation, params)?;
                let (record, capture) = supervisor
                    .register_run_deferred(input)
                    .map_err(|error| company(&error))?;
                // The lineage read probes the OS (a `ps` spawn on macOS): off the read loop.
                let read = tokio::task::spawn_blocking(move || capture.capture());
                Box::pin(async move {
                    let reference = read.await.map_err(|error| {
                        RpcError::service("CompanyError", None, error.to_string())
                    })?;
                    let mut answer = record_json(&record);
                    answer["startTime"] = json!(reference.start_time_ms);
                    Ok(answer)
                })
            }
            "getRun" => {
                let record = supervisor.get_run(text(params, "runId")?);
                ready(Ok(record.as_ref().map_or(Value::Null, record_json)))
            }
            "notifyExit" => {
                let detail = ExitDetail {
                    exit_code: params["exitCode"]
                        .as_i64()
                        .and_then(|c| i32::try_from(c).ok()),
                    signal: params["signal"]
                        .as_i64()
                        .and_then(|s| i32::try_from(s).ok()),
                    expected: params["expected"].as_bool().unwrap_or(false),
                };
                let record = supervisor.notify_exit(text(params, "runId")?, detail);
                ready(Ok(record.as_ref().map_or(Value::Null, record_json)))
            }
            "pause" => {
                let (run_id, epoch) = (
                    text(params, "runId")?.to_owned(),
                    number(params, "runEpoch")?,
                );
                let timeout = params["quiesceTimeoutMs"]
                    .as_u64()
                    .map(Duration::from_millis);
                admit(async move {
                    let record = supervisor.pause(&run_id, epoch, timeout).await;
                    record
                        .map(|r| record_json(&r))
                        .map_err(|error| company(&error))
                })
            }
            "kill" => {
                let (run_id, epoch) = (
                    text(params, "runId")?.to_owned(),
                    number(params, "runEpoch")?,
                );
                admit(async move {
                    let record = supervisor.kill(&run_id, epoch).await;
                    record
                        .map(|r| record_json(&r))
                        .map_err(|error| company(&error))
                })
            }
            "verifyRunOwnership" => {
                let (run_id, epoch) = (
                    text(params, "runId")?.to_owned(),
                    number(params, "runEpoch")?,
                );
                // The probe reads the OS (a `ps` spawn on macOS): off the read loop.
                Box::pin(async move {
                    supervisor.settle_run(&run_id).await;
                    let verdict = tokio::task::spawn_blocking(move || {
                        supervisor.verify_run_ownership(&run_id, epoch)
                    })
                    .await
                    .map_err(|error| RpcError::service("CompanyError", None, error.to_string()))?;
                    verdict
                        .map(|v| json!(verdict_name(v)))
                        .map_err(|error| company(&error))
                })
            }
            "dispose" => {
                let grace = params["shutdownGraceMs"]
                    .as_u64()
                    .map(Duration::from_millis);
                admit(async move { Ok(report_json(&supervisor.dispose(grace).await)) })
            }
            other => return Err(RpcError::MethodNotFound(format!("{NAME}.{other}"))),
        })
    }

    fn register_input(
        &self,
        id: &str,
        generation: u64,
        params: &Value,
    ) -> Result<RegisterRun, RpcError> {
        let run_id = text(params, "runId")?.to_owned();
        let pid = u32::try_from(number(params, "pid")?)
            .map_err(|_| RpcError::InvalidParams("pid out of range".to_owned()))?;
        let ports: Option<Arc<dyn RunPorts>> =
            params["ports"].as_bool().unwrap_or(false).then(|| {
                Arc::new(NodePorts {
                    hub: self.hub.clone(),
                    generation,
                    supervisor_id: id.to_owned(),
                    run_id: run_id.clone(),
                }) as Arc<dyn RunPorts>
            });
        Ok(RegisterRun {
            run_id,
            session_id: text(params, "sessionId")?.to_owned(),
            run_epoch: number(params, "runEpoch")?,
            pid,
            image_name: text(params, "imageName")?.to_owned(),
            start_time_ms: params["startTime"].as_u64(),
            ports,
        })
    }
}

impl Service for Supervisors {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        static ATTACHED: Once = Once::new();
        ATTACHED.call_once(|| {
            // The host's stdout may be closed; the line is evidence, not a duty.
            let _ = writeln!(std::io::stdout(), "{ATTACHED_LINE}");
        });
        match self.dispatch(method, &params) {
            Ok(future) => future,
            Err(error) => ready(Err(error)),
        }
    }
}

/// A run's ports, served by Node's runner as reverse calls.
struct NodePorts {
    hub: Hub,
    generation: u64,
    supervisor_id: String,
    run_id: String,
}

impl NodePorts {
    fn call(
        &self,
        port: &'static str,
        run_epoch: u64,
        run: Option<Value>,
    ) -> PortFuture<'_, Value> {
        Box::pin(async move {
            // Taken at the next poll, inside the call's task, so the reverse
            // call gives its in-flight permit back while it waits.
            tokio::task::yield_now().await;
            // A port of an ended generation must never reach the next Node child.
            if self.hub.generation() != Some(self.generation) {
                return Err(PortError::from(RpcError::NotConnected));
            }
            let mut params = json!({
                "supervisorId": self.supervisor_id,
                "runId": self.run_id,
                "port": port,
                "runEpoch": run_epoch,
            });
            if let Some(run) = run {
                params["run"] = run;
            }
            let method = format!("{NAME}.port");
            self.hub
                .call(&method, params, PORT_DEADLINE)
                .await
                .map_err(PortError::from)
        })
    }

    fn unit(&self, port: &'static str, run_epoch: u64) -> PortFuture<'_, ()> {
        let call = self.call(port, run_epoch, None);
        Box::pin(async move { call.await.map(drop) })
    }
}

impl RunPorts for NodePorts {
    fn persist<'a>(&'a self, run: &'a RunRecord) -> PortFuture<'a, ()> {
        let call = self.call("persist", run.run_epoch, Some(record_json(run)));
        Box::pin(async move { call.await.map(drop) })
    }
    fn shutdown_bridge(&self, run_epoch: u64) -> PortFuture<'_, ()> {
        self.unit("shutdownBridge", run_epoch)
    }
    fn abort(&self, run_epoch: u64) -> PortFuture<'_, ()> {
        self.unit("abort", run_epoch)
    }
    fn close_pty(&self, run_epoch: u64) -> PortFuture<'_, ()> {
        self.unit("closePty", run_epoch)
    }
    fn is_quiescent(&self, run_epoch: u64) -> PortFuture<'_, bool> {
        let call = self.call("isQuiescent", run_epoch, None);
        Box::pin(async move { Ok(call.await?.as_bool() == Some(true)) })
    }
}

fn ready(answer: Result<Value, RpcError>) -> BoxFuture<Result<Value, RpcError>> {
    Box::pin(async move { answer })
}

/// Polls `future` once now, so its synchronous part (a state transition)
/// runs in admission order; the rest runs when the call's task polls it.
fn admit<F>(future: F) -> BoxFuture<Result<Value, RpcError>>
where
    F: Future<Output = Result<Value, RpcError>> + Send + 'static,
{
    let mut future: BoxFuture<Result<Value, RpcError>> = Box::pin(future);
    match future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(answer) => ready(answer),
        Poll::Pending => future,
    }
}

fn text<'a>(params: &'a Value, field: &str) -> Result<&'a str, RpcError> {
    params[field]
        .as_str()
        .ok_or_else(|| RpcError::InvalidParams(format!("{NAME} calls take {{{field}}}")))
}

fn number(params: &Value, field: &str) -> Result<u64, RpcError> {
    params[field]
        .as_u64()
        .ok_or_else(|| RpcError::InvalidParams(format!("{NAME} calls take a numeric {field}")))
}

/// A refusal as the `CompanyError` Node throws.
fn company(error: &SupervisorError) -> RpcError {
    let message = match error {
        // Node's message carries no cause (`processSupervisor.ts` pause).
        SupervisorError::PauseFailed { run_id, .. } => {
            format!("Pause could not abort run {run_id}")
        }
        other => other.to_string(),
    };
    RpcError::service("CompanyError", Some(error.code()), message)
}

/// `Date.prototype.toISOString` of `at`.
fn iso(at: SystemTime) -> String {
    DateTime::<Utc>::from(at).to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn state_name(state: RunState) -> &'static str {
    match state {
        RunState::Starting => "starting",
        RunState::Running => "running",
        RunState::Pausing => "pausing",
        RunState::Paused => "paused",
        RunState::Stopping => "stopping",
        RunState::Stopped => "stopped",
        RunState::Crashed => "crashed",
        RunState::Blocked => "blocked",
    }
}

fn verdict_name(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Owned => "owned",
        Verdict::Terminated => "terminated",
        Verdict::Gone => "gone",
        Verdict::Conflict => "conflict",
        Verdict::Unproven => "unproven",
    }
}

/// A `SupervisedRunRecord`.
fn record_json(record: &RunRecord) -> Value {
    json!({
        "runId": record.run_id,
        "sessionId": record.session_id,
        "runEpoch": record.run_epoch,
        "state": state_name(record.state),
        "pid": record.pid,
        "imageName": record.image_name,
        "startedAt": iso(record.started_at),
        "updatedAt": iso(record.updated_at),
        "blockedReason": record.blocked_reason.as_ref().map(|reason| json!({
            "code": reason.code,
            "message": reason.message,
        })),
        "interrupted": record.interrupted,
        "interruptionReason": record.interruption_reason,
    })
}

/// A `ShutdownReport`.
fn report_json(report: &ShutdownReport) -> Value {
    json!({
        "role": match report.role { Role::Owner => "owner", Role::Follower => "follower" },
        "runsInspected": report.runs_inspected,
        "terminated": report.terminated,
        "blocked": report.blocked.iter().map(|refusal| json!({
            "runId": refusal.run_id,
            "code": refusal.code,
            "message": refusal.message,
        })).collect::<Vec<_>>(),
        "skipped": report.skipped,
        "handlesReleased": report.handles_released,
    })
}

/// Adds this slice's service to `registry` and disposes a generation's
/// supervisors when that Node child ends.
#[must_use]
pub fn register(registry: Registry, handles: &mut SliceHandles) -> Registry {
    let service = Arc::new(Supervisors::new(registry.hub()));
    let closing = Arc::clone(&service);
    handles.on_generation_closed(Box::new(move |generation| {
        closing.close_generation(generation)
    }));
    registry.with(NAME, service)
}

#[cfg(test)]
mod tests;
