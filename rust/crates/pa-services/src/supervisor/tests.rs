//! The supervisor slice over a real RPC connection with a fake OS: runs
//! registered by `supervisorId`, ports reached in Node as reverse calls,
//! Node's error codes, admission order and the generation close.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pa_os::supervisor::{
    ProbeResult, ProcessIdentity, ProcessOs, Signal, SignalTarget, StartTimeSource,
};
use pa_rpc::{BoxFuture, Endpoint, Registry, RpcClient, RpcError, RpcServer, Secret, Service};
use serde_json::{Value, json};

use super::Supervisors;

const CALL: Duration = Duration::from_secs(20);
const IMAGE: &str = "omp.exe";
/// The generation the test peer announces, as the host's Node child does.
const GENERATION: u64 = 4;

/// Processes that exist until signalled.
#[derive(Default)]
struct FakeOs {
    live: Mutex<HashMap<u32, u64>>,
    /// A probe of this pid takes this long, once (a `ps` spawn on macOS).
    slow: Mutex<HashMap<u32, Duration>>,
}

impl FakeOs {
    fn spawn(&self, pid: u32) {
        self.respawn(pid, 1_000 + u64::from(pid));
    }
    /// `pid` now runs a process that started at `start` (a reused pid).
    fn respawn(&self, pid: u32, start: u64) {
        self.live.lock().unwrap().insert(pid, start);
    }
    fn slow_once(&self, pid: u32, delay: Duration) {
        self.slow.lock().unwrap().insert(pid, delay);
    }
    fn alive(&self, pid: u32) -> bool {
        self.live.lock().unwrap().contains_key(&pid)
    }
}

impl ProcessOs for FakeOs {
    fn probe(&self, pid: u32) -> ProbeResult {
        let delay = self.slow.lock().unwrap().remove(&pid);
        if let Some(delay) = delay {
            std::thread::sleep(delay);
        }
        match self.live.lock().unwrap().get(&pid) {
            Some(start) => ProbeResult::Running(ProcessIdentity {
                pid,
                image_name: IMAGE.to_owned(),
                image_name_truncated: false,
                start_time_ms: Some(*start),
                start_time_source: StartTimeSource::FileTime,
                process_group_id: None,
            }),
            None => ProbeResult::Absent,
        }
    }
    fn signal(&self, target: SignalTarget, _signal: Signal) -> std::io::Result<()> {
        if let SignalTarget::Process { pid, .. } = target {
            self.live.lock().unwrap().remove(&pid);
        }
        Ok(())
    }
}

/// Node's side of the ports: records each call, answers `isQuiescent` with `quiet`.
struct NodePortsFake {
    calls: Mutex<Vec<String>>,
    quiet: AtomicBool,
}

impl Service for NodePortsFake {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        let port = params["port"].as_str().unwrap_or_default().to_owned();
        self.calls.lock().unwrap().push(format!(
            "{method} {} {} {port}",
            params["supervisorId"].as_str().unwrap_or_default(),
            params["runId"].as_str().unwrap_or_default()
        ));
        let answer = if port == "isQuiescent" {
            json!(self.quiet.load(Ordering::SeqCst))
        } else {
            Value::Null
        };
        Box::pin(async move { Ok(answer) })
    }
}

struct Harness {
    _server: RpcServer,
    client: RpcClient,
    os: Arc<FakeOs>,
    node: Arc<NodePortsFake>,
    service: Arc<Supervisors>,
}

async fn harness() -> Harness {
    let os = Arc::new(FakeOs::default());
    let registry = Registry::new();
    let service = Arc::new(Supervisors::with_os(registry.hub(), os.clone()));
    let registry = registry.with(super::NAME, service.clone());
    let endpoint = Endpoint::fresh().unwrap();
    let secret = Secret::generate().unwrap();
    let server = RpcServer::serve(&endpoint, secret.clone(), registry).unwrap();
    let node = Arc::new(NodePortsFake {
        calls: Mutex::default(),
        quiet: AtomicBool::new(true),
    });
    let handlers = Registry::new().with(super::NAME, node.clone());
    let client = RpcClient::connect_as(&endpoint, secret, handlers, GENERATION)
        .await
        .unwrap();
    Harness {
        _server: server,
        client,
        os,
        node,
        service,
    }
}

impl Harness {
    async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        self.client
            .call(&format!("supervisor.{method}"), params, CALL)
            .await
    }

    async fn register(&self, supervisor: &str, run: &str, pid: u32) {
        self.os.spawn(pid);
        self.call(
            "registerRun",
            json!({ "supervisorId": supervisor, "runId": run, "sessionId": "s1",
                    "runEpoch": 1, "pid": pid, "imageName": IMAGE, "ports": true }),
        )
        .await
        .unwrap();
    }

    fn port_calls(&self) -> Vec<String> {
        self.node.calls.lock().unwrap().clone()
    }
}

fn instance_count(service: &Supervisors) -> usize {
    super::lock(&service.state).instances.len()
}

fn company_code(error: &RpcError) -> Option<(&str, Option<&str>)> {
    match error {
        RpcError::Service { class, code, .. } => Some((class.as_str(), code.as_deref())),
        _ => None,
    }
}

#[tokio::test]
async fn register_run_should_answer_the_node_record_shape() {
    let h = harness().await;
    h.os.spawn(7);
    let record = h
        .call(
            "registerRun",
            json!({ "supervisorId": "a", "runId": "r1", "sessionId": "s1", "runEpoch": 3,
                    "pid": 7, "imageName": "C:/tools/omp.exe", "ports": true }),
        )
        .await
        .unwrap();
    assert_eq!(
        (
            &record["state"],
            &record["imageName"],
            &record["runEpoch"],
            record["startedAt"]
                .as_str()
                .is_some_and(|at| at.ends_with('Z')),
            &record["blockedReason"],
        ),
        (
            &json!("starting"),
            &json!("omp.exe"),
            &json!(3),
            true,
            &Value::Null
        )
    );
}

#[tokio::test]
async fn a_second_registration_should_be_refused_with_the_node_code() {
    let h = harness().await;
    h.register("a", "r1", 7).await;
    let error = h
        .call(
            "registerRun",
            json!({ "supervisorId": "a", "runId": "r1", "sessionId": "s1", "runEpoch": 1,
                    "pid": 7, "imageName": IMAGE, "ports": true }),
        )
        .await
        .unwrap_err();
    assert_eq!(
        company_code(&error),
        Some(("CompanyError", Some("company_run_already_registered")))
    );
}

#[tokio::test]
async fn kill_should_close_the_pty_in_node_and_end_the_owned_process() {
    let h = harness().await;
    h.register("a", "r1", 7).await;
    let record = h
        .call(
            "kill",
            json!({ "supervisorId": "a", "runId": "r1", "runEpoch": 1 }),
        )
        .await
        .unwrap();
    assert_eq!(
        (
            &record["state"],
            &record["runEpoch"],
            h.os.alive(7),
            h.port_calls()
        ),
        (
            &json!("stopped"),
            &json!(2),
            false,
            vec!["port a r1 closePty".to_owned()]
        )
    );
}

#[tokio::test]
async fn a_stale_epoch_should_be_refused_with_the_node_code() {
    let h = harness().await;
    h.register("a", "r1", 7).await;
    let error = h
        .call(
            "kill",
            json!({ "supervisorId": "a", "runId": "r1", "runEpoch": 9 }),
        )
        .await
        .unwrap_err();
    assert_eq!(
        company_code(&error),
        Some(("CompanyError", Some("stale_run_epoch")))
    );
}

#[tokio::test]
async fn pause_should_reach_abort_and_is_quiescent_in_node() {
    let h = harness().await;
    h.register("a", "r1", 7).await;
    let record = h
        .call(
            "pause",
            json!({ "supervisorId": "a", "runId": "r1", "runEpoch": 1 }),
        )
        .await
        .unwrap();
    assert_eq!(
        (&record["state"], h.port_calls()),
        (
            &json!("paused"),
            vec![
                "port a r1 abort".to_owned(),
                "port a r1 isQuiescent".to_owned()
            ]
        )
    );
}

#[tokio::test]
async fn tc_conf_sup_order_01_notify_exit_ends_a_waiting_pause_at_once() {
    let h = harness().await;
    h.register("a", "r1", 7).await;
    h.node.quiet.store(false, Ordering::SeqCst);
    let started = Instant::now();
    let pause = h.call(
        "pause",
        json!({ "supervisorId": "a", "runId": "r1", "runEpoch": 1 }),
    );
    let exit = h.call(
        "notifyExit",
        json!({ "supervisorId": "a", "runId": "r1", "exitCode": 1 }),
    );
    let (paused, exited) = tokio::join!(pause, exit);
    let paused = paused.unwrap();
    assert_eq!(
        (
            &paused["state"],
            &paused["blockedReason"]["code"],
            &exited.unwrap()["state"],
            started.elapsed() < Duration::from_secs(10)
        ),
        (
            &json!("blocked"),
            &json!("quiesce_timeout"),
            &json!("stopped"),
            true
        )
    );
}

#[tokio::test]
async fn tc_conf_sup_two_01_disposing_one_supervisor_leaves_the_other_runs() {
    let h = harness().await;
    h.register("a", "r1", 7).await;
    h.register("b", "r2", 8).await;
    let report = h
        .call("dispose", json!({ "supervisorId": "a" }))
        .await
        .unwrap();
    let verdict = h
        .call(
            "verifyRunOwnership",
            json!({ "supervisorId": "b", "runId": "r2", "runEpoch": 1 }),
        )
        .await
        .unwrap();
    assert_eq!(
        (&report["terminated"], h.os.alive(7), h.os.alive(8), verdict),
        (&json!(["r1"]), false, true, json!("owned"))
    );
}

#[tokio::test]
async fn verify_should_find_a_recycled_pid_a_conflict() {
    let h = harness().await;
    h.os.spawn(7);
    h.call(
        "registerRun",
        json!({ "supervisorId": "a", "runId": "r1", "sessionId": "s1", "runEpoch": 1,
                "pid": 7, "imageName": IMAGE, "startTime": 5, "ports": true }),
    )
    .await
    .unwrap();
    let verdict = h
        .call(
            "verifyRunOwnership",
            json!({ "supervisorId": "a", "runId": "r1", "runEpoch": 1 }),
        )
        .await
        .unwrap();
    assert_eq!(verdict, json!("conflict"));
}

#[tokio::test]
async fn closing_a_generation_should_dispose_its_supervisors() {
    let h = harness().await;
    h.register("a", "r1", 7).await;
    h.service.close_generation(GENERATION).await;
    assert!(!h.os.alive(7));
}

#[tokio::test]
async fn closing_another_generation_should_leave_the_runs() {
    let h = harness().await;
    h.register("a", "r1", 7).await;
    h.service.close_generation(GENERATION + 1).await;
    assert!(h.os.alive(7));
}

#[tokio::test]
async fn a_call_without_a_supervisor_id_should_be_invalid() {
    let h = harness().await;
    let error = h
        .call("kill", json!({ "runId": "r1", "runEpoch": 1 }))
        .await;
    assert!(
        matches!(error, Err(RpcError::InvalidParams(_))),
        "{error:?}"
    );
}

#[tokio::test]
async fn get_run_should_read_the_blocked_record_after_a_refused_kill() {
    let h = harness().await;
    h.os.spawn(7);
    h.call(
        "registerRun",
        json!({ "supervisorId": "a", "runId": "r1", "sessionId": "s1", "runEpoch": 1,
                "pid": 7, "imageName": IMAGE, "startTime": 5, "ports": true }),
    )
    .await
    .unwrap();
    let refused = h
        .call(
            "kill",
            json!({ "supervisorId": "a", "runId": "r1", "runEpoch": 1 }),
        )
        .await
        .unwrap_err();
    let record = h
        .call("getRun", json!({ "supervisorId": "a", "runId": "r1" }))
        .await
        .unwrap();
    assert_eq!(
        (company_code(&refused), &record["state"], h.os.alive(7)),
        (
            Some(("CompanyError", Some("ownership_conflict"))),
            &json!("blocked"),
            true
        )
    );
}

#[tokio::test]
async fn get_run_should_answer_null_for_an_unknown_run() {
    let h = harness().await;
    let record = h
        .call("getRun", json!({ "supervisorId": "a", "runId": "nope" }))
        .await
        .unwrap();
    assert_eq!(record, Value::Null);
}

#[tokio::test]
async fn register_run_should_answer_the_start_time_it_recorded() {
    let h = harness().await;
    h.os.spawn(7);
    let record = h
        .call(
            "registerRun",
            json!({ "supervisorId": "a", "runId": "r1", "sessionId": "s1", "runEpoch": 1,
                    "pid": 7, "imageName": IMAGE, "ports": true }),
        )
        .await
        .unwrap();
    assert_eq!(record["startTime"], json!(1_007));
}

#[tokio::test]
async fn register_run_should_not_hold_the_read_loop_while_the_os_is_read() {
    let h = harness().await;
    h.os.spawn(7);
    h.os.slow_once(7, Duration::from_secs(2));
    let register = h.call(
        "registerRun",
        json!({ "supervisorId": "a", "runId": "r1", "sessionId": "s1", "runEpoch": 1,
                "pid": 7, "imageName": IMAGE, "ports": true }),
    );
    let read = async {
        let started = Instant::now();
        let record = h
            .call("getRun", json!({ "supervisorId": "a", "runId": "r1" }))
            .await
            .unwrap();
        (record, started.elapsed())
    };
    let (registered, (record, elapsed)) = tokio::join!(register, read);
    registered.unwrap();
    assert_eq!(
        (&record["state"], elapsed < Duration::from_secs(1)),
        (&json!("starting"), true),
        "getRun took {elapsed:?}"
    );
}

#[tokio::test]
async fn a_kill_admitted_before_the_lineage_read_should_wait_for_it_and_kill() {
    let h = harness().await;
    h.os.spawn(7);
    h.os.slow_once(7, Duration::from_millis(500));
    let register = h.call(
        "registerRun",
        json!({ "supervisorId": "a", "runId": "r1", "sessionId": "s1", "runEpoch": 1,
                "pid": 7, "imageName": IMAGE, "ports": true }),
    );
    let kill = h.call(
        "kill",
        json!({ "supervisorId": "a", "runId": "r1", "runEpoch": 1 }),
    );
    let (registered, killed) = tokio::join!(register, kill);
    registered.unwrap();
    assert_eq!(
        (&killed.unwrap()["state"], h.os.alive(7)),
        (&json!("stopped"), false)
    );
}

#[tokio::test]
async fn verify_admitted_before_the_lineage_read_should_wait_for_it() {
    let h = harness().await;
    h.os.spawn(7);
    h.os.slow_once(7, Duration::from_millis(500));
    let register = h.call(
        "registerRun",
        json!({ "supervisorId": "a", "runId": "r1", "sessionId": "s1", "runEpoch": 1,
                "pid": 7, "imageName": IMAGE, "ports": true }),
    );
    let verify = h.call(
        "verifyRunOwnership",
        json!({ "supervisorId": "a", "runId": "r1", "runEpoch": 1 }),
    );
    let (registered, verdict) = tokio::join!(register, verify);
    registered.unwrap();
    assert_eq!(verdict.unwrap(), json!("owned"));
}

#[tokio::test]
async fn a_registration_sent_again_with_its_start_time_should_refuse_a_reused_pid() {
    let h = harness().await;
    h.os.spawn(7);
    let first = h
        .call(
            "registerRun",
            json!({ "supervisorId": "a", "runId": "r1", "sessionId": "s1", "runEpoch": 1,
                    "pid": 7, "imageName": IMAGE, "ports": true }),
        )
        .await
        .unwrap();
    // The run's process exited and its pid now names a stranger of the same image.
    h.os.respawn(7, 90_000);
    // A Rust that lost the run (a restarted host) gets the stub's re-send.
    h.call(
        "registerRun",
        json!({ "supervisorId": "b", "runId": "r1", "sessionId": "s1", "runEpoch": 1,
                "pid": 7, "imageName": IMAGE, "startTime": first["startTime"], "ports": true }),
    )
    .await
    .unwrap();
    let refused = h
        .call(
            "kill",
            json!({ "supervisorId": "b", "runId": "r1", "runEpoch": 1 }),
        )
        .await
        .unwrap_err();
    assert_eq!(
        (company_code(&refused), h.os.alive(7)),
        (Some(("CompanyError", Some("ownership_conflict"))), true)
    );
}

#[tokio::test]
async fn a_frame_read_after_its_generation_closed_should_build_no_supervisor() {
    let h = harness().await;
    h.register("a", "r1", 7).await;
    h.service.close_generation(GENERATION).await;
    h.os.spawn(8);
    let late = h
        .call(
            "registerRun",
            json!({ "supervisorId": "b", "runId": "r2", "sessionId": "s1", "runEpoch": 1,
                    "pid": 8, "imageName": IMAGE, "ports": true }),
        )
        .await;
    assert!(matches!(late, Err(RpcError::NotConnected)), "{late:?}");
    assert_eq!(instance_count(&h.service), 0);
}

#[tokio::test]
async fn a_peer_without_a_generation_should_build_no_supervisor() {
    let os = Arc::new(FakeOs::default());
    let registry = Registry::new();
    let service = Arc::new(Supervisors::with_os(registry.hub(), os.clone()));
    let registry = registry.with(super::NAME, service.clone());
    let endpoint = Endpoint::fresh().unwrap();
    let secret = Secret::generate().unwrap();
    let _server = RpcServer::serve(&endpoint, secret.clone(), registry).unwrap();
    let client = RpcClient::connect(&endpoint, secret, Registry::new())
        .await
        .unwrap();
    os.spawn(7);
    let answer = client
        .call(
            "supervisor.registerRun",
            json!({ "supervisorId": "a", "runId": "r1", "sessionId": "s1", "runEpoch": 1,
                    "pid": 7, "imageName": IMAGE }),
            CALL,
        )
        .await;
    assert!(matches!(answer, Err(RpcError::NotConnected)), "{answer:?}");
    assert_eq!(instance_count(&service), 0);
}
