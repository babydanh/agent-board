//! [`ProcessSupervisor`] itself: run bookkeeping, ownership checks, the
//! ordered lifecycle operations and the tree kill.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use super::os::{
    self, Containment, NativeOs, ProbeResult, ProcessIdentity, ProcessOs, Signal, SignalTarget,
};
use super::{
    BlockedReason, ExitDetail, NoopPorts, OwnedProcessRef, POLL_INTERVAL, PersistedRun, PortError,
    ReconcileReport, Refusal, RegisterRun, Resources, Role, RunPorts, RunRecord, RunState,
    ShutdownReport, SupervisorError, SupervisorOptions, Verdict,
};

const EXIT_PENDING: u8 = 0;
const EXIT_SEEN: u8 = 1;
const EXIT_CLEARED: u8 = 2;

/// A tracked process and, when proven ours on Windows, the job holding its tree.
struct Tracked {
    reference: OwnedProcessRef,
    containment: Option<Box<dyn Containment>>,
}

impl Tracked {
    /// Drops the entry without killing its tree now: the containment is
    /// disarmed first. One that cannot be disarmed is leaked, and a leaked
    /// handle stays armed: the kernel closes it when this process exits, and
    /// the tree dies then, as it would had the entry never been released.
    fn release(self) {
        if let Some(containment) = self.containment {
            release_containment(containment);
        }
    }
}

/// Drops a containment without killing its tree: disarmed first, and leaked
/// if it cannot be.
fn release_containment(containment: Box<dyn Containment>) {
    if containment.disarm().is_err() {
        std::mem::forget(containment);
    }
}

struct RunEntry {
    run_id: String,
    session_id: String,
    pid: Option<u32>,
    image_name: Option<String>,
    run_epoch: u64,
    state: RunState,
    started_at: SystemTime,
    updated_at: SystemTime,
    blocked_reason: Option<BlockedReason>,
    interrupted: bool,
    interruption_reason: Option<String>,
    ports: Arc<dyn RunPorts>,
    exited: bool,
    /// Bumped whenever an operation supersedes an earlier one's waits.
    token: u64,
    /// Unique per entry, so an operation never mistakes a re-registered run
    /// of the same id for the one it holds.
    serial: u64,
    /// Operations in flight on this entry ([`Hold`]); while above zero, an
    /// entry that [`ProcessSupervisor::notify_exit`] removes stays reachable
    /// to them in [`Inner::retired`], as Node's operations keep their entry.
    holds: u32,
    /// Read by [`ProcessSupervisor::await_exit`]: pending, exited or cleared.
    exit_signal: Arc<AtomicU8>,
}

impl RunEntry {
    fn snapshot(&self) -> RunRecord {
        RunRecord {
            run_id: self.run_id.clone(),
            session_id: self.session_id.clone(),
            run_epoch: self.run_epoch,
            state: self.state,
            pid: self.pid,
            image_name: self.image_name.clone(),
            started_at: self.started_at,
            updated_at: self.updated_at,
            blocked_reason: self.blocked_reason.clone(),
            interrupted: self.interrupted,
            interruption_reason: self.interruption_reason.clone(),
        }
    }

    fn transition(&mut self, state: RunState) {
        self.state = state;
        self.updated_at = SystemTime::now();
        if state != RunState::Blocked {
            self.blocked_reason = None;
        }
    }

    fn block(&mut self, code: &'static str, message: impl Into<String>) {
        self.state = RunState::Blocked;
        self.blocked_reason = Some(BlockedReason {
            code,
            message: message.into(),
        });
        self.updated_at = SystemTime::now();
    }
}

enum DisposeState {
    Idle,
    Running,
    Done(ShutdownReport),
}

struct Inner {
    role: Role,
    tracked: BTreeMap<u32, Tracked>,
    /// Lineage reads still in flight ([`PendingCapture`]), by PID: the id of
    /// the read that may still fill that PID's tracked record.
    captures: BTreeMap<u32, u64>,
    runs: Vec<RunEntry>,
    /// Runs no longer supervised but still held by an operation in flight.
    retired: Vec<RunEntry>,
    next_serial: u64,
    dispose: DisposeState,
}

impl Inner {
    fn run(&self, run_id: &str) -> Option<&RunEntry> {
        self.runs.iter().find(|entry| entry.run_id == run_id)
    }

    fn run_mut(&mut self, run_id: &str) -> Option<&mut RunEntry> {
        self.runs.iter_mut().find(|entry| entry.run_id == run_id)
    }

    /// The entry an operation holds, supervised or retired.
    fn held(&self, serial: u64) -> Option<&RunEntry> {
        self.runs
            .iter()
            .chain(&self.retired)
            .find(|entry| entry.serial == serial)
    }

    fn held_mut(&mut self, serial: u64) -> Option<&mut RunEntry> {
        self.runs
            .iter_mut()
            .chain(&mut self.retired)
            .find(|entry| entry.serial == serial)
    }

    fn next_serial(&mut self) -> u64 {
        self.next_serial += 1;
        self.next_serial
    }

    fn run_at_epoch(
        &mut self,
        run_id: &str,
        run_epoch: u64,
    ) -> Result<&mut RunEntry, SupervisorError> {
        let entry = self
            .run_mut(run_id)
            .ok_or_else(|| SupervisorError::RunNotFound {
                run_id: run_id.to_owned(),
            })?;
        if entry.run_epoch != run_epoch {
            return Err(SupervisorError::StaleEpoch {
                run_id: run_id.to_owned(),
                current: entry.run_epoch,
                given: run_epoch,
            });
        }
        Ok(entry)
    }

    fn tracked_reference(&self, pid: Option<u32>) -> Option<OwnedProcessRef> {
        pid.and_then(|pid| self.tracked.get(&pid))
            .map(|tracked| tracked.reference.clone())
    }

    fn untrack(&mut self, pid: u32) -> bool {
        // A lineage read still in flight no longer applies (Node's `release`
        // drops its capture too).
        self.captures.remove(&pid);
        self.tracked.remove(&pid).map(Tracked::release).is_some()
    }

    /// Tracks `reference`, replacing (and releasing) any earlier record of
    /// that PID and any lineage read still pending for it.
    fn insert_tracked(
        &mut self,
        reference: OwnedProcessRef,
        containment: Option<Box<dyn Containment>>,
    ) {
        let pid = reference.pid;
        self.captures.remove(&pid);
        // A detach may have made this supervisor a follower while the job was
        // being created; a follower holds no job.
        let containment = match containment {
            Some(job) if self.role != Role::Owner => {
                release_containment(job);
                None
            }
            other => other,
        };
        let tracked = Tracked {
            reference,
            containment,
        };
        if let Some(previous) = self.tracked.insert(pid, tracked) {
            previous.release();
        }
    }

    /// Supervises a new run (state `Starting`); its process is not tracked here.
    fn insert_run(
        &mut self,
        input: RegisterRun,
        now: SystemTime,
    ) -> Result<RunRecord, SupervisorError> {
        if self.run(&input.run_id).is_some() {
            return Err(SupervisorError::AlreadyRegistered {
                run_id: input.run_id,
            });
        }
        let serial = self.next_serial();
        let entry = RunEntry {
            run_id: input.run_id,
            session_id: input.session_id,
            pid: Some(input.pid),
            image_name: Some(os::basename(&input.image_name).to_owned()),
            run_epoch: input.run_epoch,
            state: RunState::Starting,
            started_at: now,
            updated_at: now,
            blocked_reason: None,
            interrupted: false,
            interruption_reason: None,
            ports: input.ports.unwrap_or_else(|| Arc::new(NoopPorts)),
            exited: false,
            token: 0,
            serial,
            holds: 0,
            exit_signal: Arc::new(AtomicU8::new(EXIT_PENDING)),
        };
        let record = entry.snapshot();
        self.runs.push(entry);
        Ok(record)
    }

    /// Retires a run: reaps its handle, supersedes its waits, wakes its
    /// waiters. `interrupted` is the caller's judgement: a planned stop is not
    /// an interruption, an exit nobody asked for is.
    fn release_run(&mut self, serial: u64, state: RunState, reason: &str, interrupted: bool) {
        let Some(entry) = self.held_mut(serial) else {
            return;
        };
        let pid = entry.pid.take();
        entry.token += 1;
        entry.exited = true;
        entry.state = state;
        entry.updated_at = SystemTime::now();
        entry.interrupted |= interrupted;
        entry
            .interruption_reason
            .get_or_insert_with(|| reason.to_owned());
        entry.exit_signal.store(EXIT_SEEN, Ordering::SeqCst);
        // The tracking entry exists to authorise a signal; a released run is terminal.
        if let Some(pid) = pid {
            self.untrack(pid);
        }
    }

    fn clear_all_tracking(&mut self) -> usize {
        let handles = self.runs.len() + self.tracked.len();
        for entry in &mut self.runs {
            entry.token += 1;
            let _ = entry.exit_signal.compare_exchange(
                EXIT_PENDING,
                EXIT_CLEARED,
                Ordering::SeqCst,
                Ordering::SeqCst,
            );
        }
        // An operation in flight keeps its entry, as Node's keeps the object.
        let held: Vec<_> = self
            .runs
            .drain(..)
            .filter(|entry| entry.holds > 0)
            .collect();
        self.retired.extend(held);
        self.captures.clear();
        for tracked in std::mem::take(&mut self.tracked).into_values() {
            tracked.release();
        }
        handles
    }
}

/// One operation's claim on a run entry; see [`RunEntry::holds`].
struct Hold<'a> {
    inner: &'a Mutex<Inner>,
    run_id: String,
    serial: u64,
}

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = inner.held_mut(self.serial) {
            entry.holds = entry.holds.saturating_sub(1);
        }
        let serial = self.serial;
        inner
            .retired
            .retain(|entry| entry.serial != serial || entry.holds > 0);
    }
}

/// Keeps one pending [`ProcessSupervisor::await_exit`] counted, even when the
/// caller drops the future.
struct WaiterGuard<'a>(&'a AtomicUsize);

impl<'a> WaiterGuard<'a> {
    fn new(counter: &'a AtomicUsize) -> Self {
        counter.fetch_add(1, Ordering::SeqCst);
        Self(counter)
    }
}

impl Drop for WaiterGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Lets another dispose run if this one is dropped before it finishes.
struct DisposeGuard<'a> {
    inner: &'a Mutex<Inner>,
    finished: bool,
}

impl Drop for DisposeGuard<'_> {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(inner.dispose, DisposeState::Running) {
            inner.dispose = DisposeState::Idle;
        }
    }
}

/// Without a start time on both sides, a recycled PID running the same image
/// is indistinguishable from ours: that is a refusal, not a yes.
fn judge(image_name: &str, recorded_start: Option<u64>, identity: &ProcessIdentity) -> Verdict {
    let image_matches = os::same_image(image_name, identity);
    match (recorded_start, identity.start_time_ms) {
        (Some(recorded), Some(observed))
            if os::same_start_time(recorded, observed, identity.start_time_source)
                && image_matches =>
        {
            Verdict::Owned
        }
        (Some(_), Some(_)) => Verdict::Conflict,
        _ if image_matches => Verdict::Unproven,
        _ => Verdict::Conflict,
    }
}

/// Whether `pid` still runs as the process that started at `start_time_ms`.
fn runs_as(os: &dyn ProcessOs, pid: u32, start_time_ms: u64) -> bool {
    match os.probe(pid) {
        ProbeResult::Running(identity) => identity.start_time_ms.is_some_and(|start| {
            os::same_start_time(start_time_ms, start, identity.start_time_source)
        }),
        ProbeResult::Absent | ProbeResult::Unknown(_) => false,
    }
}

fn refusal_code(verdict: Verdict) -> &'static str {
    if verdict == Verdict::Conflict {
        "ownership_conflict"
    } else {
        "ownership_unproven"
    }
}

fn ownership_error(run_id: &str, code: &'static str, action: &'static str) -> SupervisorError {
    let run_id = run_id.to_owned();
    if code == "ownership_conflict" {
        SupervisorError::OwnershipConflict { run_id, action }
    } else {
        SupervisorError::OwnershipUnproven { run_id, action }
    }
}

/// Lineage-checked owner of child processes; the only place allowed to signal
/// or kill one. See the module docs for the guarantees.
pub struct ProcessSupervisor {
    os: Arc<dyn ProcessOs>,
    inner: Mutex<Inner>,
    exit_waiters: AtomicUsize,
    shutdown_grace: Duration,
    terminate_grace: Duration,
    quiesce_timeout: Duration,
}

impl fmt::Debug for ProcessSupervisor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProcessSupervisor")
            .field("resources", &self.resources())
            .finish_non_exhaustive()
    }
}

impl ProcessSupervisor {
    /// Builds a supervisor.
    #[must_use]
    pub fn new(options: SupervisorOptions) -> Self {
        Self {
            os: options.os.unwrap_or_else(|| Arc::new(NativeOs)),
            inner: Mutex::new(Inner {
                role: options.role,
                tracked: BTreeMap::new(),
                captures: BTreeMap::new(),
                runs: Vec::new(),
                retired: Vec::new(),
                next_serial: 0,
                dispose: DisposeState::Idle,
            }),
            exit_waiters: AtomicUsize::new(0),
            shutdown_grace: options.shutdown_grace,
            terminate_grace: options.terminate_grace,
            quiesce_timeout: options.quiesce_timeout,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Claims the run for an operation: it must be at `run_epoch`; `start`
    /// applies the operation's first change under the same lock.
    fn hold<T>(
        &self,
        run_id: &str,
        run_epoch: u64,
        start: impl FnOnce(&mut RunEntry) -> T,
    ) -> Result<(Hold<'_>, T), SupervisorError> {
        let mut inner = self.lock();
        let entry = inner.run_at_epoch(run_id, run_epoch)?;
        entry.holds += 1;
        let hold = Hold {
            inner: &self.inner,
            run_id: run_id.to_owned(),
            serial: entry.serial,
        };
        Ok((hold, start(entry)))
    }

    /// Like [`Self::update`], on the entry the operation holds even after
    /// [`Self::notify_exit`] retired it.
    fn update_held<T>(
        &self,
        hold: &Hold<'_>,
        change: impl FnOnce(&mut RunEntry) -> T,
    ) -> Result<T, SupervisorError> {
        self.lock()
            .held_mut(hold.serial)
            .map(change)
            .ok_or_else(|| SupervisorError::RunNotFound {
                run_id: hold.run_id.clone(),
            })
    }

    fn update<T>(
        &self,
        run_id: &str,
        change: impl FnOnce(&mut RunEntry) -> T,
    ) -> Result<T, SupervisorError> {
        self.lock()
            .run_mut(run_id)
            .map(change)
            .ok_or_else(|| SupervisorError::RunNotFound {
                run_id: run_id.to_owned(),
            })
    }

    // ── Ownership ──────────────────────────────────────────────────────────

    /// Number of tracked processes.
    #[must_use]
    pub fn tracked_count(&self) -> usize {
        self.lock().tracked.len()
    }

    /// PIDs of the tracked processes, ascending.
    #[must_use]
    pub fn tracked_pids(&self) -> Vec<u32> {
        self.lock().tracked.keys().copied().collect()
    }

    /// Records a child the caller launched. A given `start_time_ms` is kept as
    /// the authority; otherwise the OS start time is read now. When the live
    /// process is proven to be that process (owner role), its tree is put in a
    /// kill-on-close job on Windows.
    pub fn track(&self, pid: u32, image_name: &str, start_time_ms: Option<u64>) -> OwnedProcessRef {
        let (reference, containment) =
            self.observe(pid, image_name, start_time_ms, SystemTime::now());
        self.lock().insert_tracked(reference.clone(), containment);
        reference
    }

    /// Reads `pid`'s lineage now and, when the live process is proven to be
    /// it (owner role), contains its tree.
    fn observe(
        &self,
        pid: u32,
        image_name: &str,
        start_time_ms: Option<u64>,
        spawned_at: SystemTime,
    ) -> (OwnedProcessRef, Option<Box<dyn Containment>>) {
        let probe = self.os.probe(pid);
        let live = match &probe {
            ProbeResult::Running(identity) => Some(identity),
            ProbeResult::Absent | ProbeResult::Unknown(_) => None,
        };
        let reference = OwnedProcessRef {
            pid,
            image_name: os::basename(image_name).to_owned(),
            spawned_at,
            // Never overwrite a recorded start time with a fresh reading: that
            // would make a recycled PID look like ours.
            start_time_ms: start_time_ms
                .or_else(|| live.and_then(|identity| identity.start_time_ms)),
            process_group_id: live.and_then(|identity| identity.process_group_id),
        };
        let containment = self.contain_if_proven(&reference, live);
        (reference, containment)
    }

    /// Whether a lineage read of `pid` is still in flight.
    fn capture_pending(&self, pid: u32) -> bool {
        self.lock().captures.contains_key(&pid)
    }

    /// Waits for a lineage read of `pid` still in flight (Node's
    /// `settleCapture`): every ownership decision is made on the record it fills.
    async fn settle_capture(&self, pid: u32) {
        while self.capture_pending(pid) {
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    }

    /// Waits for the lineage read of the run's process, when one registered by
    /// [`Self::register_run_deferred`] is still in flight.
    pub async fn settle_run(&self, run_id: &str) {
        let pid = self.lock().run(run_id).and_then(|entry| entry.pid);
        if let Some(pid) = pid {
            self.settle_capture(pid).await;
        }
    }

    /// Tracks a process with its lineage read now, replacing any earlier record
    /// of that PID. Prefer this right after a spawn.
    pub fn capture_process(&self, pid: u32, image_name: &str) -> OwnedProcessRef {
        self.lock().untrack(pid);
        self.track(pid, image_name, None)
    }

    fn contain_if_proven(
        &self,
        reference: &OwnedProcessRef,
        live: Option<&ProcessIdentity>,
    ) -> Option<Box<dyn Containment>> {
        if self.lock().role != Role::Owner {
            return None;
        }
        let identity = live?;
        let observed = identity.start_time_ms?;
        if judge(&reference.image_name, reference.start_time_ms, identity) != Verdict::Owned {
            return None;
        }
        // `contain` re-checks the start time on the very handle it assigns, so
        // the PID cannot be recycled between this proof and the assignment.
        self.os.contain(reference.pid, observed).ok().flatten()
    }

    /// Stops tracking a PID WITHOUT killing it (spawn failure, command
    /// timeout). Its job is disarmed, so the tree keeps running. Returns
    /// whether anything was tracked.
    pub fn release(&self, pid: u32) -> bool {
        let mut inner = self.lock();
        for entry in &mut inner.runs {
            if entry.pid == Some(pid) {
                entry.token += 1;
            }
        }
        inner.untrack(pid)
    }

    /// Whether the live PID is provably the process recorded for it. Judged
    /// on the tracked record (the ORIGINAL start time), or on `reference`'s
    /// own fields when the PID is no longer tracked; never on a fresh reading.
    /// Reads the OS on the caller's thread; the async operations read it on
    /// the blocking pool instead.
    #[must_use]
    pub fn verify(&self, reference: &OwnedProcessRef) -> Verdict {
        if reference.pid == 0 {
            return Verdict::Gone;
        }
        self.judge_probe(reference, self.os.probe(reference.pid))
            .map_or_else(|verdict| verdict, |_| Verdict::Owned)
    }

    /// [`Self::verify`] off the async workers, keeping the live identity
    /// when it is `Owned`.
    async fn prove(&self, reference: &OwnedProcessRef) -> Result<ProcessIdentity, Verdict> {
        let pid = reference.pid;
        if pid == 0 {
            return Err(Verdict::Gone);
        }
        self.settle_capture(pid).await;
        let probe = self
            .os_call(move |os| os.probe(pid))
            .await
            .unwrap_or_else(|| ProbeResult::Unknown("probe cancelled".to_owned()));
        self.judge_probe(reference, probe)
    }

    fn judge_probe(
        &self,
        reference: &OwnedProcessRef,
        probe: ProbeResult,
    ) -> Result<ProcessIdentity, Verdict> {
        let identity = match probe {
            ProbeResult::Running(identity) => identity,
            ProbeResult::Absent => return Err(Verdict::Gone),
            ProbeResult::Unknown(_) => return Err(Verdict::Unproven),
        };
        let recorded = self.recorded(reference);
        match judge(&recorded.image_name, recorded.start_time_ms, &identity) {
            Verdict::Owned => Ok(identity),
            refused => Err(refused),
        }
    }

    /// Runs OS calls on the blocking pool: a `ps`/`kill` spawn may take up
    /// to [`super::COMMAND_TIMEOUT`], a Toolhelp snapshot or a `/proc` walk
    /// reads the whole table, and none of that may hold an async worker.
    /// `None` only when the runtime is shutting down.
    async fn os_call<T: Send + 'static>(
        &self,
        call: impl FnOnce(&dyn ProcessOs) -> T + Send + 'static,
    ) -> Option<T> {
        let os = Arc::clone(&self.os);
        match tokio::task::spawn_blocking(move || call(os.as_ref())).await {
            Ok(value) => Some(value),
            Err(error) => match error.try_into_panic() {
                Ok(panic) => std::panic::resume_unwind(panic),
                Err(_) => None,
            },
        }
    }

    fn recorded(&self, reference: &OwnedProcessRef) -> OwnedProcessRef {
        self.lock()
            .tracked_reference(Some(reference.pid))
            .unwrap_or_else(|| reference.clone())
    }

    /// Terminates a verified-owned tree. `Conflict` and `Unproven` come back
    /// unchanged and nothing is signalled. A follower always gets `Unproven`.
    pub async fn terminate_tree(&self, reference: &OwnedProcessRef) -> Verdict {
        if self.lock().role == Role::Follower {
            return Verdict::Unproven;
        }
        let root = match self.prove(reference).await {
            Ok(root) => root,
            Err(Verdict::Gone) => {
                self.lock().untrack(reference.pid);
                return Verdict::Gone;
            }
            Err(refused) => return refused,
        };
        self.signal_tree(&self.recorded(reference), &root).await;
        self.lock().untrack(reference.pid);
        Verdict::Terminated
    }

    /// Terminates every tracked process (shutdown, crash takeover); returns
    /// one verdict per process. Every record is released afterwards.
    pub async fn dispose_all(&self) -> Vec<Verdict> {
        let references: Vec<_> = self
            .lock()
            .tracked
            .values()
            .map(|tracked| tracked.reference.clone())
            .collect();
        let mut verdicts = Vec::with_capacity(references.len());
        for reference in &references {
            verdicts.push(self.terminate_tree(reference).await);
        }
        let mut inner = self.lock();
        inner.captures.clear();
        for tracked in std::mem::take(&mut inner.tracked).into_values() {
            tracked.release();
        }
        verdicts
    }

    /// Takes down a tree already proven ours: the job (Windows), the group
    /// (POSIX group leader) or the root itself, plus every descendant proven
    /// by the parent chain; polite first, forced after the terminate grace.
    /// `root` is the identity just read that proved it ours.
    async fn signal_tree(&self, reference: &OwnedProcessRef, root: &ProcessIdentity) {
        let Some(start_time_ms) = root.start_time_ms else {
            return;
        };
        let pid = reference.pid;
        // Read before anything dies: a dead parent can no longer vouch for its children.
        let fresh = root.clone();
        let (descendants, own_group) = self
            .os_call(move |os| (os::descendants(os, &fresh), os.own_process_group()))
            .await
            .unwrap_or_default();
        if let Some(containment) = self
            .lock()
            .tracked
            .get(&pid)
            .and_then(|tracked| tracked.containment.as_ref())
        {
            let _ = containment.terminate();
        }
        // Never signal a group we do not lead, nor our own: that would hit
        // whatever shares it, this process included.
        let group = reference
            .process_group_id
            .filter(|group| *group == pid && Some(*group) != own_group);
        let root = group.map_or(
            SignalTarget::Process { pid, start_time_ms },
            SignalTarget::Group,
        );
        self.send(Some(root), descendants.clone(), Signal::Terminate)
            .await;
        if self.wait_for_gone(reference, &descendants).await {
            return;
        }
        // Escalate only on what is still provably ours. A root that exited
        // (or whose PID was reused) during the grace takes its group with it:
        // the group id may name a stranger's group by now.
        let survivors = self.still_running(descendants).await;
        let root = (self.prove(reference).await.is_ok()).then_some(root);
        self.send(root, survivors.clone(), Signal::Kill).await;
        self.wait_for_gone(reference, &survivors).await;
    }

    /// The `(pid, start time)` pairs that still run as those processes.
    async fn still_running(&self, processes: Vec<(u32, u64)>) -> Vec<(u32, u64)> {
        if processes.is_empty() {
            return processes;
        }
        self.os_call(move |os| {
            processes
                .into_iter()
                .filter(|&(pid, start_time_ms)| runs_as(os, pid, start_time_ms))
                .collect()
        })
        .await
        .unwrap_or_default()
    }

    async fn send(&self, root: Option<SignalTarget>, descendants: Vec<(u32, u64)>, signal: Signal) {
        // Failures are expected (a target already gone, a job that killed it
        // first); the probe in wait_for_gone is the authority.
        self.os_call(move |os| {
            if let Some(root) = root {
                let _ = os.signal(root, signal);
            }
            for (pid, start_time_ms) in descendants {
                let _ = os.signal(SignalTarget::Process { pid, start_time_ms }, signal);
            }
        })
        .await;
    }

    /// Waits until the root no longer runs as ours (exited, or its PID now
    /// belongs to a stranger) and no descendant still runs; false at the
    /// terminate grace.
    async fn wait_for_gone(&self, root: &OwnedProcessRef, descendants: &[(u32, u64)]) -> bool {
        let deadline = Instant::now() + self.terminate_grace;
        loop {
            let root_gone = matches!(
                self.prove(root).await,
                Err(Verdict::Gone | Verdict::Conflict)
            );
            if root_gone && self.still_running(descendants.to_vec()).await.is_empty() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    }

    // ── Run lifecycle ──────────────────────────────────────────────────────

    /// Number of supervised runs.
    #[must_use]
    pub fn run_count(&self) -> usize {
        self.lock().runs.len()
    }

    /// Supervises a run and tracks its process (state `Starting`).
    ///
    /// # Errors
    /// [`SupervisorError::AlreadyRegistered`] when the run id is supervised.
    pub fn register_run(&self, input: RegisterRun) -> Result<RunRecord, SupervisorError> {
        let (pid, image_name, start_time_ms) =
            (input.pid, input.image_name.clone(), input.start_time_ms);
        let record = self.lock().insert_run(input, SystemTime::now())?;
        self.track(pid, &image_name, start_time_ms);
        Ok(record)
    }

    /// [`Self::register_run`] without reading the OS, for a caller that must
    /// not block (an RPC read loop): the run is supervised at once and its
    /// process tracked with the given start time only; the returned
    /// [`PendingCapture`] reads the lineage, as Node's `track` does
    /// asynchronously. Run it off the async workers. Until it has run or is
    /// dropped, every ownership check of that PID (kill, restart, dispose,
    /// [`Self::settle_run`]) waits for it, as Node's `settleCapture`.
    ///
    /// # Errors
    /// [`SupervisorError::AlreadyRegistered`] when the run id is supervised.
    pub fn register_run_deferred(
        self: &Arc<Self>,
        input: RegisterRun,
    ) -> Result<(RunRecord, PendingCapture), SupervisorError> {
        let now = SystemTime::now();
        let (pid, start_time_ms) = (input.pid, input.start_time_ms);
        let image_name = input.image_name.clone();
        let mut inner = self.lock();
        let record = inner.insert_run(input, now)?;
        let provisional = OwnedProcessRef {
            pid,
            image_name: os::basename(&image_name).to_owned(),
            spawned_at: now,
            start_time_ms,
            process_group_id: None,
        };
        inner.insert_tracked(provisional, None);
        let id = inner.next_serial();
        inner.captures.insert(pid, id);
        drop(inner);
        let capture = PendingCapture {
            supervisor: Arc::clone(self),
            pid,
            image_name,
            start_time_ms,
            spawned_at: now,
            id,
        };
        Ok((record, capture))
    }

    /// Snapshot of a run.
    #[must_use]
    pub fn get_run(&self, run_id: &str) -> Option<RunRecord> {
        self.lock().run(run_id).map(RunEntry::snapshot)
    }

    /// Proves, without touching anything, that the run's process is still the
    /// one it started: the preflight of a durable mutation. Judged on the
    /// ORIGINAL record; `Unproven` when the OS will not answer or the run has
    /// no tracked process.
    ///
    /// # Errors
    /// Unknown run, or a stale epoch.
    pub fn verify_run_ownership(
        &self,
        run_id: &str,
        run_epoch: u64,
    ) -> Result<Verdict, SupervisorError> {
        let reference = {
            let mut inner = self.lock();
            let pid = inner.run_at_epoch(run_id, run_epoch)?.pid;
            inner.tracked_reference(pid)
        };
        Ok(reference.map_or(Verdict::Unproven, |reference| self.verify(&reference)))
    }

    /// Cooperative pause: abort the active generation and wait for real
    /// quiescence. NOTHING is killed; a run that will not go quiet becomes
    /// `Blocked` (`quiesce_timeout`) while its process keeps running.
    ///
    /// # Errors
    /// Unknown run, stale epoch, or [`SupervisorError::PauseFailed`] when the
    /// abort or the quiescence read fails (the run is then `Blocked`).
    pub async fn pause(
        &self,
        run_id: &str,
        run_epoch: u64,
        quiesce_timeout: Option<Duration>,
    ) -> Result<RunRecord, SupervisorError> {
        let (hold, (ports, epoch, token)) = self.hold(run_id, run_epoch, |entry| {
            entry.transition(RunState::Pausing);
            entry.token += 1;
            (entry.ports.clone(), entry.run_epoch, entry.token)
        })?;
        let timeout = quiesce_timeout.unwrap_or(self.quiesce_timeout);
        let quiet = match ports.abort(epoch).await {
            Ok(()) => {
                self.wait_for_quiescence(&hold, ports.as_ref(), epoch, token, timeout)
                    .await
            }
            Err(source) => Err(source),
        };
        let quiet = match quiet {
            Ok(quiet) => quiet,
            Err(source) => {
                self.update_held(&hold, |entry| {
                    entry.block(
                        "abort_failed",
                        format!("Pause could not abort the run: {source}"),
                    );
                })?;
                return Err(SupervisorError::PauseFailed {
                    run_id: run_id.to_owned(),
                    source,
                });
            }
        };
        self.update_held(&hold, |entry| {
            if quiet {
                entry.transition(RunState::Paused);
            } else {
                entry.block(
                    "quiesce_timeout",
                    "The run did not reach quiescence before the pause deadline; nothing was killed.",
                );
            }
            entry.snapshot()
        })
    }

    /// Continues a paused run on a new epoch, so approvals and answers of the
    /// previous generation cannot be replayed. With no tracked process it goes
    /// back to `Starting` (the caller relaunches); an unprovable one blocks.
    ///
    /// # Errors
    /// Unknown run, or a stale epoch.
    pub fn resume(&self, run_id: &str, run_epoch: u64) -> Result<RunRecord, SupervisorError> {
        let reference = {
            let mut inner = self.lock();
            let pid = inner.run_at_epoch(run_id, run_epoch)?.pid;
            inner.tracked_reference(pid)
        };
        let proven = reference.map(|reference| self.verify(&reference) == Verdict::Owned);
        self.update(run_id, |entry| {
            if proven == Some(false) {
                entry.block(
                    "ownership_unproven",
                    "The paused run's process could not be proven owned; a relaunch is required.",
                );
            } else {
                entry.run_epoch += 1;
                entry.transition(if proven.is_some() {
                    RunState::Running
                } else {
                    RunState::Starting
                });
            }
            entry.snapshot()
        })
    }

    /// Restarts one generation. The order IS the safety property: abort,
    /// quiesce, persist, close the PTY, and only then terminate the verified
    /// tree and bump the epoch. A failure before the bump leaves the run
    /// `Blocked` on the old epoch (`quiesce_timeout`, `restart_failed`).
    ///
    /// # Errors
    /// Unknown run, stale epoch, or an ownership refusal at kill time.
    pub async fn restart(
        &self,
        run_id: &str,
        run_epoch: u64,
        quiesce_timeout: Option<Duration>,
    ) -> Result<RunRecord, SupervisorError> {
        let (hold, (ports, epoch, token)) = self.hold(run_id, run_epoch, |entry| {
            entry.transition(RunState::Stopping);
            entry.token += 1;
            (entry.ports.clone(), entry.run_epoch, entry.token)
        })?;
        let timeout = quiesce_timeout.unwrap_or(self.quiesce_timeout);
        let prepared: Result<bool, PortError> = async {
            ports.abort(epoch).await?;
            if !self
                .wait_for_quiescence(&hold, ports.as_ref(), epoch, token, timeout)
                .await?
            {
                return Ok(false);
            }
            let record = self.update_held(&hold, |entry| entry.snapshot())?;
            ports
                .persist(&record)
                .await
                .map_err(|err| format!("Could not persist run {run_id}: {err}"))?;
            Ok(true)
        }
        .await;
        match prepared {
            Ok(true) => self.finish_run(&hold, "restart").await,
            Ok(false) => self.update_held(&hold, |entry| {
                entry.block(
                    "quiesce_timeout",
                    "The run stayed busy; the restart was abandoned before anything was closed.",
                );
                entry.snapshot()
            }),
            Err(err) => self.update_held(&hold, |entry| {
                entry.block(
                    "restart_failed",
                    format!("Restart aborted before the epoch bump: {err}"),
                );
                entry.snapshot()
            }),
        }
    }

    /// Kills now: terminates the verified tree, marks the attempt interrupted
    /// and bumps the epoch. No rollback, no retry: a killed run stays killed.
    ///
    /// # Errors
    /// Unknown run, stale epoch, or an ownership refusal (the run is then
    /// `Blocked`, its PTY untouched and its epoch unchanged).
    pub async fn kill(&self, run_id: &str, run_epoch: u64) -> Result<RunRecord, SupervisorError> {
        let (hold, ()) = self.hold(run_id, run_epoch, |entry| {
            entry.transition(RunState::Stopping);
            entry.token += 1;
        })?;
        self.finish_run(&hold, "killed").await
    }

    /// Shared tail of kill/restart. Ownership is proven FIRST: a process we
    /// cannot vouch for is not even hung up, because hanging up a recycled
    /// PID's terminal is the same damage as killing it.
    async fn finish_run(
        &self,
        hold: &Hold<'_>,
        action: &'static str,
    ) -> Result<RunRecord, SupervisorError> {
        let run_id = hold.run_id.as_str();
        if let Some(code) = self.refusal_for(hold).await {
            self.refuse_run(hold, code, action);
            return Err(ownership_error(run_id, code, action));
        }
        let (ports, epoch) =
            self.update_held(hold, |entry| (entry.ports.clone(), entry.run_epoch))?;
        // The tree kill is what frees the process; a PTY that refuses to close
        // must not turn a kill into a no-op.
        let _ = ports.close_pty(epoch).await;
        let outcome = self.terminate_run_process(hold).await;
        if !matches!(outcome, Verdict::Terminated | Verdict::Gone) {
            let code = refusal_code(outcome);
            self.refuse_run(hold, code, action);
            return Err(ownership_error(run_id, code, action));
        }
        self.update_held(hold, |entry| {
            entry.run_epoch += 1;
            entry.interrupted = true;
            entry.interruption_reason = Some(action.to_owned());
            entry.pid = None;
            entry.transition(RunState::Stopped);
            entry.snapshot()
        })
    }

    /// Why this run's process must not be touched; a pure read.
    async fn refusal_for(&self, hold: &Hold<'_>) -> Option<&'static str> {
        let reference = {
            let inner = self.lock();
            inner.tracked_reference(inner.held(hold.serial)?.pid)?
        };
        match self.prove(&reference).await {
            Err(refused @ (Verdict::Conflict | Verdict::Unproven)) => Some(refusal_code(refused)),
            Ok(_) | Err(Verdict::Owned | Verdict::Terminated | Verdict::Gone) => None,
        }
    }

    fn refuse_run(&self, hold: &Hold<'_>, code: &'static str, action: &str) {
        let _ = self.update_held(hold, |entry| {
            entry.block(
                code,
                format!(
                    "{action} refused: the live PID is not provably the process this run started."
                ),
            );
        });
    }

    async fn terminate_run_process(&self, hold: &Hold<'_>) -> Verdict {
        let reference = {
            let mut inner = self.lock();
            let pid = inner.held(hold.serial).and_then(|entry| entry.pid);
            let Some(reference) = inner.tracked_reference(pid) else {
                if let Some(entry) = inner.held_mut(hold.serial) {
                    entry.pid = None;
                }
                return Verdict::Gone;
            };
            reference
        };
        let verdict = match self.prove(&reference).await {
            Ok(root) => {
                self.signal_tree(&reference, &root).await;
                Verdict::Terminated
            }
            Err(Verdict::Gone) => Verdict::Gone,
            Err(refused) => return refused,
        };
        let mut inner = self.lock();
        inner.untrack(reference.pid);
        if let Some(entry) = inner.held_mut(hold.serial) {
            entry.pid = None;
        }
        verdict
    }

    async fn wait_for_quiescence(
        &self,
        hold: &Hold<'_>,
        ports: &dyn RunPorts,
        run_epoch: u64,
        token: u64,
        timeout: Duration,
    ) -> Result<bool, PortError> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            // A superseded wait (kill, release, dispose) stops instead of racing.
            let current = self
                .lock()
                .held(hold.serial)
                .is_some_and(|entry| entry.token == token && !entry.exited);
            if !current {
                return Ok(false);
            }
            if ports.is_quiescent(run_epoch).await? {
                return Ok(true);
            }
            tokio::time::sleep(POLL_INTERVAL).await;
        }
        Ok(false)
    }

    /// The PTY or runner reports an exit: the handle is reaped, waiters wake,
    /// and the run is released. An exit nobody asked for is an interruption; a
    /// planned stop (`expected`) is not.
    pub fn notify_exit(&self, run_id: &str, detail: ExitDetail) -> Option<RunRecord> {
        let reason = match (detail.signal, detail.exit_code) {
            (Some(signal), _) => format!("signal {signal}"),
            (None, Some(code)) => format!("exit {code}"),
            (None, None) => "exit unknown".to_owned(),
        };
        let mut inner = self.lock();
        let index = inner.runs.iter().position(|entry| entry.run_id == run_id)?;
        let serial = inner.runs[index].serial;
        inner.release_run(serial, RunState::Stopped, &reason, !detail.expected);
        // The run is finished and the caller told; an operation still holding
        // it finishes on the retired entry (Node keeps its object the same way).
        let entry = inner.runs.remove(index);
        let record = entry.snapshot();
        if entry.holds > 0 {
            inner.retired.push(entry);
        }
        Some(record)
    }

    /// Waits until the run's process is really gone: reported through
    /// [`Self::notify_exit`], or seen absent by the OS. False at the deadline,
    /// or when the run is cleared by a dispose.
    pub async fn await_exit(&self, run_id: &str, timeout: Duration) -> bool {
        let (exit_signal, pid) = {
            let inner = self.lock();
            match inner.run(run_id) {
                None => return true,
                Some(entry) if entry.exited => return true,
                Some(entry) => (entry.exit_signal.clone(), entry.pid),
            }
        };
        let _waiter = WaiterGuard::new(&self.exit_waiters);
        let deadline = Instant::now() + timeout;
        loop {
            match exit_signal.load(Ordering::SeqCst) {
                EXIT_SEEN => return true,
                EXIT_CLEARED => return false,
                _ => {}
            }
            if let Some(pid) = pid {
                let probe = self.os_call(move |os| os.probe(pid)).await;
                if probe == Some(ProbeResult::Absent) {
                    return true;
                }
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            tokio::time::sleep(POLL_INTERVAL.min(deadline - now)).await;
        }
    }

    /// Startup reconciliation of a previous owner's runs. A persisted PID is
    /// never acted on by itself: without a start time on both sides it is
    /// blocked; a dead PID is `crashed`; a proven-owned live PID is supervised
    /// again (state `Crashed`). Nothing is killed, and nothing is put in a job.
    pub fn reconcile(&self, records: &[PersistedRun]) -> ReconcileReport {
        let mut report = ReconcileReport::default();
        for record in records {
            let was_active = record
                .state
                .is_some_and(|state| !matches!(state, RunState::Stopped | RunState::Crashed));
            if was_active {
                report.interrupted.push(record.run_id.clone());
            }
            let Some(pid) = record.pid else {
                report.crashed.push(record.run_id.clone());
                continue;
            };
            match self.reconcile_one(record, pid, was_active) {
                Ok(true) => report.owned.push(record.run_id.clone()),
                Ok(false) => report.crashed.push(record.run_id.clone()),
                Err(refusal) => report.blocked.push(refusal),
            }
        }
        report
    }

    /// `Ok(true)` when re-adopted, `Ok(false)` when the PID is dead.
    fn reconcile_one(
        &self,
        record: &PersistedRun,
        pid: u32,
        was_active: bool,
    ) -> Result<bool, Refusal> {
        let refuse = |code: &'static str, message: String| Refusal {
            run_id: record.run_id.clone(),
            code,
            message,
        };
        let identity = match self.os.probe(pid) {
            ProbeResult::Absent => return Ok(false),
            ProbeResult::Unknown(_) => {
                return Err(refuse(
                    "ownership_unproven",
                    format!("Could not read the identity of PID {pid}; refusing to touch it."),
                ));
            }
            ProbeResult::Running(identity) => identity,
        };
        let (Some(recorded), Some(_)) = (record.start_time_ms, identity.start_time_ms) else {
            let message = if identity.start_time_ms.is_none() {
                format!("The OS reported no start time for PID {pid}; refusing to touch it.")
            } else {
                format!(
                    "PID {pid} was persisted without a start time; a PID alone is not proof of ownership."
                )
            };
            return Err(refuse("ownership_unproven", message));
        };
        let image = record.image_name.as_deref().unwrap_or_default();
        if judge(image, Some(recorded), &identity) != Verdict::Owned {
            return Err(refuse(
                "ownership_conflict",
                format!(
                    "PID {pid} now runs a different process ({}); it is not ours.",
                    identity.image_name
                ),
            ));
        }
        let now = SystemTime::now();
        let mut inner = self.lock();
        let serial = inner.next_serial();
        let entry = RunEntry {
            run_id: record.run_id.clone(),
            session_id: record.session_id.clone(),
            pid: Some(pid),
            image_name: Some(identity.image_name.clone()),
            run_epoch: record.run_epoch,
            state: RunState::Crashed,
            started_at: now,
            updated_at: now,
            blocked_reason: None,
            interrupted: was_active,
            interruption_reason: was_active.then(|| "owner_lost".to_owned()),
            ports: Arc::new(NoopPorts),
            exited: false,
            token: 0,
            serial,
            holds: 0,
            exit_signal: Arc::new(AtomicU8::new(EXIT_PENDING)),
        };
        let reference = OwnedProcessRef {
            pid,
            image_name: identity.image_name,
            spawned_at: now,
            start_time_ms: Some(recorded),
            process_group_id: identity.process_group_id,
        };
        inner
            .runs
            .retain(|existing| existing.run_id != record.run_id);
        inner.runs.push(entry);
        if let Some(previous) = inner.tracked.insert(
            pid,
            Tracked {
                reference,
                containment: None,
            },
        ) {
            previous.release();
        }
        Ok(true)
    }

    /// Bounded, ordered shutdown of every run: bridge first, then the PTY,
    /// then a forced owned-tree kill for whatever survived the grace
    /// (`shutdown_grace`, or the configured one). Idempotent: later calls get
    /// the first report. Refused runs are reported and left running.
    pub async fn dispose(&self, shutdown_grace: Option<Duration>) -> ShutdownReport {
        loop {
            {
                let mut inner = self.lock();
                if let DisposeState::Done(report) = &inner.dispose {
                    return report.clone();
                }
                if matches!(inner.dispose, DisposeState::Idle) {
                    inner.dispose = DisposeState::Running;
                    break;
                }
            }
            tokio::time::sleep(POLL_INTERVAL).await;
        }
        let mut guard = DisposeGuard {
            inner: &self.inner,
            finished: false,
        };
        let report = self
            .run_shutdown(shutdown_grace.unwrap_or(self.shutdown_grace))
            .await;
        self.lock().dispose = DisposeState::Done(report.clone());
        guard.finished = true;
        report
    }

    /// A follower owns no processes: release every handle, signal nothing.
    /// Also turns an owner into a follower (jobs are disarmed, trees survive).
    pub fn detach_follower(&self) -> ShutdownReport {
        let mut inner = self.lock();
        inner.role = Role::Follower;
        let skipped: Vec<_> = inner
            .runs
            .iter()
            .map(|entry| entry.run_id.clone())
            .collect();
        let handles_released = inner.clear_all_tracking();
        ShutdownReport {
            role: Role::Follower,
            runs_inspected: skipped.len(),
            terminated: Vec::new(),
            blocked: Vec::new(),
            skipped,
            handles_released,
        }
    }

    /// Everything this supervisor holds.
    #[must_use]
    pub fn resources(&self) -> Resources {
        let inner = self.lock();
        Resources {
            tracked_processes: inner.tracked.len(),
            runs: inner.runs.len(),
            exit_waiters: self.exit_waiters.load(Ordering::SeqCst),
            contained_trees: inner
                .tracked
                .values()
                .filter(|tracked| tracked.containment.is_some())
                .count(),
        }
    }

    async fn run_shutdown(&self, grace: Duration) -> ShutdownReport {
        if self.lock().role == Role::Follower {
            return self.detach_follower();
        }
        let mut report = ShutdownReport {
            role: Role::Owner,
            runs_inspected: 0,
            terminated: Vec::new(),
            blocked: Vec::new(),
            skipped: Vec::new(),
            handles_released: 0,
        };
        let runs: Vec<_> = self
            .lock()
            .runs
            .iter()
            .map(|entry| (entry.run_id.clone(), entry.serial))
            .collect();
        for (run_id, serial) in runs {
            // Exited before its turn (also while an earlier run shut down).
            match self.hold_live(&run_id, serial) {
                Some(hold) => self.shut_down_run(&hold, grace, &mut report).await,
                None => report.skipped.push(run_id),
            }
        }
        let mut inner = self.lock();
        report.runs_inspected = inner.runs.len();
        report.handles_released = inner.clear_all_tracking();
        report
    }

    /// A hold on a run that is still supervised and has not exited.
    fn hold_live(&self, run_id: &str, serial: u64) -> Option<Hold<'_>> {
        let mut inner = self.lock();
        let entry = inner
            .runs
            .iter_mut()
            .find(|entry| entry.serial == serial && !entry.exited)?;
        entry.holds += 1;
        Some(Hold {
            inner: &self.inner,
            run_id: run_id.to_owned(),
            serial,
        })
    }

    async fn shut_down_run(&self, hold: &Hold<'_>, grace: Duration, report: &mut ShutdownReport) {
        let run_id = hold.run_id.as_str();
        let refusal = |code: &'static str, message: String| Refusal {
            run_id: run_id.to_owned(),
            code,
            message,
        };
        // Ownership is proven BEFORE anything is shut down or closed.
        if let Some(code) = self.refusal_for(hold).await {
            let message = if code == "ownership_conflict" {
                "PID is live but runs a different process; left untouched."
            } else {
                "Ownership could not be proven; left untouched."
            };
            report.blocked.push(refusal(code, message.to_owned()));
            self.refuse_run(hold, code, "shutdown");
            return;
        }
        let Ok((ports, epoch)) =
            self.update_held(hold, |entry| (entry.ports.clone(), entry.run_epoch))
        else {
            return;
        };
        // Bridge first: a cooperative shutdown flushes the session, which a
        // forced kill cannot. A bridge that fails counts as finished.
        if tokio::time::timeout(grace, ports.shutdown_bridge(epoch))
            .await
            .is_err()
        {
            report.blocked.push(refusal(
                "shutdown_timeout",
                format!(
                    "The bridge did not shut down within {}ms; falling back to a forced owned-tree kill.",
                    grace.as_millis()
                ),
            ));
        }
        if let Err(err) = ports.close_pty(epoch).await {
            report
                .blocked
                .push(refusal("pty_close_failed", err.to_string()));
        }
        let outcome = self.terminate_run_process(hold).await;
        if matches!(outcome, Verdict::Terminated | Verdict::Gone) {
            report.terminated.push(run_id.to_owned());
            self.lock()
                .release_run(hold.serial, RunState::Stopped, "shutdown", false);
            return;
        }
        let code = refusal_code(outcome);
        report.blocked.push(refusal(
            code,
            "The PID changed identity during shutdown; left untouched.".to_owned(),
        ));
        self.refuse_run(hold, code, "shutdown");
    }
}

/// The lineage read of a run registered by
/// [`ProcessSupervisor::register_run_deferred`]. Dropping it unrun ends the
/// wait of the checks on that PID, which then judge the record as it was
/// given (no start time: `Unproven`, the safe direction).
pub struct PendingCapture {
    supervisor: Arc<ProcessSupervisor>,
    pid: u32,
    image_name: String,
    start_time_ms: Option<u64>,
    spawned_at: SystemTime,
    id: u64,
}

impl fmt::Debug for PendingCapture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PendingCapture")
            .field("pid", &self.pid)
            .finish_non_exhaustive()
    }
}

impl PendingCapture {
    /// Reads the lineage (an OS probe; a `ps` spawn on macOS, so not on an
    /// async worker) and records it, unless the PID was released or tracked
    /// again meanwhile. Returns what was read; a start time given at
    /// registration is kept over the fresh one.
    #[must_use]
    pub fn capture(self) -> OwnedProcessRef {
        let supervisor = &self.supervisor;
        let (reference, containment) = supervisor.observe(
            self.pid,
            &self.image_name,
            self.start_time_ms,
            self.spawned_at,
        );
        let mut inner = supervisor.lock();
        if inner.captures.get(&self.pid) == Some(&self.id) {
            inner.insert_tracked(reference.clone(), containment);
        } else if let Some(job) = containment {
            release_containment(job);
        }
        reference
    }
}

impl Drop for PendingCapture {
    fn drop(&mut self) {
        let mut inner = self.supervisor.lock();
        if inner.captures.get(&self.pid) == Some(&self.id) {
            inner.captures.remove(&self.pid);
        }
    }
}
