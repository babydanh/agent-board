//! Ports of `server/__tests__/companyProcessSupervisor.test.ts`, plus the
//! Rust-only cases (TC-JOB-01, parent chain, procfs parsing).
//!
//! Node case -> Rust test:
//! - kills a lineage-verified tree, advances the epoch, and never respawns it -> `kill_should_terminate_a_verified_tree_bump_the_epoch_and_never_respawn` (real process)
//! - refuses a recycled PID and leaves the process now holding it alive -> `kill_should_refuse_a_recycled_pid_and_leave_its_process_alive` (real process)
//! - blocks rather than kills when the identity cannot be read at all -> `kill_should_block_when_the_identity_cannot_be_read`
//! - treats a process that already exited as nothing to do -> `terminate_tree_should_treat_an_exited_process_as_gone`
//! - reports an unexpected exit as an interruption and frees the handle -> `notify_exit_should_report_an_unexpected_exit_as_an_interruption`
//! - does not call a planned stop an interruption -> `notify_exit_should_not_call_a_planned_stop_an_interruption`
//! - resolves awaitExit false on a deadline and leaves no waiter behind -> `await_exit_should_return_false_at_the_deadline_and_leave_no_waiter`
//! - releases a process without signalling it, on the spawn-failure path -> `release_should_stop_tracking_without_signalling`
//! - returns the owned-process baseline to zero after disposal -> `dispose_should_return_the_baseline_to_zero`
//! - is idempotent: a second dispose returns the same report -> `dispose_should_be_idempotent`
//! - refuses a stale epoch without touching the process -> `lifecycle_should_refuse_a_stale_epoch_without_touching_the_process`
//! - proves the ORIGINAL lineage, so a recycled PID is caught before any side effect -> `verify_run_ownership_should_judge_the_original_lineage`
//! - refuses when the OS will not answer, and when the run has no process -> `verify_run_ownership_should_refuse_an_unreadable_or_missing_process`
//! - rejects an unknown run and a stale epoch instead of guessing -> `verify_run_ownership_should_reject_an_unknown_run_and_a_stale_epoch`
//! - restarts as quiesce, persist, close PTY, kill, then epoch -> `restart_should_quiesce_persist_close_kill_then_bump`
//! - abandons a restart whose persist failed, without killing or bumping -> `restart_should_abandon_when_persist_fails`
//! - pauses without killing, and blocks a session that will not go quiet -> `pause_should_block_a_run_that_never_goes_quiet_without_killing`
//! - pauses to a quiesced state and resumes on a new epoch -> `pause_then_resume_should_reach_a_new_epoch`
//! - stops the bridge first, and forces a kill only after the grace expires -> `dispose_should_force_a_kill_only_after_the_bridge_grace`
//! - reports a shutdown it refused as blocked instead of terminated -> `dispose_should_report_a_refused_run_as_blocked`
//! - never signals the owner's processes, and drops its handles -> `follower_should_never_signal_and_drop_its_handles`
//! - classifies dead, owned and foreign PIDs, and kills nothing -> `reconcile_should_classify_dead_owned_and_foreign_pids`
//! - refuses a live PID when the OS reports no start time to compare -> `reconcile_should_refuse_a_live_pid_without_an_os_start_time`
//!
//! Node asserted "the child is still running" next to "nothing was
//! signalled". With the fake OS every kill goes through `FakeOs::signal`, so
//! the recorded terminations are the witness; the cases that need a real
//! witness (kill, recycled PID, TC-JOB-01, the process group) drive real
//! children: this test binary re-run as a sleeping helper.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::Instant;

use super::*;

const HELPER_ENV: &str = "PA_OS_SUPERVISOR_HELPER";
const HELPER_TEST: &str = "supervisor::tests::process_helper";
const PROCESS_DEADLINE: Duration = Duration::from_secs(15);
const NO_CALLS: [&str; 0] = [];
const NO_PIDS: [u32; 0] = [];
const NO_RUNS: [&str; 0] = [];

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn running(pid: u32, image: &str, start: Option<u64>) -> ProbeResult {
    ProbeResult::Running(ProcessIdentity {
        pid,
        image_name: image.to_owned(),
        image_name_truncated: false,
        start_time_ms: start,
        start_time_source: StartTimeSource::FileTime,
        process_group_id: None,
    })
}

/// OS facts by PID (anything else is absent) and a record of every signal.
#[derive(Default)]
struct FakeOs {
    table: Mutex<HashMap<u32, ProbeResult>>,
    links: Mutex<Vec<ParentLink>>,
    terminations: Mutex<Vec<u32>>,
    /// Every signal as (pid or group id, signal).
    signals: Mutex<Vec<(u32, Signal)>>,
    /// What a pid reports after SIGTERM instead of exiting: the same identity
    /// (it ignores TERM) or a stranger's (it exited and the PID was reused).
    after_term: Mutex<HashMap<u32, ProbeResult>>,
}

impl FakeOs {
    fn fact(&self, pid: u32, result: ProbeResult) {
        lock(&self.table).insert(pid, result);
    }
    fn link(&self, pid: u32, parent_pid: u32) {
        lock(&self.links).push(ParentLink { pid, parent_pid });
    }
    fn terminations(&self) -> Vec<u32> {
        lock(&self.terminations).clone()
    }
    fn on_term(&self, pid: u32, result: ProbeResult) {
        lock(&self.after_term).insert(pid, result);
    }
    fn signals(&self) -> Vec<(u32, Signal)> {
        lock(&self.signals).clone()
    }
}

impl ProcessOs for FakeOs {
    fn probe(&self, pid: u32) -> ProbeResult {
        lock(&self.table)
            .get(&pid)
            .cloned()
            .unwrap_or(ProbeResult::Absent)
    }
    fn parent_links(&self) -> io::Result<Vec<ParentLink>> {
        Ok(lock(&self.links).clone())
    }
    fn signal(&self, target: SignalTarget, signal: Signal) -> io::Result<()> {
        let pid = match target {
            SignalTarget::Process { pid, .. } | SignalTarget::Group(pid) => pid,
        };
        lock(&self.terminations).push(pid);
        lock(&self.signals).push((pid, signal));
        let after = match signal {
            Signal::Terminate => lock(&self.after_term).get(&pid).cloned(),
            Signal::Kill => None,
        };
        // A delivered kill ends the process, which is what the OS reports next.
        lock(&self.table).insert(pid, after.unwrap_or(ProbeResult::Absent));
        Ok(())
    }
}

/// Port calls in the order they happened; never includes a kill.
#[derive(Default)]
struct RecordingPorts {
    calls: Mutex<Vec<&'static str>>,
    persist_fails: bool,
    never_quiet: bool,
    bridge_hangs: bool,
}

impl RecordingPorts {
    fn record(&self, call: &'static str) {
        lock(&self.calls).push(call);
    }
}

impl RunPorts for RecordingPorts {
    fn persist<'a>(&'a self, _run: &'a RunRecord) -> PortFuture<'a, ()> {
        self.record("persist");
        let fails = self.persist_fails;
        Box::pin(async move {
            if fails {
                return Err("disk full".into());
            }
            Ok(())
        })
    }
    fn shutdown_bridge(&self, _run_epoch: u64) -> PortFuture<'_, ()> {
        if self.bridge_hangs {
            // A bridge that never answers: the deadline must bound this.
            return Box::pin(std::future::pending());
        }
        self.record("shutdownBridge");
        Box::pin(async { Ok(()) })
    }
    fn abort(&self, _run_epoch: u64) -> PortFuture<'_, ()> {
        self.record("abort");
        Box::pin(async { Ok(()) })
    }
    fn close_pty(&self, _run_epoch: u64) -> PortFuture<'_, ()> {
        self.record("closePty");
        Box::pin(async { Ok(()) })
    }
    fn is_quiescent(&self, _run_epoch: u64) -> PortFuture<'_, bool> {
        if self.never_quiet {
            return Box::pin(async { Ok(false) });
        }
        self.record("isQuiescent");
        Box::pin(async { Ok(true) })
    }
}

struct Harness {
    supervisor: ProcessSupervisor,
    os: Arc<FakeOs>,
    ports: Arc<RecordingPorts>,
}

impl Harness {
    fn new(facts: &[(u32, ProbeResult)]) -> Self {
        Self::with(facts, RecordingPorts::default(), |_| {})
    }

    fn with(
        facts: &[(u32, ProbeResult)],
        ports: RecordingPorts,
        configure: impl FnOnce(&mut SupervisorOptions),
    ) -> Self {
        let os = Arc::new(FakeOs::default());
        for (pid, fact) in facts {
            os.fact(*pid, fact.clone());
        }
        let mut options = SupervisorOptions {
            os: Some(os.clone()),
            ..SupervisorOptions::default()
        };
        configure(&mut options);
        Self {
            supervisor: ProcessSupervisor::new(options),
            os,
            ports: Arc::new(ports),
        }
    }

    /// Every run under test goes through this, so the ordering assertions are
    /// made against the recording ports and not the no-op defaults.
    fn register(&self, run_id: &str, pid: u32, run_epoch: u64, start: Option<u64>) -> RunRecord {
        self.register_image(run_id, pid, run_epoch, "omp.exe", start)
    }

    fn register_image(
        &self,
        run_id: &str,
        pid: u32,
        run_epoch: u64,
        image: &str,
        start: Option<u64>,
    ) -> RunRecord {
        self.supervisor
            .register_run(RegisterRun {
                run_id: run_id.to_owned(),
                session_id: "session".to_owned(),
                run_epoch,
                pid,
                image_name: image.to_owned(),
                start_time_ms: start,
                ports: Some(self.ports.clone()),
            })
            .unwrap()
    }

    fn calls(&self) -> Vec<&'static str> {
        lock(&self.ports.calls).clone()
    }

    fn terminations(&self) -> Vec<u32> {
        self.os.terminations()
    }
}

fn assert_clean_baseline(supervisor: &ProcessSupervisor) {
    assert_eq!(supervisor.resources(), Resources::default());
}

// ── Real child processes ─────────────────────────────────────────────────

/// A real child, killed and reaped when the test ends whatever happened.
struct Witness(Child);

impl Witness {
    fn pid(&self) -> u32 {
        self.0.id()
    }
    fn is_running(&mut self) -> bool {
        self.0.try_wait().unwrap().is_none()
    }
    fn exited_within(&mut self, deadline: Duration) -> bool {
        let until = Instant::now() + deadline;
        while Instant::now() < until {
            if !self.is_running() {
                return true;
            }
            std::thread::sleep(POLL_INTERVAL);
        }
        !self.is_running()
    }
}

impl Drop for Witness {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// This test binary, re-run as [`process_helper`] in `mode`.
fn spawn_helper(mode: &str, own_group: bool) -> Witness {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            HELPER_TEST,
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
            "-q",
        ])
        .env(HELPER_ENV, mode)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(unix)]
    if own_group {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(not(unix))]
    let _ = own_group;
    Witness(command.spawn().unwrap())
}

fn helper_image() -> String {
    let exe = std::env::current_exe().unwrap();
    exe.file_name().unwrap().to_string_lossy().into_owned()
}

/// Lets a `tree` helper spawn its child (only now, so the child is born
/// inside whatever containment the test set up) and returns the child's PID.
fn grow_tree(root: &mut Witness) -> u32 {
    let mut stdin = root.0.stdin.take().unwrap();
    stdin
        .write_all(
            b"go
",
        )
        .unwrap();
    stdin.flush().unwrap();
    let stdout = root.0.stdout.take().unwrap();
    for line in BufReader::new(stdout).lines() {
        if let Some(pid) = line.unwrap().strip_prefix("GRANDCHILD=") {
            return pid.trim().parse().unwrap();
        }
    }
    panic!("tree helper exited without a grandchild");
}

fn absent_within(pid: u32, deadline: Duration) -> bool {
    let until = Instant::now() + deadline;
    while Instant::now() < until {
        if NativeOs.probe(pid) == ProbeResult::Absent {
            return true;
        }
        std::thread::sleep(POLL_INTERVAL);
    }
    NativeOs.probe(pid) == ProbeResult::Absent
}

/// Child-process body for the real-process tests; a no-op in a normal run.
#[test]
#[ignore = "runs only as a child of the supervisor tests"]
fn process_helper() {
    match std::env::var(HELPER_ENV).as_deref() {
        Ok("sleep") => std::thread::sleep(Duration::from_secs(120)),
        Ok("tree") => {
            let mut line = String::new();
            io::stdin().read_line(&mut line).unwrap();
            let child = spawn_helper("sleep", false);
            println!("GRANDCHILD={}", child.pid());
            // Keep the grandchild alive past this process' own death.
            std::mem::forget(child);
            std::thread::sleep(Duration::from_secs(120));
        }
        _ => {}
    }
}

/// Callers (tasks 3.2/3.3) run these on a multi-threaded runtime.
#[test]
fn lifecycle_futures_should_be_send() {
    fn assert_send<T: Send>(_: &T) {}
    let h = Harness::new(&[]);
    let reference = h.supervisor.track(1, "omp.exe", None);
    assert_send(&h.supervisor.terminate_tree(&reference));
    assert_send(&h.supervisor.dispose_all());
    assert_send(&h.supervisor.pause("run", 1, None));
    assert_send(&h.supervisor.restart("run", 1, None));
    assert_send(&h.supervisor.kill("run", 1));
    assert_send(&h.supervisor.await_exit("run", Duration::ZERO));
    assert_send(&h.supervisor.dispose(None));
}

// ── owned process kill ───────────────────────────────────────────────────

#[tokio::test]
async fn kill_should_terminate_a_verified_tree_bump_the_epoch_and_never_respawn() {
    let mut child = spawn_helper("sleep", true);
    let supervisor = ProcessSupervisor::new(SupervisorOptions {
        terminate_grace: Duration::from_secs(3),
        ..SupervisorOptions::default()
    });
    let reference = supervisor.capture_process(child.pid(), &helper_image());
    // The OS start time is what makes the kill provable.
    assert!(reference.start_time_ms.is_some());
    assert_eq!(supervisor.verify(&reference), Verdict::Owned);

    supervisor
        .register_run(RegisterRun {
            run_id: "run-owned".to_owned(),
            session_id: "session-1".to_owned(),
            run_epoch: 7,
            pid: child.pid(),
            image_name: helper_image(),
            start_time_ms: reference.start_time_ms,
            ports: None,
        })
        .unwrap();
    let record = supervisor.kill("run-owned", 7).await.unwrap();

    assert_eq!(record.state, RunState::Stopped);
    assert_eq!(record.run_epoch, 8);
    assert!(record.interrupted);
    assert_eq!(record.interruption_reason.as_deref(), Some("killed"));
    assert!(child.exited_within(PROCESS_DEADLINE));
    assert_eq!(supervisor.tracked_count(), 0);

    // A killed run stays killed: a late command on the old epoch is refused.
    let late = supervisor.kill("run-owned", 7).await.unwrap_err();
    assert_eq!(late.code(), "stale_run_epoch");
    assert_eq!(supervisor.get_run("run-owned").unwrap().pid, None);

    supervisor.dispose(None).await;
    assert_clean_baseline(&supervisor);
}

#[tokio::test]
async fn kill_should_refuse_a_recycled_pid_and_leave_its_process_alive() {
    let mut child = spawn_helper("sleep", false);
    let pid = child.pid();
    let supervisor = ProcessSupervisor::new(SupervisorOptions::default());
    // Same image, different process: the recorded start time is not the OS one.
    let reference = supervisor.track(pid, &helper_image(), Some(1_000));
    assert_eq!(supervisor.verify(&reference), Verdict::Conflict);
    assert_eq!(
        supervisor.terminate_tree(&reference).await,
        Verdict::Conflict
    );
    assert!(child.is_running());
    // Refused, not forgotten: the entry stays so an operator can see it.
    assert!(supervisor.tracked_pids().contains(&pid));
    // Nothing unproven was put in a kill-on-close job either.
    assert_eq!(supervisor.resources().contained_trees, 0);

    supervisor
        .register_run(RegisterRun {
            run_id: "run-recycled".to_owned(),
            session_id: "session-2".to_owned(),
            run_epoch: 1,
            pid,
            image_name: helper_image(),
            start_time_ms: Some(1_000),
            ports: None,
        })
        .unwrap();
    let refused = supervisor.kill("run-recycled", 1).await.unwrap_err();
    assert_eq!(refused.code(), "ownership_conflict");
    assert_eq!(
        supervisor.get_run("run-recycled").unwrap().state,
        RunState::Blocked
    );

    supervisor.dispose_all().await;
    drop(supervisor);
    assert!(child.is_running());
}

#[tokio::test]
async fn kill_should_block_when_the_identity_cannot_be_read() {
    let h = Harness::new(&[(500, ProbeResult::Unknown("probe denied".to_owned()))]);
    h.register("run-unproven", 500, 3, Some(1_000));

    let refused = h.supervisor.kill("run-unproven", 3).await.unwrap_err();
    assert_eq!(refused.code(), "ownership_unproven");
    let record = h.supervisor.get_run("run-unproven").unwrap();
    assert_eq!(record.state, RunState::Blocked);
    assert_eq!(record.blocked_reason.unwrap().code, "ownership_unproven");
    // The epoch did not move, so old-generation work cannot pass for new.
    assert_eq!(record.run_epoch, 3);
    assert_eq!(h.calls(), NO_CALLS);
    assert_eq!(h.terminations(), NO_PIDS);

    h.supervisor.dispose(None).await;
    assert_clean_baseline(&h.supervisor);
}

#[tokio::test]
async fn terminate_tree_should_treat_an_exited_process_as_gone() {
    let h = Harness::new(&[(700, ProbeResult::Absent)]);
    let reference = h.supervisor.capture_process(700, "omp.exe");
    assert_eq!(reference.start_time_ms, None);

    assert_eq!(h.supervisor.verify(&reference), Verdict::Gone);
    assert_eq!(h.supervisor.terminate_tree(&reference).await, Verdict::Gone);
    assert_eq!(h.terminations(), NO_PIDS);
    assert_eq!(h.supervisor.tracked_count(), 0);
    assert_clean_baseline(&h.supervisor);
}

// ── child exit reaping ───────────────────────────────────────────────────

#[tokio::test]
async fn notify_exit_should_report_an_unexpected_exit_as_an_interruption() {
    let h = Harness::new(&[(600, running(600, "omp.exe", Some(1_000)))]);
    h.register("run-exit", 600, 1, Some(1_000));
    // The process really ended and nothing announced it: await_exit has to
    // learn it from the OS.
    h.os.fact(600, ProbeResult::Absent);

    assert!(
        h.supervisor
            .await_exit("run-exit", Duration::from_secs(5))
            .await
    );
    let record = h
        .supervisor
        .notify_exit(
            "run-exit",
            ExitDetail {
                signal: Some(9),
                ..ExitDetail::default()
            },
        )
        .unwrap();
    assert_eq!(record.state, RunState::Stopped);
    assert!(record.interrupted);
    assert_eq!(record.interruption_reason.as_deref(), Some("signal 9"));
    assert_eq!(record.pid, None);
    assert_clean_baseline(&h.supervisor);
}

#[test]
fn notify_exit_should_not_call_a_planned_stop_an_interruption() {
    let h = Harness::new(&[(800, running(800, "omp.exe", Some(1_000)))]);
    h.register("run-expected", 800, 2, Some(1_000));

    let detail = ExitDetail {
        exit_code: Some(0),
        expected: true,
        ..ExitDetail::default()
    };
    let record = h.supervisor.notify_exit("run-expected", detail).unwrap();
    assert!(!record.interrupted);
    assert_eq!(
        h.supervisor
            .notify_exit("run-missing", ExitDetail::default()),
        None
    );
}

#[tokio::test]
async fn await_exit_should_return_false_at_the_deadline_and_leave_no_waiter() {
    let h = Harness::new(&[(900, running(900, "omp.exe", Some(1_000)))]);
    h.register("run-timeout", 900, 1, Some(1_000));

    assert!(
        !h.supervisor
            .await_exit("run-timeout", Duration::from_millis(40))
            .await
    );
    assert_eq!(h.supervisor.resources().exit_waiters, 0);
}

#[tokio::test]
async fn await_exit_should_wake_on_notify_exit() {
    let h = Arc::new(Harness::new(&[(910, running(910, "omp.exe", Some(1_000)))]));
    h.register("run-notified", 910, 1, Some(1_000));
    let waiter = {
        let h = h.clone();
        async move {
            h.supervisor
                .await_exit("run-notified", Duration::from_secs(5))
                .await
        }
    };
    let notifier = async {
        tokio::time::sleep(Duration::from_millis(60)).await;
        h.supervisor
            .notify_exit("run-notified", ExitDetail::default());
    };
    let (exited, ()) = tokio::join!(waiter, notifier);
    assert!(exited);
}

// ── tracking lifecycle ───────────────────────────────────────────────────

#[tokio::test]
async fn release_should_stop_tracking_without_signalling() {
    let h = Harness::new(&[(1000, running(1000, "node.exe", Some(1_000)))]);
    h.register_image("run-release", 1000, 1, "node.exe", Some(1_000));
    assert!(h.supervisor.tracked_pids().contains(&1000));

    assert!(h.supervisor.release(1000));
    assert!(!h.supervisor.release(1000));
    assert_eq!(h.calls(), NO_CALLS);
    assert_eq!(h.terminations(), NO_PIDS);

    h.supervisor.dispose(None).await;
    assert_clean_baseline(&h.supervisor);
}

#[tokio::test]
async fn dispose_should_return_the_baseline_to_zero() {
    let h = Harness::with(
        &[
            (1100, running(1100, "omp.exe", Some(1_000))),
            (1101, running(1101, "omp.exe", Some(2_000))),
            (1102, running(1102, "omp.exe", Some(3_000))),
        ],
        RecordingPorts::default(),
        |options| options.terminate_grace = Duration::from_millis(40),
    );
    for (index, pid) in [1100_u32, 1101, 1102].into_iter().enumerate() {
        let start = 1_000 + 1_000 * u64::try_from(index).unwrap();
        h.register(&format!("run-baseline-{index}"), pid, 1, Some(start));
    }
    assert_eq!(h.supervisor.tracked_count(), 3);
    assert_eq!(h.supervisor.run_count(), 3);

    h.supervisor.dispose(None).await;
    assert_clean_baseline(&h.supervisor);
}

#[tokio::test]
async fn dispose_should_be_idempotent() {
    let h = Harness::new(&[(1200, ProbeResult::Absent)]);
    h.register("run-idempotent", 1200, 1, Some(1_000));

    let first = h.supervisor.dispose(None).await;
    let second = h.supervisor.dispose(None).await;
    assert_eq!(second, first);
    assert_eq!(first.terminated, ["run-idempotent"]);
    assert_clean_baseline(&h.supervisor);
}

#[tokio::test]
async fn lifecycle_should_refuse_a_stale_epoch_without_touching_the_process() {
    let h = Harness::new(&[(1300, running(1300, "omp.exe", Some(1_000)))]);
    h.register("run-stale", 1300, 5, Some(1_000));

    let kill = h.supervisor.kill("run-stale", 4).await.unwrap_err();
    let pause = h.supervisor.pause("run-stale", 4, None).await.unwrap_err();
    let restart = h
        .supervisor
        .restart("run-unknown", 5, None)
        .await
        .unwrap_err();
    assert_eq!(
        [kill.code(), pause.code(), restart.code()],
        [
            "stale_run_epoch",
            "stale_run_epoch",
            "company_run_not_found"
        ]
    );
    assert_eq!(h.calls(), NO_CALLS);
    assert_eq!(h.terminations(), NO_PIDS);
    assert_eq!(
        h.supervisor.get_run("run-stale").unwrap().state,
        RunState::Starting
    );
}

// ── ownership preflight before a durable mutation ────────────────────────

#[test]
fn verify_run_ownership_should_judge_the_original_lineage() {
    let h = Harness::new(&[(2000, running(2000, "omp.exe", Some(1_000)))]);
    h.register("run-preflight", 2000, 4, Some(1_000));
    assert_eq!(
        h.supervisor
            .verify_run_ownership("run-preflight", 4)
            .unwrap(),
        Verdict::Owned
    );

    // Recycled: the SAME image, a different process. Re-reading the PID now
    // would certify the stranger.
    h.os.fact(2000, running(2000, "omp.exe", Some(9_999)));
    assert_eq!(
        h.supervisor
            .verify_run_ownership("run-preflight", 4)
            .unwrap(),
        Verdict::Conflict
    );

    // A preflight is a pure read.
    assert_eq!(h.calls(), NO_CALLS);
    assert_eq!(h.terminations(), NO_PIDS);
    let record = h.supervisor.get_run("run-preflight").unwrap();
    assert_eq!((record.state, record.run_epoch), (RunState::Starting, 4));
}

#[tokio::test]
async fn verify_run_ownership_should_refuse_an_unreadable_or_missing_process() {
    let h = Harness::new(&[
        (2400, running(2400, "omp.exe", Some(1_000))),
        (2401, ProbeResult::Absent),
    ]);
    h.register("run-preflight-unproven", 2400, 1, Some(1_000));
    h.register("run-preflight-gone", 2401, 1, Some(1_000));

    h.os.fact(2400, ProbeResult::Unknown("access denied".to_owned()));
    let verdict = h
        .supervisor
        .verify_run_ownership("run-preflight-unproven", 1)
        .unwrap();
    assert_eq!(verdict, Verdict::Unproven);

    // An unreadable identity also blocks the kill, before the PTY is closed.
    let refused = h
        .supervisor
        .kill("run-preflight-unproven", 1)
        .await
        .unwrap_err();
    assert_eq!(refused.code(), "ownership_unproven");
    assert_eq!(
        h.supervisor
            .get_run("run-preflight-unproven")
            .unwrap()
            .run_epoch,
        1
    );
    assert_eq!(h.calls(), NO_CALLS);

    // A run with no live process is unproven too, and the old epoch is stale.
    h.supervisor.kill("run-preflight-gone", 1).await.unwrap();
    assert_eq!(
        h.supervisor.get_run("run-preflight-gone").unwrap().pid,
        None
    );
    let verdict = h
        .supervisor
        .verify_run_ownership("run-preflight-gone", 2)
        .unwrap();
    assert_eq!(verdict, Verdict::Unproven);
    let stale = h
        .supervisor
        .verify_run_ownership("run-preflight-gone", 1)
        .unwrap_err();
    assert_eq!(stale.code(), "stale_run_epoch");
    assert_eq!(h.calls(), ["closePty"]);
    assert_eq!(h.terminations(), NO_PIDS);
}

#[test]
fn verify_run_ownership_should_reject_an_unknown_run_and_a_stale_epoch() {
    let h = Harness::new(&[(2500, running(2500, "omp.exe", Some(1_000)))]);
    h.register("run-preflight-stale", 2500, 6, Some(1_000));

    let unknown = h
        .supervisor
        .verify_run_ownership("run-nowhere", 6)
        .unwrap_err();
    let stale = h
        .supervisor
        .verify_run_ownership("run-preflight-stale", 5)
        .unwrap_err();
    assert_eq!(
        [unknown.code(), stale.code()],
        ["company_run_not_found", "stale_run_epoch"]
    );
}

// ── pause, restart and shutdown ordering ─────────────────────────────────

#[tokio::test]
async fn restart_should_quiesce_persist_close_kill_then_bump() {
    let h = Harness::new(&[(1400, running(1400, "omp.exe", Some(1_000)))]);
    h.register("run-restart", 1400, 3, Some(1_000));

    let record = h.supervisor.restart("run-restart", 3, None).await.unwrap();

    assert_eq!(h.calls(), ["abort", "isQuiescent", "persist", "closePty"]);
    assert_eq!(h.terminations(), [1400]);
    assert_eq!((record.run_epoch, record.state), (4, RunState::Stopped));
    assert!(record.interrupted);
    assert_eq!(h.supervisor.tracked_count(), 0);
}

#[tokio::test]
async fn restart_should_abandon_when_persist_fails() {
    let ports = RecordingPorts {
        persist_fails: true,
        ..RecordingPorts::default()
    };
    let h = Harness::with(
        &[(1500, running(1500, "omp.exe", Some(1_000)))],
        ports,
        |_| {},
    );
    h.register("run-persist-fail", 1500, 3, Some(1_000));

    let record = h
        .supervisor
        .restart("run-persist-fail", 3, None)
        .await
        .unwrap();

    assert_eq!(record.state, RunState::Blocked);
    assert_eq!(record.blocked_reason.unwrap().code, "restart_failed");
    assert_eq!(record.run_epoch, 3);
    assert_eq!(h.terminations(), NO_PIDS);
    assert!(!h.calls().contains(&"closePty"));
}

#[tokio::test]
async fn pause_should_block_a_run_that_never_goes_quiet_without_killing() {
    let ports = RecordingPorts {
        never_quiet: true,
        ..RecordingPorts::default()
    };
    let h = Harness::with(
        &[(1600, running(1600, "omp.exe", Some(1_000)))],
        ports,
        |_| {},
    );
    h.register("run-pause", 1600, 1, Some(1_000));

    let record = h
        .supervisor
        .pause("run-pause", 1, Some(Duration::from_millis(40)))
        .await
        .unwrap();

    assert_eq!(record.state, RunState::Blocked);
    assert_eq!(record.blocked_reason.unwrap().code, "quiesce_timeout");
    assert_eq!(h.calls(), ["abort"]);
    assert_eq!(h.terminations(), NO_PIDS);
    assert_eq!(h.supervisor.tracked_count(), 1);
}

#[tokio::test]
async fn pause_then_resume_should_reach_a_new_epoch() {
    let h = Harness::new(&[(1700, running(1700, "omp.exe", Some(1_000)))]);
    h.register("run-pause-ok", 1700, 2, Some(1_000));

    let paused = h
        .supervisor
        .pause("run-pause-ok", 2, Some(Duration::from_secs(1)))
        .await
        .unwrap();
    assert_eq!(paused.state, RunState::Paused);

    let resumed = h.supervisor.resume("run-pause-ok", 2).unwrap();
    assert_eq!((resumed.state, resumed.run_epoch), (RunState::Running, 3));
}

#[tokio::test]
async fn dispose_should_force_a_kill_only_after_the_bridge_grace() {
    let ports = RecordingPorts {
        bridge_hangs: true,
        ..RecordingPorts::default()
    };
    let h = Harness::with(
        &[(1800, running(1800, "omp.exe", Some(1_000)))],
        ports,
        |options| {
            options.shutdown_grace = Duration::from_millis(40);
            options.terminate_grace = Duration::from_millis(40);
        },
    );
    h.register("run-hung-bridge", 1800, 1, Some(1_000));

    let report = h.supervisor.dispose(None).await;

    assert_eq!(h.calls(), ["closePty"]);
    assert_eq!(h.terminations(), [1800]);
    let codes: Vec<_> = report.blocked.iter().map(|refusal| refusal.code).collect();
    assert_eq!(codes, ["shutdown_timeout"]);
    assert_eq!(report.terminated, ["run-hung-bridge"]);
    assert_clean_baseline(&h.supervisor);
}

#[tokio::test]
async fn dispose_should_report_a_refused_run_as_blocked() {
    let h = Harness::new(&[(1900, ProbeResult::Unknown("denied".to_owned()))]);
    h.register("run-refused", 1900, 1, Some(1_000));

    let report = h.supervisor.dispose(None).await;

    assert_eq!(report.terminated, NO_RUNS);
    let codes: Vec<_> = report.blocked.iter().map(|refusal| refusal.code).collect();
    assert_eq!(codes, ["ownership_unproven"]);
    // Refused before anything was closed: the run is left as it was found.
    assert_eq!(h.calls(), NO_CALLS);
    assert_eq!(h.terminations(), NO_PIDS);
    assert_clean_baseline(&h.supervisor);
}

// ── follower detachment ──────────────────────────────────────────────────

#[tokio::test]
async fn follower_should_never_signal_and_drop_its_handles() {
    let h = Harness::with(
        &[(2050, running(2050, "node.exe", Some(1_000)))],
        RecordingPorts::default(),
        |options| options.role = Role::Follower,
    );
    h.register_image("run-owner-side", 2050, 1, "node.exe", Some(1_000));

    let report = h.supervisor.detach_follower();
    assert_eq!(report.role, Role::Follower);
    assert_eq!(report.terminated, NO_RUNS);
    assert_eq!(report.skipped, ["run-owner-side"]);
    assert_eq!(h.calls(), NO_CALLS);
    assert_eq!(h.terminations(), NO_PIDS);
    assert_clean_baseline(&h.supervisor);

    // Even an ordinary dispose must not reach the owner's process.
    let after = h.supervisor.dispose(None).await;
    assert_eq!(after.role, Role::Follower);
    assert_eq!(h.terminations(), NO_PIDS);
}

// ── startup reconciliation ───────────────────────────────────────────────

fn persisted(run_id: &str, pid: u32, start: Option<u64>) -> PersistedRun {
    PersistedRun {
        run_id: run_id.to_owned(),
        session_id: "session".to_owned(),
        run_epoch: 4,
        pid: Some(pid),
        image_name: Some("omp.exe".to_owned()),
        start_time_ms: start,
        state: Some(RunState::Running),
    }
}

#[tokio::test]
async fn reconcile_should_classify_dead_owned_and_foreign_pids() {
    let h = Harness::new(&[
        (2100, ProbeResult::Absent),
        (2200, running(2200, "omp.exe", Some(5_000))),
        (2300, running(2300, "omp.exe", Some(9_999))),
    ]);

    let report = h.supervisor.reconcile(&[
        persisted("dead", 2100, Some(1_000)),
        persisted("no-start-time", 2200, None),
        persisted("still-ours", 2200, Some(5_000)),
        persisted("recycled", 2300, Some(1_000)),
    ]);

    assert_eq!(report.crashed, ["dead"]);
    assert_eq!(report.owned, ["still-ours"]);
    assert_eq!(
        report.interrupted,
        ["dead", "no-start-time", "still-ours", "recycled"]
    );
    let blocked: Vec<_> = report
        .blocked
        .iter()
        .map(|refusal| format!("{}:{}", refusal.run_id, refusal.code))
        .collect();
    assert_eq!(
        blocked,
        [
            "no-start-time:ownership_unproven",
            "recycled:ownership_conflict"
        ]
    );

    // Reconciliation only reports; nothing is signalled.
    assert_eq!(h.calls(), NO_CALLS);
    assert_eq!(h.terminations(), NO_PIDS);
    assert_eq!(h.supervisor.tracked_pids(), [2200]);
    let still_ours = h.supervisor.get_run("still-ours").unwrap();
    assert_eq!(still_ours.state, RunState::Crashed);
    assert!(still_ours.interrupted);

    h.supervisor.dispose(None).await;
    assert_clean_baseline(&h.supervisor);
}

#[test]
fn reconcile_should_refuse_a_live_pid_without_an_os_start_time() {
    let h = Harness::new(&[(2600, running(2600, "omp.exe", None))]);

    let report = h
        .supervisor
        .reconcile(&[persisted("unreadable", 2600, Some(1_000))]);

    assert_eq!(report.owned, NO_RUNS);
    let blocked: Vec<_> = report
        .blocked
        .iter()
        .map(|refusal| format!("{}:{}", refusal.run_id, refusal.code))
        .collect();
    assert_eq!(blocked, ["unreadable:ownership_unproven"]);
    assert_eq!(h.terminations(), NO_PIDS);
    assert_eq!(h.supervisor.tracked_count(), 0);
}

// ── parent chain (Rust-only) ─────────────────────────────────────────────

#[tokio::test]
async fn kill_should_also_terminate_descendants_proven_by_the_parent_chain() {
    let h = Harness::new(&[
        (3000, running(3000, "omp.exe", Some(1_000))),
        (3001, running(3001, "node.exe", Some(1_500))),
        (3002, running(3002, "git.exe", Some(2_000))),
    ]);
    h.os.link(3001, 3000);
    h.os.link(3002, 3001);
    h.register("run-tree", 3000, 1, Some(1_000));

    h.supervisor.kill("run-tree", 1).await.unwrap();

    let mut killed = h.terminations();
    killed.sort_unstable();
    assert_eq!(killed, [3000, 3001, 3002]);
}

#[tokio::test]
async fn kill_should_spare_a_child_older_than_its_parent() {
    // 3101 claims 3100 as its parent but started before it: 3100's PID was
    // recycled after 3101 was born, so 3101 belongs to someone else.
    let h = Harness::new(&[
        (3100, running(3100, "omp.exe", Some(5_000))),
        (3101, running(3101, "omp.exe", Some(4_000))),
    ]);
    h.os.link(3101, 3100);
    h.register("run-recycled-parent", 3100, 1, Some(5_000));

    h.supervisor.kill("run-recycled-parent", 1).await.unwrap();

    assert_eq!(h.terminations(), [3100]);
}

#[tokio::test]
async fn kill_should_signal_the_group_when_the_process_leads_its_own() {
    let h = Harness::new(&[(
        3200,
        ProbeResult::Running(ProcessIdentity {
            pid: 3200,
            image_name: "omp".to_owned(),
            image_name_truncated: false,
            start_time_ms: Some(1_000),
            start_time_source: StartTimeSource::FileTime,
            process_group_id: Some(3200),
        }),
    )]);
    h.register_image("run-group", 3200, 1, "omp", Some(1_000));

    h.supervisor.kill("run-group", 1).await.unwrap();

    assert_eq!(h.terminations(), [3200]);
}

// ── TC-JOB-01 and its POSIX counterpart (real processes) ─────────────────

/// TC-JOB-01: the supervisor goes away (here: dropped, as when the server is
/// killed and the kernel closes its handles); its job dies with it, while a
/// foreign process with the same image, started outside the job, survives.
#[cfg(windows)]
#[test]
fn tc_job_01_supervisor_death_kills_its_job_and_spares_a_foreign_same_image_process() {
    let mut foreign = spawn_helper("sleep", false);
    let mut root = spawn_helper("tree", false);
    let supervisor = ProcessSupervisor::new(SupervisorOptions::default());
    let reference = supervisor.capture_process(root.pid(), &helper_image());
    assert_eq!(supervisor.verify(&reference), Verdict::Owned);
    assert_eq!(supervisor.resources().contained_trees, 1);
    let grandchild = grow_tree(&mut root);
    assert!(matches!(
        NativeOs.probe(grandchild),
        ProbeResult::Running(_)
    ));

    drop(supervisor);

    assert!(
        root.exited_within(PROCESS_DEADLINE),
        "the supervised root survived"
    );
    assert!(
        absent_within(grandchild, PROCESS_DEADLINE),
        "the grandchild survived"
    );
    assert!(
        foreign.is_running(),
        "the foreign same-image process was killed"
    );
}

#[cfg(windows)]
#[test]
fn release_should_disarm_the_job_so_a_released_tree_outlives_the_supervisor() {
    let mut child = spawn_helper("sleep", false);
    let supervisor = ProcessSupervisor::new(SupervisorOptions::default());
    supervisor.capture_process(child.pid(), &helper_image());
    assert_eq!(supervisor.resources().contained_trees, 1);

    assert!(supervisor.release(child.pid()));
    drop(supervisor);

    std::thread::sleep(Duration::from_millis(300));
    assert!(child.is_running());
}

/// POSIX: no kill-on-close exists without C bindings, so the counterpart is
/// an explicit kill of a group-leading tree, with the same foreign witness.
#[cfg(unix)]
#[tokio::test]
async fn kill_should_take_down_the_whole_process_group_and_spare_a_foreign_same_image_process() {
    let mut foreign = spawn_helper("sleep", false);
    let mut root = spawn_helper("tree", true);
    let supervisor = ProcessSupervisor::new(SupervisorOptions::default());
    let reference = supervisor.capture_process(root.pid(), &helper_image());
    assert_eq!(reference.process_group_id, Some(root.pid()));
    let grandchild = grow_tree(&mut root);
    supervisor
        .register_run(RegisterRun {
            run_id: "run-group".to_owned(),
            session_id: "session".to_owned(),
            run_epoch: 1,
            pid: root.pid(),
            image_name: helper_image(),
            start_time_ms: reference.start_time_ms,
            ports: None,
        })
        .unwrap();

    supervisor.kill("run-group", 1).await.unwrap();

    assert!(
        root.exited_within(PROCESS_DEADLINE),
        "the supervised root survived"
    );
    assert!(
        absent_within(grandchild, PROCESS_DEADLINE),
        "the grandchild survived"
    );
    assert!(
        foreign.is_running(),
        "the foreign same-image process was killed"
    );
}

#[test]
fn native_probe_should_report_a_live_child_with_a_start_time() {
    let child = spawn_helper("sleep", false);
    let ProbeResult::Running(identity) = NativeOs.probe(child.pid()) else {
        panic!("the live child was not reported running");
    };
    assert!(identity.start_time_ms.is_some());
    assert!(identity.image_name.eq_ignore_ascii_case(&helper_image()));
}

#[test]
fn native_probe_should_report_a_reaped_child_as_absent() {
    let mut child = spawn_helper("sleep", false);
    let pid = child.pid();
    child.0.kill().unwrap();
    child.0.wait().unwrap();
    assert_eq!(NativeOs.probe(pid), ProbeResult::Absent);
}

#[test]
fn native_parent_links_should_include_a_spawned_child() {
    let child = spawn_helper("sleep", false);
    let links = NativeOs.parent_links().unwrap();
    assert!(links.contains(&ParentLink {
        pid: child.pid(),
        parent_pid: std::process::id()
    }));
}

// ── procfs parsing (pure; runs on every platform) ────────────────────────

#[test]
fn parse_proc_stat_should_read_fields_after_the_last_parenthesis() {
    let stat =
        "4242 (we(ird) name) S 1 4242 4242 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 1 0 98765 1000 10";
    let parsed = procfs::parse_proc_stat(stat).unwrap();
    assert_eq!(
        parsed,
        procfs::ProcStat {
            comm: "we(ird) name".to_owned(),
            state: 'S',
            parent_pid: 1,
            process_group_id: 4242,
            start_ticks: 98_765,
        }
    );
}

#[test]
fn parse_proc_stat_should_reject_a_truncated_line() {
    assert_eq!(procfs::parse_proc_stat("12 (x) S 1"), None);
}

#[test]
fn parse_elapsed_should_read_every_ps_etime_shape() {
    let parsed: Vec<_> = ["05:07", "02:05:07", "3-02:05:07", "bad"]
        .into_iter()
        .map(procfs::parse_elapsed_seconds)
        .collect();
    assert_eq!(parsed, [Some(307), Some(7_507), Some(266_707), None]);
}

#[test]
fn parse_ps_line_should_keep_spaces_in_the_command() {
    let line = "  501   1  501 Ss   01:02 /Applications/My App/bin/omp";
    let parsed = procfs::parse_ps_line(line).unwrap();
    assert_eq!(
        parsed,
        procfs::PsLine {
            pid: 501,
            parent_pid: 1,
            process_group_id: 501,
            state: "Ss".to_owned(),
            elapsed_seconds: 62,
            command: "/Applications/My App/bin/omp".to_owned(),
        }
    );
}

// ── an exit reported in the middle of an operation (review 3.1 P1) ──────

/// Calls [`ProcessSupervisor::notify_exit`] for one run, as a PTY or runner
/// does when the child dies while an operation is awaiting something.
#[derive(Default)]
struct ExitReporter {
    supervisor: OnceLock<Weak<ProcessSupervisor>>,
    run_id: &'static str,
}

impl ExitReporter {
    fn report(&self) {
        if let Some(supervisor) = self.supervisor.get().and_then(Weak::upgrade) {
            supervisor.notify_exit(self.run_id, ExitDetail::default());
        }
    }
}

/// Ports that report the exit from inside one named call.
struct ExitingPorts {
    reporter: ExitReporter,
    during: &'static str,
}

impl ExitingPorts {
    fn call(&self, name: &'static str) -> PortFuture<'_, ()> {
        if name == self.during {
            self.reporter.report();
        }
        Box::pin(async { Ok(()) })
    }
}

impl RunPorts for ExitingPorts {
    fn shutdown_bridge(&self, _run_epoch: u64) -> PortFuture<'_, ()> {
        self.call("shutdownBridge")
    }
    fn abort(&self, _run_epoch: u64) -> PortFuture<'_, ()> {
        self.call("abort")
    }
    fn close_pty(&self, _run_epoch: u64) -> PortFuture<'_, ()> {
        self.call("closePty")
    }
    fn is_quiescent(&self, _run_epoch: u64) -> PortFuture<'_, bool> {
        Box::pin(async { Ok(true) })
    }
}

/// A fake OS whose signal reports the run's exit before it lands.
struct ExitingOs {
    fake: FakeOs,
    reporter: ExitReporter,
}

impl ProcessOs for ExitingOs {
    fn probe(&self, pid: u32) -> ProbeResult {
        self.fake.probe(pid)
    }
    fn signal(&self, target: SignalTarget, signal: Signal) -> io::Result<()> {
        self.reporter.report();
        self.fake.signal(target, signal)
    }
}

/// A supervisor over pids 4000 and 4001 (both live, start 1000) whose OS
/// signal reports the exit of `signal_reports` before it lands.
fn exiting_supervisor(signal_reports: &'static str) -> Arc<ProcessSupervisor> {
    let os = Arc::new(ExitingOs {
        fake: FakeOs::default(),
        reporter: ExitReporter {
            supervisor: OnceLock::new(),
            run_id: signal_reports,
        },
    });
    for pid in [4000, 4001] {
        os.fake.fact(pid, running(pid, "omp.exe", Some(1_000)));
    }
    let supervisor = Arc::new(ProcessSupervisor::new(SupervisorOptions {
        os: Some(os.clone()),
        terminate_grace: Duration::from_millis(40),
        ..SupervisorOptions::default()
    }));
    os.reporter
        .supervisor
        .set(Arc::downgrade(&supervisor))
        .unwrap();
    supervisor
}

/// Registers `run_id` (epoch 5) on `pid`, with ports that report the exit of
/// `reports` from inside the port call `during`.
fn register_reporting(
    supervisor: &Arc<ProcessSupervisor>,
    run_id: &str,
    pid: u32,
    reports: &'static str,
    during: &'static str,
) {
    let ports = Arc::new(ExitingPorts {
        reporter: ExitReporter {
            supervisor: OnceLock::new(),
            run_id: reports,
        },
        during,
    });
    ports
        .reporter
        .supervisor
        .set(Arc::downgrade(supervisor))
        .unwrap();
    supervisor
        .register_run(RegisterRun {
            run_id: run_id.to_owned(),
            session_id: "session".to_owned(),
            run_epoch: 5,
            pid,
            image_name: "omp.exe".to_owned(),
            start_time_ms: Some(1_000),
            ports: Some(ports),
        })
        .unwrap();
}

fn assert_stopped_by(record: &RunRecord, reason: &str) {
    assert_eq!(
        (record.state, record.run_epoch, record.interrupted),
        (RunState::Stopped, 6, true)
    );
    assert_eq!(record.interruption_reason.as_deref(), Some(reason));
}

#[tokio::test]
async fn kill_should_bump_the_epoch_when_the_exit_is_reported_while_the_pty_closes() {
    let supervisor = exiting_supervisor("");
    register_reporting(
        &supervisor,
        "run-exit-pty",
        4000,
        "run-exit-pty",
        "closePty",
    );

    let record = supervisor.kill("run-exit-pty", 5).await.unwrap();

    assert_stopped_by(&record, "killed");
    assert_clean_baseline(&supervisor);
}

#[tokio::test]
async fn kill_should_bump_the_epoch_when_the_exit_is_reported_during_the_signal() {
    let supervisor = exiting_supervisor("run-exit-signal");
    register_reporting(&supervisor, "run-exit-signal", 4000, "", "");

    let record = supervisor.kill("run-exit-signal", 5).await.unwrap();

    assert_stopped_by(&record, "killed");
    assert_clean_baseline(&supervisor);
}

#[tokio::test]
async fn restart_should_bump_the_epoch_when_the_exit_is_reported_while_the_pty_closes() {
    let supervisor = exiting_supervisor("");
    register_reporting(
        &supervisor,
        "run-exit-restart",
        4000,
        "run-exit-restart",
        "closePty",
    );

    let record = supervisor
        .restart("run-exit-restart", 5, None)
        .await
        .unwrap();

    assert_stopped_by(&record, "restart");
    assert_clean_baseline(&supervisor);
}

#[tokio::test]
async fn pause_should_block_when_the_exit_is_reported_during_the_abort() {
    let supervisor = exiting_supervisor("");
    register_reporting(
        &supervisor,
        "run-exit-pause",
        4000,
        "run-exit-pause",
        "abort",
    );

    let record = supervisor
        .pause("run-exit-pause", 5, Some(Duration::from_secs(1)))
        .await
        .unwrap();

    assert_eq!(record.state, RunState::Blocked);
    assert_eq!(record.blocked_reason.unwrap().code, "quiesce_timeout");
    assert_clean_baseline(&supervisor);
}

#[tokio::test]
async fn dispose_should_skip_a_run_whose_exit_is_reported_while_another_shuts_down() {
    let supervisor = exiting_supervisor("");
    // run-first shuts down first; its PTY close reports run-second's exit.
    register_reporting(&supervisor, "run-first", 4000, "run-second", "closePty");
    register_reporting(&supervisor, "run-second", 4001, "", "");

    let report = supervisor.dispose(None).await;

    assert_eq!(report.terminated, ["run-first"]);
    assert_eq!(report.skipped, ["run-second"]);
    assert_clean_baseline(&supervisor);
}

// ── escalation (review 3.1 P2) ──────────────────────────────────────────

fn group_leader(pid: u32, start: u64) -> ProbeResult {
    ProbeResult::Running(ProcessIdentity {
        pid,
        image_name: "omp".to_owned(),
        image_name_truncated: false,
        start_time_ms: Some(start),
        start_time_source: StartTimeSource::FileTime,
        process_group_id: Some(pid),
    })
}

fn short_grace() -> Harness {
    Harness::with(&[], RecordingPorts::default(), |options| {
        options.terminate_grace = Duration::from_millis(40);
    })
}

#[tokio::test]
async fn kill_should_force_kill_a_descendant_that_ignores_the_polite_signal() {
    let h = short_grace();
    h.os.fact(3400, running(3400, "omp.exe", Some(1_000)));
    h.os.fact(3401, running(3401, "node.exe", Some(1_500)));
    h.os.link(3401, 3400);
    // The root exits on TERM; its child does not.
    h.os.on_term(3401, running(3401, "node.exe", Some(1_500)));
    h.register("run-stubborn-child", 3400, 1, Some(1_000));

    h.supervisor.kill("run-stubborn-child", 1).await.unwrap();

    assert!(h.os.signals().contains(&(3401, Signal::Kill)));
}

#[tokio::test]
async fn kill_should_not_force_kill_a_group_whose_leader_pid_was_reused_during_the_grace() {
    let h = short_grace();
    h.os.fact(3500, group_leader(3500, 1_000));
    // The leader exits on TERM and a stranger of the same image takes its PID.
    h.os.on_term(3500, group_leader(3500, 9_000));
    h.register_image("run-reused-leader", 3500, 1, "omp", Some(1_000));

    h.supervisor.kill("run-reused-leader", 1).await.unwrap();

    assert_eq!(h.os.signals(), [(3500, Signal::Terminate)]);
}

// ── /proc image names (review 3.1 P2) ───────────────────────────────────

#[test]
fn exe_image_name_should_strip_the_deleted_marker() {
    assert_eq!(procfs::exe_image_name("/opt/omp/bin/omp (deleted)"), "omp");
}

#[test]
fn exe_image_name_should_take_the_basename_of_a_live_link() {
    assert_eq!(procfs::exe_image_name("/usr/bin/node"), "node");
}

fn comm_identity(pid: u32, comm: &str, truncated: bool) -> ProbeResult {
    ProbeResult::Running(ProcessIdentity {
        pid,
        image_name: comm.to_owned(),
        image_name_truncated: truncated,
        start_time_ms: Some(1_000),
        start_time_source: StartTimeSource::FileTime,
        process_group_id: None,
    })
}

#[test]
fn verify_should_compare_only_the_comm_prefix_when_the_exe_is_unreadable() {
    let h = Harness::new(&[(3600, comm_identity(3600, "omp-company-bri", true))]);
    let reference = h.supervisor.track(3600, "omp-company-bridge", Some(1_000));

    assert_eq!(h.supervisor.verify(&reference), Verdict::Owned);
}

#[test]
fn verify_should_not_match_a_comm_that_differs_within_its_prefix() {
    let h = Harness::new(&[(3601, comm_identity(3601, "omp-company-xyz", true))]);
    let reference = h.supervisor.track(3601, "omp-company-bridge", Some(1_000));

    assert_eq!(h.supervisor.verify(&reference), Verdict::Conflict);
}

#[test]
fn verify_should_compare_a_full_image_name_in_full() {
    let h = Harness::new(&[(3602, comm_identity(3602, "omp-company-bri", false))]);
    let reference = h.supervisor.track(3602, "omp-company-bridge", Some(1_000));

    assert_eq!(h.supervisor.verify(&reference), Verdict::Conflict);
}

// ── start-time tolerance per source (review 3.1 P2/P3) ──────────────────

fn timed(pid: u32, start: u64, source: StartTimeSource) -> ProbeResult {
    ProbeResult::Running(ProcessIdentity {
        pid,
        image_name: "omp".to_owned(),
        image_name_truncated: false,
        start_time_ms: Some(start),
        start_time_source: source,
        process_group_id: None,
    })
}

#[test]
fn verify_should_hold_a_win32_start_time_to_the_millisecond() {
    let h = Harness::new(&[(3800, timed(3800, 1_500, StartTimeSource::FileTime))]);
    let reference = h.supervisor.track(3800, "omp", Some(1_000));

    assert_eq!(h.supervisor.verify(&reference), Verdict::Conflict);
}

#[test]
fn verify_should_allow_ps_rounding() {
    let h = Harness::new(&[(3801, timed(3801, 2_900, StartTimeSource::PsElapsed))]);
    let reference = h.supervisor.track(3801, "omp", Some(1_000));

    assert_eq!(h.supervisor.verify(&reference), Verdict::Owned);
}

#[tokio::test]
async fn kill_should_take_a_ps_child_whose_rounded_start_precedes_its_parent() {
    let h = Harness::new(&[
        (3700, timed(3700, 10_000, StartTimeSource::PsElapsed)),
        (3701, timed(3701, 9_500, StartTimeSource::PsElapsed)),
    ]);
    h.os.link(3701, 3700);
    h.register_image("run-ps-tree", 3700, 1, "omp", Some(10_000));

    h.supervisor.kill("run-ps-tree", 1).await.unwrap();

    assert!(h.terminations().contains(&3701));
}

#[tokio::test]
async fn kill_should_order_descendants_against_the_roots_fresh_start_time() {
    // Recorded 1000 is within the /proc tolerance of the real start 1900; the
    // "child" started at 1500, before the root: a recycled-PID stranger.
    let h = Harness::new(&[
        (3900, timed(3900, 1_900, StartTimeSource::ProcTicks)),
        (3901, timed(3901, 1_500, StartTimeSource::ProcTicks)),
    ]);
    h.os.link(3901, 3900);
    h.register_image("run-fresh-root", 3900, 1, "omp", Some(1_000));

    h.supervisor.kill("run-fresh-root", 1).await.unwrap();

    assert_eq!(h.terminations(), [3900]);
}

// ── OS calls stay off the async workers (review 3.1 P2) ─────────────────

/// A fake OS whose probe blocks its thread once `slow` is set, as a wedged
/// `ps` or a large `/proc` walk does.
#[derive(Default)]
struct SlowOs {
    fake: FakeOs,
    slow: std::sync::atomic::AtomicBool,
}

impl ProcessOs for SlowOs {
    fn probe(&self, pid: u32) -> ProbeResult {
        if self.slow.load(std::sync::atomic::Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(300));
        }
        self.fake.probe(pid)
    }
    fn signal(&self, target: SignalTarget, signal: Signal) -> io::Result<()> {
        self.fake.signal(target, signal)
    }
}

fn slow_supervisor(run_id: &str) -> (ProcessSupervisor, Arc<SlowOs>) {
    let os = Arc::new(SlowOs::default());
    os.fake.fact(4100, running(4100, "omp.exe", Some(1_000)));
    let supervisor = ProcessSupervisor::new(SupervisorOptions {
        os: Some(os.clone()),
        terminate_grace: Duration::from_millis(40),
        ..SupervisorOptions::default()
    });
    supervisor
        .register_run(RegisterRun {
            run_id: run_id.to_owned(),
            session_id: "session".to_owned(),
            run_epoch: 1,
            pid: 4100,
            image_name: "omp.exe".to_owned(),
            start_time_ms: Some(1_000),
            ports: None,
        })
        .unwrap();
    os.slow.store(true, std::sync::atomic::Ordering::SeqCst);
    (supervisor, os)
}

/// When a 10 ms timer armed alongside fires, measured from `start`: late
/// when another task held the runtime's only thread.
async fn timer_latency(start: Instant) -> Duration {
    tokio::time::sleep(Duration::from_millis(10)).await;
    start.elapsed()
}

#[tokio::test(flavor = "current_thread")]
async fn await_exit_should_not_stall_other_tasks_on_a_slow_probe() {
    let (supervisor, _os) = slow_supervisor("run-slow-exit");
    let start = Instant::now();

    let (_, latency) = tokio::join!(
        supervisor.await_exit("run-slow-exit", Duration::from_millis(50)),
        timer_latency(start)
    );

    assert!(latency < Duration::from_millis(150), "{latency:?}");
}

#[tokio::test(flavor = "current_thread")]
async fn kill_should_not_stall_other_tasks_on_a_slow_probe() {
    let (supervisor, _os) = slow_supervisor("run-slow-kill");
    let start = Instant::now();

    let (killed, latency) = tokio::join!(supervisor.kill("run-slow-kill", 1), timer_latency(start));

    assert!(killed.is_ok());
    assert!(latency < Duration::from_millis(150), "{latency:?}");
}

// ── containment vs a concurrent detach (review 3.1 P3) ──────────────────

/// A job that records being disarmed.
#[derive(Debug)]
struct FakeJob(Arc<std::sync::atomic::AtomicBool>);

impl Containment for FakeJob {
    fn terminate(&self) -> io::Result<()> {
        Ok(())
    }
    fn disarm(&self) -> io::Result<()> {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
}

/// A fake OS whose `contain` races a detach: the supervisor turns follower
/// while the job is being created.
#[derive(Default)]
struct DetachingOs {
    fake: FakeOs,
    reporter: ExitReporter,
    disarmed: Arc<std::sync::atomic::AtomicBool>,
}

impl ProcessOs for DetachingOs {
    fn probe(&self, pid: u32) -> ProbeResult {
        self.fake.probe(pid)
    }
    fn signal(&self, target: SignalTarget, signal: Signal) -> io::Result<()> {
        self.fake.signal(target, signal)
    }
    fn contain(&self, _pid: u32, _start_time_ms: u64) -> io::Result<Option<Box<dyn Containment>>> {
        if let Some(supervisor) = self.reporter.supervisor.get().and_then(Weak::upgrade) {
            supervisor.detach_follower();
        }
        Ok(Some(Box::new(FakeJob(self.disarmed.clone()))))
    }
}

#[test]
fn track_should_not_keep_a_job_when_the_supervisor_turned_follower_meanwhile() {
    let os = Arc::new(DetachingOs::default());
    os.fake.fact(4200, running(4200, "omp.exe", Some(1_000)));
    let supervisor = Arc::new(ProcessSupervisor::new(SupervisorOptions {
        os: Some(os.clone()),
        ..SupervisorOptions::default()
    }));
    os.reporter
        .supervisor
        .set(Arc::downgrade(&supervisor))
        .unwrap();

    supervisor.track(4200, "omp.exe", Some(1_000));

    assert_eq!(supervisor.resources().contained_trees, 0);
    assert!(os.disarmed.load(std::sync::atomic::Ordering::SeqCst));
}

// ── POSIX tools by absolute path (review 3.1 P3) ────────────────────────

#[test]
fn tool_path_should_prefer_bin() {
    let found = procfs::tool_path("kill", &procfs::TOOL_DIRS, |_| true);
    assert_eq!(found, Some(std::path::PathBuf::from("/bin/kill")));
}

#[test]
fn tool_path_should_fall_back_to_usr_bin() {
    let found = procfs::tool_path("ps", &procfs::TOOL_DIRS, |path| {
        path == std::path::Path::new("/usr/bin/ps")
    });
    assert_eq!(found, Some(std::path::PathBuf::from("/usr/bin/ps")));
}

#[test]
fn tool_path_should_not_fall_back_to_path_lookup() {
    assert_eq!(procfs::tool_path("ps", &procfs::TOOL_DIRS, |_| false), None);
}

// ── Deferred lineage read (the RPC slice registers in its read loop) ──────

fn deferred_input(run_id: &str, pid: u32, start: Option<u64>) -> RegisterRun {
    RegisterRun {
        run_id: run_id.to_owned(),
        session_id: "session".to_owned(),
        run_epoch: 1,
        pid,
        image_name: "omp.exe".to_owned(),
        start_time_ms: start,
        ports: None,
    }
}

fn deferred_supervisor(facts: &[(u32, ProbeResult)]) -> (Arc<ProcessSupervisor>, Arc<FakeOs>) {
    let os = Arc::new(FakeOs::default());
    for (pid, fact) in facts {
        os.fact(*pid, fact.clone());
    }
    let supervisor = Arc::new(ProcessSupervisor::new(SupervisorOptions {
        os: Some(os.clone()),
        ..SupervisorOptions::default()
    }));
    (supervisor, os)
}

#[tokio::test]
async fn a_kill_before_the_deferred_lineage_read_should_wait_for_it_and_kill() {
    let (supervisor, os) = deferred_supervisor(&[(500, running(500, "omp.exe", Some(1_000)))]);
    let (record, capture) = supervisor
        .register_run_deferred(deferred_input("run-deferred", 500, None))
        .unwrap();
    assert_eq!(record.state, RunState::Starting);
    let reader = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        capture.capture()
    });
    let killed = supervisor.kill("run-deferred", 1).await.unwrap();
    assert_eq!(reader.join().unwrap().start_time_ms, Some(1_000));
    assert_eq!(
        (killed.state, os.terminations().contains(&500)),
        (RunState::Stopped, true)
    );
}

#[tokio::test]
async fn a_deferred_read_should_keep_the_start_time_it_was_given() {
    let (supervisor, _os) = deferred_supervisor(&[(500, running(500, "omp.exe", Some(9_000)))]);
    let (_, capture) = supervisor
        .register_run_deferred(deferred_input("run-given", 500, Some(1_000)))
        .unwrap();
    assert_eq!(capture.capture().start_time_ms, Some(1_000));
    let refused = supervisor.kill("run-given", 1).await.unwrap_err();
    assert_eq!(refused.code(), "ownership_conflict");
}

#[tokio::test]
async fn a_deferred_read_finishing_after_the_exit_should_track_nothing() {
    let (supervisor, _os) = deferred_supervisor(&[(500, running(500, "omp.exe", Some(1_000)))]);
    let (_, capture) = supervisor
        .register_run_deferred(deferred_input("run-exited", 500, None))
        .unwrap();
    supervisor.notify_exit("run-exited", ExitDetail::default());
    let _ = capture.capture();
    assert_clean_baseline(&supervisor);
}

#[tokio::test]
async fn a_dropped_pending_read_should_not_hold_the_checks() {
    let (supervisor, _os) = deferred_supervisor(&[(500, running(500, "omp.exe", Some(1_000)))]);
    let (_, capture) = supervisor
        .register_run_deferred(deferred_input("run-dropped", 500, Some(1_000)))
        .unwrap();
    drop(capture);
    let verdict =
        tokio::time::timeout(Duration::from_secs(5), supervisor.settle_run("run-dropped")).await;
    assert!(verdict.is_ok());
}

#[test]
fn a_deferred_registration_of_a_supervised_run_should_be_refused() {
    let (supervisor, _os) = deferred_supervisor(&[]);
    let _pending = supervisor
        .register_run_deferred(deferred_input("run-twice", 500, None))
        .unwrap();
    let refused = supervisor
        .register_run_deferred(deferred_input("run-twice", 500, None))
        .err()
        .map(|error| error.code());
    assert_eq!(refused, Some("company_run_already_registered"));
}
