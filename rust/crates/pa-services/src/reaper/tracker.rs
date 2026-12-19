//! The reaper's state and one check (`BrowserReaperService` in
//! `browserReaper.ts`): which browsers it tracks, their zero-page runs, the
//! pending reaps and the counters the status shows.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, SecondsFormat};
use pa_rpc::{Hub, Replica, RpcError};
use serde_json::{Value, json};

use super::parse::{
    Candidate, DAEMON_NAME, DaemonInfo, LOOPBACK_HOST, count_page_targets, devtools_port,
    is_stop_timed_out, omp_dir_argument, parse_daemon_info, parse_headless_browsers, parse_json,
    round_mb,
};
use super::probes::{HostProbes, Probes};
use crate::usage::runner::{OmpCommand, RunResult, command_from_reply};

/// `BROWSER_REAPER_GRACE_MS`: zero pages this long before a periodic check stops a browser.
const GRACE_MS: i64 = 10 * 60_000;
/// `BROWSER_REAPER_MAX_STOP_ATTEMPTS`.
const MAX_STOP_ATTEMPTS: u32 = 2;
/// `BROWSER_REAPER_STOP_TIMEOUT_SECONDS`.
const STOP_TIMEOUT_SECONDS: &str = "5";
const STATUS_NOTIFICATION: &str = "reaper.status";
/// The reaper's log lines, `{level: "log" | "warn", message}`: Node writes them to the
/// board log, which the host's own stderr never reaches.
const LOG_NOTIFICATION: &str = "reaper.log";

/// Epoch ms now; tests inject their own.
pub(super) type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// How a check ended: `Detached` when no Node could be asked for the command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ended {
    Ran,
    Detached,
}

/// The current reap of one browser: its first measurements and the stops sent.
#[derive(Debug, Clone, Copy)]
struct Pending {
    rss_bytes: f64,
    uptime_ms: f64,
    attempts: u32,
}

#[derive(Debug, Clone)]
struct Tracked {
    id: String,
    pid: i64,
    project_dir: String,
    started_at: f64,
    pages: usize,
    /// When this browser first had zero pages in the current run of checks.
    zero_since: Option<i64>,
    pending: Option<Pending>,
}

#[derive(Debug, Default)]
struct State {
    tracked: HashMap<String, Tracked>,
    /// Ids of the browsers the status shows, in listing order.
    visible: Vec<String>,
    reaped_count: u64,
    freed_bytes: f64,
}

/// One reaper's tracking, checks and status.
pub(super) struct Tracker {
    hub: Hub,
    replica: Replica,
    probes: Arc<dyn Probes>,
    clock: Clock,
    enabled: AtomicBool,
    /// Checks run one at a time: held across omp runs, never across the reverse call.
    state: tokio::sync::Mutex<State>,
    warned: Mutex<HashSet<String>>,
    /// The last status published, re-sent with the new switch by `start`.
    shown: Mutex<Value>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Tracker {
    /// The tracker of this machine, on the wall clock.
    pub(super) fn new(hub: Hub, replica: Replica, powershell: PathBuf) -> Self {
        let probes = Arc::new(HostProbes {
            hub: hub.clone(),
            powershell,
        });
        Self::with_probes(hub, replica, probes, Arc::new(now_ms))
    }

    /// A tracker on `probes` and `clock`, publishing through `hub`.
    pub(super) fn with_probes(
        hub: Hub,
        replica: Replica,
        probes: Arc<dyn Probes>,
        clock: Clock,
    ) -> Self {
        Self {
            hub,
            replica,
            probes,
            clock,
            enabled: AtomicBool::new(false),
            state: tokio::sync::Mutex::new(State::default()),
            warned: Mutex::new(HashSet::new()),
            shown: Mutex::new(Self::initial_status()),
        }
    }

    /// The status before any check.
    pub(super) fn initial_status() -> Value {
        json!({
            "type": "browserReaperStatus",
            "enabled": false,
            "browsers": [],
            "reapedCount": 0,
            "freedMb": 0,
        })
    }

    pub(super) fn replica_snapshot(&self) -> Value {
        self.replica.snapshot()
    }

    /// Sets the off switch and publishes the status, as Node's `start` does.
    pub(super) fn set_enabled(&self, enabled: bool) {
        let mut shown = locked(&self.shown);
        self.enabled.store(enabled, Ordering::SeqCst);
        let status = shown.clone();
        self.publish_locked(&mut shown, status);
    }

    /// One check; `manual` ("Dọn ngay") stops every zero-page browser without the grace.
    pub(super) async fn check(&self, manual: bool) -> Ended {
        if !self.enabled.load(Ordering::SeqCst) {
            return Ended::Ran;
        }
        let command = match self.resolve_command().await {
            Ok(command) => command,
            Err(ended) => return ended,
        };
        let mut state = self.state.lock().await;
        if !self.enabled.load(Ordering::SeqCst) {
            return Ended::Ran;
        }
        let Some(listed) = self.list(&command).await else {
            return Ended::Ran;
        };
        let now = (self.clock)();
        self.settle_gone(&mut state, &listed);
        let visible = self.probe(&mut state, &listed, now).await;
        for id in &visible {
            let Some(tracked) = state.tracked.get(id) else {
                continue;
            };
            let due = manual
                || tracked
                    .zero_since
                    .is_some_and(|since| now - since >= GRACE_MS);
            if tracked.pages == 0 && due {
                self.reap(&mut state, id, &command).await;
            }
        }
        // A browser forgotten during its reap (its daemon was replaced) leaves the status now.
        state.visible = visible
            .into_iter()
            .filter(|id| state.tracked.contains_key(id))
            .collect();
        let status = self.status(&state);
        self.publish(&status);
        Ended::Ran
    }

    /// Node's command for this check. No Node, or a Node that detached, ends the check
    /// quietly; any other failure skips it with a warning (§5.8.7).
    async fn resolve_command(&self) -> Result<OmpCommand, Ended> {
        let reply = self.probes.command().await;
        let reason = match reply {
            Ok(reply) => match command_from_reply(&reply) {
                Ok(command) if !command.file.trim().is_empty() => return Ok(command),
                Ok(_) => "the OMP command has no executable".to_owned(),
                Err(reason) => reason,
            },
            Err(RpcError::NotConnected | RpcError::Disconnected | RpcError::MethodNotFound(_)) => {
                return Err(Ended::Detached);
            }
            Err(RpcError::Service { message, .. }) => message,
            Err(other) => other.to_string(),
        };
        self.warn_once(
            "list",
            &format!("Browser reaper skipped this check: {reason}"),
        );
        Err(Ended::Ran)
    }

    /// The listing, or `None` when it could not be read (the whole check is skipped).
    async fn list(&self, command: &OmpCommand) -> Option<Vec<Candidate>> {
        let argv = ["ps", "--all", "--json"].map(str::to_owned);
        let outcome = self.probes.omp(command, &argv, None).await;
        match listing(&outcome) {
            Ok(browsers) => {
                locked(&self.warned).remove("list");
                Some(browsers)
            }
            Err(reason) => {
                self.warn_once(
                    "list",
                    &format!("Browser reaper skipped this check: {reason}"),
                );
                None
            }
        }
    }

    /// A tracked browser the listing no longer shows as the same daemon is settled; a
    /// pending reap of it worked and counts now.
    fn settle_gone(&self, state: &mut State, listed: &[Candidate]) {
        let current: HashMap<&str, i64> = listed
            .iter()
            .map(|browser| (browser.id.as_str(), browser.pid))
            .collect();
        let gone: Vec<String> = state
            .tracked
            .values()
            .filter(|tracked| current.get(tracked.id.as_str()) != Some(&tracked.pid))
            .map(|tracked| tracked.id.clone())
            .collect();
        for id in gone {
            let Some(tracked) = state.tracked.remove(&id) else {
                continue;
            };
            let Some(pending) = tracked.pending else {
                continue;
            };
            state.reaped_count += 1;
            state.freed_bytes += pending.rss_bytes;
            self.log(&format!(
                "Stopped idle omp headless browser for {}: up {} min, freed about {} MB.",
                tracked.project_dir,
                (pending.uptime_ms / 60_000.0).round(),
                round_mb(pending.rss_bytes)
            ));
        }
    }

    /// Counts pages on each browser; one that cannot be counted breaks its zero-page run.
    async fn probe(&self, state: &mut State, listed: &[Candidate], now: i64) -> Vec<String> {
        let mut visible = Vec::new();
        for browser in listed {
            let pages = self
                .count_pages(&browser.id, &browser.project_dir, &browser.ready_match)
                .await;
            let Some(pages) = pages else {
                break_run(state, &browser.id);
                continue;
            };
            let tracked = state
                .tracked
                .entry(browser.id.clone())
                .or_insert_with(|| Tracked {
                    id: browser.id.clone(),
                    pid: browser.pid,
                    project_dir: browser.project_dir.clone(),
                    started_at: browser.started_at,
                    pages: 0,
                    zero_since: None,
                    pending: None,
                });
            tracked.pages = pages;
            if pages > 0 {
                tracked.zero_since = None;
                tracked.pending = None;
            } else {
                tracked.zero_since.get_or_insert(now);
            }
            visible.push(browser.id.clone());
        }
        visible
    }

    /// Pages open on a browser's loopback `DevTools` endpoint; `None` when they cannot be counted.
    async fn count_pages(&self, id: &str, project_dir: &str, ready_match: &str) -> Option<usize> {
        let Some(port) = devtools_port(ready_match) else {
            self.warn_once(
                &format!("endpoint:{id}"),
                &format!(
                    "Browser reaper refused {project_dir}: its DevTools endpoint is not {LOOPBACK_HOST}."
                ),
            );
            return None;
        };
        let counted = self
            .probes
            .page_list(port)
            .await
            .and_then(|body| count_page_targets(&body));
        match counted {
            Ok(pages) => {
                locked(&self.warned).remove("devtools");
                Some(pages)
            }
            Err(reason) => {
                self.warn_once(
                    "devtools",
                    &format!("Browser reaper could not count pages for {project_dir}: {reason}"),
                );
                None
            }
        }
    }

    /// One stop of a due browser: the first measures the tree; after
    /// `MAX_STOP_ATTEMPTS` the reap is abandoned and the grace period starts over.
    async fn reap(&self, state: &mut State, id: &str, command: &OmpCommand) {
        let Some(tracked) = state.tracked.get(id).cloned() else {
            return;
        };
        if tracked.pending.is_none() {
            let rss_bytes = self.probes.tree_memory(tracked.pid, &command.cwd).await;
            #[expect(clippy::cast_precision_loss, reason = "epoch ms are far below 2^53")]
            let uptime_ms = ((self.clock)() as f64 - tracked.started_at).max(0.0);
            if let Some(entry) = state.tracked.get_mut(id) {
                entry.pending = Some(Pending {
                    rss_bytes,
                    uptime_ms,
                    attempts: 0,
                });
            }
        }
        let Some(entry) = state.tracked.get_mut(id) else {
            return;
        };
        let Some(pending) = entry.pending.as_mut() else {
            return;
        };
        if pending.attempts >= MAX_STOP_ATTEMPTS {
            self.warn(&format!(
                "Browser reaper could not stop {} after {} attempts; its grace period starts again.",
                entry.project_dir, pending.attempts
            ));
            entry.pending = None;
            entry.zero_since = Some((self.clock)());
            return;
        }
        pending.attempts += 1;
        self.stop_daemon(state, id, command).await;
    }

    /// One `omp ps stop`, and one more when omp reports a timeout; each preceded by a
    /// fresh re-read of the daemon, so a page or a replaced daemon ends the reap first.
    async fn stop_daemon(&self, state: &mut State, id: &str, command: &OmpCommand) {
        let Some(project_dir) = state.tracked.get(id).map(|t| t.project_dir.clone()) else {
            return;
        };
        let dir = omp_dir_argument(&project_dir);
        let argv = [
            "ps",
            "stop",
            DAEMON_NAME,
            "--dir",
            &dir,
            "--timeout",
            STOP_TIMEOUT_SECONDS,
        ]
        .map(str::to_owned);
        if !self.still_idle(state, id, command).await {
            return;
        }
        let mut outcome = self.probes.omp(command, &argv, Some(&dir)).await;
        if stopped(&outcome) {
            return;
        }
        if timed_out(&outcome) {
            // omp reports a timeout when the daemon is already on its way down. One more
            // request settles it; the next listing confirms whether the daemon is gone.
            if !self.still_idle(state, id, command).await {
                return;
            }
            outcome = self.probes.omp(command, &argv, Some(&dir)).await;
            if stopped(&outcome) {
                return;
            }
        }
        let code = outcome
            .exit_code
            .map_or_else(|| "none".to_owned(), |code| code.to_string());
        self.warn_once(
            "stop",
            &format!(
                "omp did not confirm the stop of {project_dir} (exit {code}); the next listing decides."
            ),
        );
    }

    /// The last look before a stop: still the tracked daemon, ready, zero pages.
    async fn still_idle(&self, state: &mut State, id: &str, command: &OmpCommand) -> bool {
        let Some(tracked) = state.tracked.get(id).cloned() else {
            return false;
        };
        let Some(current) = self.read_daemon(command, &tracked.project_dir).await else {
            return false;
        };
        if is_replaced(&current, &tracked) {
            state.tracked.remove(id);
            return false;
        }
        if current.state != "ready" {
            return false;
        }
        let pages = self
            .count_pages(&tracked.id, &tracked.project_dir, &current.ready_match)
            .await;
        let Some(pages) = pages else {
            return false;
        };
        if let Some(entry) = state.tracked.get_mut(id) {
            entry.pages = pages;
        }
        if pages > 0 {
            break_run(state, id);
            return false;
        }
        true
    }

    /// The daemon `omp ps info` describes now, or `None` when omp cannot say. A gone
    /// daemon is ordinary once a stop worked, so a non-zero exit is not warned about.
    async fn read_daemon(&self, command: &OmpCommand, project_dir: &str) -> Option<DaemonInfo> {
        let dir = omp_dir_argument(project_dir);
        let argv = ["ps", "info", DAEMON_NAME, "--dir", &dir, "--json"].map(str::to_owned);
        let outcome = self.probes.omp(command, &argv, Some(&dir)).await;
        if outcome.timed_out || outcome.exit_code != Some(0) {
            return None;
        }
        match parse_json(&outcome.stdout).and_then(|value| parse_daemon_info(&value)) {
            Ok(daemon) => {
                locked(&self.warned).remove("guard");
                Some(daemon)
            }
            Err(reason) => {
                self.warn_once(
                    "guard",
                    &format!(
                        "Browser reaper could not re-read {project_dir} before a stop: {reason}"
                    ),
                );
                None
            }
        }
    }

    fn status(&self, state: &State) -> Value {
        let browsers: Vec<Value> = state
            .visible
            .iter()
            .filter_map(|id| state.tracked.get(id))
            .map(|tracked| {
                json!({
                    "projectDir": tracked.project_dir,
                    "pages": tracked.pages,
                    "idleSince": tracked.zero_since.and_then(iso_from_ms),
                    "startedAtMs": tracked.started_at,
                })
            })
            .collect();
        json!({
            "type": "browserReaperStatus",
            "enabled": self.enabled.load(Ordering::SeqCst),
            "browsers": browsers,
            "reapedCount": state.reaped_count,
            "freedMb": round_mb(state.freed_bytes),
        })
    }

    fn publish(&self, status: &Value) {
        let mut shown = locked(&self.shown);
        self.publish_locked(&mut shown, status.clone());
    }

    /// Runs under the `shown` lock, so a switch and a check never publish out of
    /// order, and reads the switch there, so a status computed before a switch-off
    /// still goes out as off. The replica first, then the event, so Node's listeners
    /// read the new state.
    fn publish_locked(&self, shown: &mut Value, mut status: Value) {
        status["enabled"] = self.enabled.load(Ordering::SeqCst).into();
        self.replica.publish(json!({ "status": status }));
        self.hub.notify(STATUS_NOTIFICATION, &status);
        *shown = status;
    }

    fn warn_once(&self, key: &str, message: &str) {
        if locked(&self.warned).insert(key.to_owned()) {
            self.warn(message);
        }
    }

    fn log(&self, message: &str) {
        self.hub.notify(
            LOG_NOTIFICATION,
            &json!({ "level": "log", "message": message }),
        );
    }

    fn warn(&self, message: &str) {
        self.hub.notify(
            LOG_NOTIFICATION,
            &json!({ "level": "warn", "message": message }),
        );
    }
}

/// The listing's browsers, or why it could not be read.
fn listing(outcome: &RunResult) -> Result<Vec<Candidate>, String> {
    if outcome.timed_out {
        return Err("omp ps --all --json timed out".to_owned());
    }
    if outcome.exit_code != Some(0) {
        let code = outcome
            .exit_code
            .map_or_else(|| "no exit code".to_owned(), |code| code.to_string());
        return Err(format!("omp ps --all --json exited with {code}"));
    }
    parse_headless_browsers(&parse_json(&outcome.stdout)?)
}

fn is_replaced(current: &DaemonInfo, tracked: &Tracked) -> bool {
    #[expect(clippy::cast_precision_loss, reason = "a pid is far below 2^53")]
    let pid = tracked.pid as f64;
    #[expect(
        clippy::float_cmp,
        reason = "both are the same JSON numbers omp printed"
    )]
    let moved = current.id != tracked.id
        || current.started_at != tracked.started_at
        || (current.state == "ready" && current.pid != Some(pid));
    moved
}

fn break_run(state: &mut State, id: &str) {
    if let Some(tracked) = state.tracked.get_mut(id) {
        tracked.zero_since = None;
        tracked.pending = None;
    }
}

fn timed_out(outcome: &RunResult) -> bool {
    is_stop_timed_out(&outcome.stdout, &outcome.stderr, outcome.timed_out)
}

fn stopped(outcome: &RunResult) -> bool {
    outcome.exit_code == Some(0) && !timed_out(outcome)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

fn iso_from_ms(ms: i64) -> Option<String> {
    DateTime::from_timestamp_millis(ms).map(|at| at.to_rfc3339_opts(SecondsFormat::Millis, true))
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Arc;
    use std::sync::atomic::AtomicI64;

    use pa_rpc::Hub;

    use super::*;
    use crate::reaper::probes::{Pending, Probes};

    const T0: i64 = 1_790_914_741_315;
    const PROJECT: &str = "/work/project";
    const PORT: u16 = 9_222;

    /// A machine with one idle browser: omp answers from a script, the clock is the test's.
    #[derive(Default)]
    struct Script {
        calls: Mutex<Vec<String>>,
        /// Answers to `ps stop`, in order; a stop that works once they run out.
        stops: Mutex<VecDeque<RunResult>>,
    }

    fn answered(stdout: &str, exit_code: i64) -> RunResult {
        RunResult {
            stdout: stdout.to_owned(),
            stderr: String::new(),
            exit_code: Some(exit_code),
            timed_out: false,
        }
    }

    fn daemon() -> Value {
        json!({
            "name": DAEMON_NAME,
            "state": "ready",
            "persist": false,
            "detached": false,
            "id": "browser-1",
            "pid": 4_000_004,
            "startedAt": T0 - 60_000,
            "readyMatch": format!("DevTools listening on ws://{LOOPBACK_HOST}:{PORT}/devtools/browser/x"),
        })
    }

    impl Probes for Script {
        fn command(&self) -> Pending<'_, Result<Value, RpcError>> {
            Box::pin(async { Ok(json!({ "file": "omp", "args": [], "cwd": PROJECT })) })
        }

        fn omp<'a>(
            &'a self,
            _command: &'a OmpCommand,
            argv: &'a [String],
            _cwd: Option<&'a str>,
        ) -> Pending<'a, RunResult> {
            Box::pin(async move {
                locked(&self.calls).push(argv.join(" "));
                match argv.get(1).map(String::as_str) {
                    Some("--all") => {
                        let listing = json!([{ "kind": "project", "projectDir": PROJECT, "daemons": [daemon()] }]);
                        answered(&listing.to_string(), 0)
                    }
                    Some("info") => answered(&daemon().to_string(), 0),
                    _ => locked(&self.stops)
                        .pop_front()
                        .unwrap_or_else(|| answered("", 0)),
                }
            })
        }

        fn page_list(&self, _port: u16) -> Pending<'_, Result<Value, String>> {
            Box::pin(async { Ok(json!([])) })
        }

        fn tree_memory<'a>(&'a self, _pid: i64, _cwd: &'a str) -> Pending<'a, f64> {
            Box::pin(async { 50.0 * 1024.0 * 1024.0 })
        }
    }

    struct World {
        tracker: Tracker,
        script: Arc<Script>,
        now: Arc<AtomicI64>,
    }

    impl World {
        fn new(stops: Vec<RunResult>) -> Self {
            let hub = Hub::default();
            let replica = Replica::new(&hub, "reaper", json!({}));
            let script = Arc::new(Script {
                stops: Mutex::new(stops.into()),
                ..Script::default()
            });
            let now = Arc::new(AtomicI64::new(T0));
            let clock: Clock = {
                let now = Arc::clone(&now);
                Arc::new(move || now.load(Ordering::SeqCst))
            };
            let probes: Arc<dyn Probes> = script.clone();
            let tracker = Tracker::with_probes(hub, replica, probes, clock);
            tracker.set_enabled(true);
            Self {
                tracker,
                script,
                now,
            }
        }

        /// A periodic check at `T0 + offset` ms.
        async fn check_at(&self, offset: i64) {
            self.now.store(T0 + offset, Ordering::SeqCst);
            self.tracker.check(false).await;
        }

        fn stops(&self) -> usize {
            locked(&self.script.calls)
                .iter()
                .filter(|call| call.starts_with("ps stop"))
                .count()
        }

        fn calls(&self) -> Vec<String> {
            locked(&self.script.calls)
                .iter()
                .map(|call| call.split(' ').take(2).collect::<Vec<_>>().join(" "))
                .collect()
        }
    }

    #[tokio::test]
    async fn an_idle_browser_should_be_kept_until_its_grace_period_ends() {
        let world = World::new(Vec::new());
        world.check_at(0).await;
        world.check_at(GRACE_MS - 1).await;
        assert_eq!(world.stops(), 0);
    }

    #[tokio::test]
    async fn an_idle_browser_should_be_stopped_when_its_grace_period_ends() {
        let world = World::new(Vec::new());
        world.check_at(0).await;
        world.check_at(GRACE_MS).await;
        assert_eq!(world.stops(), 1);
    }

    #[tokio::test]
    async fn a_reap_should_give_up_after_the_second_stop() {
        let world = World::new(vec![answered("", 1), answered("", 1)]);
        world.check_at(0).await;
        world.check_at(GRACE_MS).await;
        world.check_at(GRACE_MS + 1).await;
        world.check_at(GRACE_MS + 2).await;
        assert_eq!(world.stops(), MAX_STOP_ATTEMPTS as usize);
    }

    #[tokio::test]
    async fn a_reap_given_up_should_start_the_grace_period_again() {
        let world = World::new(vec![answered("", 1), answered("", 1)]);
        world.check_at(0).await;
        world.check_at(GRACE_MS).await;
        world.check_at(GRACE_MS + 1).await;
        world.check_at(GRACE_MS + 2).await;
        world.check_at(2 * GRACE_MS + 1).await;
        let status = world.tracker.replica_snapshot();
        assert_eq!(
            (
                world.stops(),
                status["state"]["status"]["browsers"][0]["idleSince"].clone()
            ),
            (2, json!(iso_from_ms(T0 + GRACE_MS + 2)))
        );
    }

    #[tokio::test]
    async fn a_timed_out_stop_should_re_read_the_daemon_and_stop_once_more() {
        let world = World::new(vec![answered("Stop timed out after 5s", 1)]);
        world.tracker.check(true).await;
        assert_eq!(
            world.calls(),
            ["ps --all", "ps info", "ps stop", "ps info", "ps stop"]
        );
    }
    fn counted(reaped: u64) -> Value {
        json!({
            "type": "browserReaperStatus",
            "enabled": true,
            "browsers": [],
            "reapedCount": reaped,
            "freedMb": 0,
        })
    }

    #[test]
    fn a_status_computed_before_switching_off_should_publish_as_off() {
        let world = World::new(Vec::new());
        let computed_while_on = counted(1);
        world.tracker.set_enabled(false);
        world.tracker.publish(&computed_while_on);
        assert_eq!(
            world.tracker.replica_snapshot()["state"]["status"]["enabled"],
            false
        );
    }

    #[test]
    fn switching_should_never_publish_an_older_status_over_a_newer_one() {
        const ROUNDS: u64 = 20_000;
        let tracker = Arc::new(World::new(Vec::new()).tracker);
        let checks = {
            let tracker = Arc::clone(&tracker);
            std::thread::spawn(move || {
                for reaped in 1..=ROUNDS {
                    tracker.publish(&counted(reaped));
                }
            })
        };
        let switches = {
            let tracker = Arc::clone(&tracker);
            std::thread::spawn(move || {
                for round in 0..ROUNDS {
                    tracker.set_enabled(round % 2 == 0);
                }
            })
        };
        let mut seen = 0;
        let mut went_back = 0;
        while !checks.is_finished() || !switches.is_finished() {
            let reaped = tracker.replica_snapshot()["state"]["status"]["reapedCount"]
                .as_u64()
                .unwrap_or(0);
            if reaped < seen {
                went_back += 1;
            }
            seen = seen.max(reaped);
        }
        checks.join().expect("the checks end");
        switches.join().expect("the switches end");
        assert_eq!(went_back, 0);
    }
}
