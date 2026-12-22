//! The herdr link (port of `HerdrLinkImpl` in `herdrLink.ts`): the roster with
//! its reconnects, refreshes and sleep poll, screen watches, and the pane
//! commands. Node mirrors the roster as the `snapshot` replica and receives
//! `herdr.agents`/`herdr.screen` notifications.
//!
//! State sits behind one mutex that is never held across an await (nor across
//! the reverse `workspaceFor` call). Timers carry an id so a callback that lost
//! a race with its own cancel does nothing, as a cancelled Node timer would.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use chrono::{SecondsFormat, Utc};
use pa_protocol::messages::{HerdrAgent, HerdrAgentsMessage};
use pa_rpc::{Hub, Replica};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::task::{AbortHandle, JoinSet};

use super::error::{Code, HerdrError, NO_NEW_PANE_MESSAGE, NOT_CONNECTED_MESSAGE, TIMEOUT_MESSAGE};
use super::info::{
    AgentInfoFacts, NOTE_NO_SESSION_PATH, NOTE_NO_TRANSCRIPT, NOTE_NOT_OMP, NOTE_TRANSCRIPT_SLOW,
    TranscriptRead, compose_agent_info,
};
use super::json::{field, non_empty_field, str_field};
use super::roster::{
    GitCheckout, decorate_agent, decorate_sleeping, find_listed_agent, foreground_process_cwd,
    new_pane_id, parse_agent_list, parse_pane_list, parse_workspace_labels, read_git_checkout,
    read_text,
};
use super::schedule::{Cancel, Scheduler, wait};
use super::sleep::{ClosedSleepWake, SleepJudgement, SleepRegistry, SleepingSession};
use super::transcript::read_omp_transcript;
use super::wire::{self, StreamHandler};
use super::{NAME, validate};

/// Protocol generation this board speaks; herdr reports it in `ping`.
const HERDR_PROTOCOL_VERSION: f64 = 22.0;
const HERDR_DEFAULT_READ_LINES: u64 = 200;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const READ_TIMEOUT: Duration = Duration::from_secs(15);
const PROMPT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long herdr may take to bring a new interactive agent to its prompt.
const AGENT_START_TIMEOUT_MS: u64 = 60_000;
/// How long a prompt waits for an agent herdr just started or woke to accept it.
const PROMPT_READY_WAIT_MS: u64 = 90_000;
const PROMPT_READY_RETRY: Duration = Duration::from_millis(2_000);
const OMP_TRANSCRIPT_TIMEOUT: Duration = Duration::from_secs(5);
/// A checkout lookup, even a negative one, is reused this long.
const GIT_CACHE_TTL: Duration = Duration::from_secs(30);
/// Coalesces bursts of pane events into one `agent.list`.
const REFRESH_DELAY: Duration = Duration::from_millis(150);
const RECONNECT_BASE_MS: u64 = 1_000;
const RECONNECT_MAX_MS: u64 = 30_000;
/// Re-reads the roster this often, since a sleep writes the registry without any herdr event.
const SLEEP_POLL: Duration = Duration::from_secs(10);
/// A pane whose wake was sent refuses another wake this long.
const WAKE_PENDING: Duration = Duration::from_secs(20);
/// A screen watch stays open this long after its most recent renewal.
const SCREEN_WATCH: Duration = Duration::from_secs(30);
/// Event-driven reads of one watched pane are spaced at least this far apart.
const SCREEN_THROTTLE: Duration = Duration::from_millis(120);
const MAX_SCREEN_WATCHES: usize = 4;
/// Longest wait for Node's answer to `workspaceFor`; a failure reads as no folder (§5.8.7).
const WORKSPACE_FOR_TIMEOUT: Duration = Duration::from_secs(5);
const MEMBERSHIP_EVENTS: [&str; 5] = [
    "pane.created",
    "pane.closed",
    "pane.exited",
    "pane.agent_detected",
    "pane.focused",
];
const WAKE_PENDING_MESSAGE: &str = "Đang đánh thức phiên này, hãy chờ omp chạy lại.";
const WAKE_NOT_FOUND_MESSAGE: &str = "Phiên này không còn ngủ đông. Hãy làm mới bảng.";

/// Where the link reaches herdr and the files it uses.
pub(crate) struct LinkOptions {
    pub(crate) endpoint: String,
    pub(crate) scheduler: Arc<dyn Scheduler>,
    pub(crate) git: Vec<String>,
    pub(crate) sleep_registry_file: std::path::PathBuf,
    pub(crate) wake_stub_file: String,
}

/// A scheduled callback the state still waits for.
struct Timer {
    id: u64,
    cancel: Cancel,
}

fn disarm(slot: &mut Option<Timer>) {
    if let Some(timer) = slot.take() {
        timer.cancel.cancel();
    }
}

/// An open subscription stream; its id tells its callbacks apart from a replaced one.
struct Stream {
    id: u64,
    abort: AbortHandle,
}

/// One screen watch (`ScreenWatch`).
struct Watch {
    id: u64,
    pane_id: String,
    expiry: Option<Timer>,
    throttle: Option<Timer>,
    /// Revision of the latest `pane.updated` seen for this pane.
    revision: Option<f64>,
    /// An update arrived while the throttle window was open.
    dirty: bool,
    /// Reads sent, numbered in send order.
    reads: u64,
    /// Number of the last read whose text was accepted.
    shown: u64,
    digest: Option<Vec<u8>>,
}

/// The roster as last read, before labels, checkouts and folders are added.
#[derive(Clone, Default)]
struct Roster {
    agents: Vec<HerdrAgent>,
    labels: HashMap<String, String>,
    sleeping: Vec<SleepingSession>,
    /// Open folder per cwd, for the cwds inside one.
    folders: HashMap<String, String>,
}

struct State {
    message: HerdrAgentsMessage,
    running: bool,
    /// Bumped whenever pending work must be dropped (stop, failure).
    generation: u64,
    reconnect_attempts: u32,
    reconnect: Option<Timer>,
    refresh: Option<Timer>,
    sleep_poll: Option<Timer>,
    events: Option<Stream>,
    events_key: Option<String>,
    roster: Roster,
    /// Checkout lookups by cwd; `None` marks a cwd outside any checkout.
    checkouts: HashMap<String, Option<GitCheckout>>,
    pending_checkouts: HashSet<String>,
    pending_wakes: HashMap<String, Timer>,
    /// In opening order: the oldest is closed first when a fifth opens.
    watches: Vec<Watch>,
    screen_events: Option<Stream>,
    next_id: u64,
}

impl State {
    fn next_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn watch_index(&self, pane_id: &str) -> Option<usize> {
        self.watches
            .iter()
            .position(|watch| watch.pane_id == pane_id)
    }

    fn watch_by_id(&self, id: u64) -> Option<usize> {
        self.watches.iter().position(|watch| watch.id == id)
    }
}

fn unavailable(reason: &str) -> HerdrAgentsMessage {
    HerdrAgentsMessage {
        available: false,
        reason: Some(reason.to_owned()),
        agents: Vec::new(),
        sleeping: Vec::new(),
    }
}

/// The `herdrAgents` message as Node sends it.
fn agents_json(message: &HerdrAgentsMessage) -> Value {
    let mut value = serde_json::to_value(message).unwrap_or_default();
    if let Some(object) = value.as_object_mut() {
        object.insert("type".to_owned(), Value::from("herdrAgents"));
    }
    value
}

/// The replica Node's `snapshot()` reads: `{snapshot: <herdrAgents message>}`.
pub(crate) fn replica_state(message: &Value) -> Value {
    json!({ "snapshot": message })
}

fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn lock(mutex: &Mutex<State>) -> MutexGuard<'_, State> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The link. Lives as long as the host; Node connections come and go.
pub(crate) struct Link {
    endpoint: String,
    scheduler: Arc<dyn Scheduler>,
    hub: Hub,
    replica: Replica,
    git: Vec<String>,
    sleep: SleepRegistry,
    wake_stub: String,
    requests: AtomicU64,
    state: Mutex<State>,
    /// Bumped on every published roster, for the slices that read it in process (work items).
    changes: tokio::sync::watch::Sender<u64>,
}

impl Link {
    pub(crate) fn new(hub: Hub, options: LinkOptions) -> Arc<Self> {
        let message = unavailable(NOT_CONNECTED_MESSAGE);
        let replica = Replica::new(&hub, NAME, replica_state(&agents_json(&message)));
        Arc::new(Self {
            endpoint: options.endpoint,
            scheduler: options.scheduler,
            hub,
            replica,
            git: options.git,
            sleep: SleepRegistry::new(options.sleep_registry_file),
            wake_stub: options.wake_stub_file,
            requests: AtomicU64::new(0),
            changes: tokio::sync::watch::Sender::new(0),
            state: Mutex::new(State {
                message,
                running: false,
                generation: 0,
                reconnect_attempts: 0,
                reconnect: None,
                refresh: None,
                sleep_poll: None,
                events: None,
                events_key: None,
                roster: Roster::default(),
                checkouts: HashMap::new(),
                pending_checkouts: HashSet::new(),
                pending_wakes: HashMap::new(),
                watches: Vec::new(),
                screen_events: None,
                next_id: 0,
            }),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// The `$replica` reply.
    pub(crate) fn replica_snapshot(&self) -> Value {
        self.replica.snapshot()
    }

    /// Schedules `on_fire` with the state locked; it gets its own timer id.
    fn arm(
        self: &Arc<Self>,
        st: &mut State,
        delay: Duration,
        on_fire: impl FnOnce(&Arc<Self>, &mut State, u64) + Send + 'static,
    ) -> Timer {
        let id = st.next_id();
        let link = Arc::clone(self);
        let cancel = self.scheduler.schedule(
            delay,
            Box::new(move || {
                let mut st = link.lock();
                on_fire(&link, &mut st, id);
            }),
        );
        Timer { id, cancel }
    }

    fn is_current(st: &State, generation: u64) -> bool {
        st.running && st.generation == generation
    }

    /// Starts connecting in the background and keeps reconnecting until stopped.
    pub(crate) fn start(self: &Arc<Self>) {
        let mut st = self.lock();
        if st.running {
            return;
        }
        st.running = true;
        drop(st);
        tokio::spawn(Arc::clone(self).connect());
    }

    /// Cancels reconnects, subscriptions and screen watches. Not final: `start` reconnects.
    pub(crate) fn stop(self: &Arc<Self>) {
        let mut st = self.lock();
        st.running = false;
        st.generation += 1;
        disarm(&mut st.reconnect);
        disarm(&mut st.refresh);
        disarm(&mut st.sleep_poll);
        for (_, timer) in st.pending_wakes.drain() {
            timer.cancel.cancel();
        }
        Self::close_events(&mut st);
        Self::close_all_watches(&mut st);
    }

    async fn connect(self: Arc<Self>) {
        let generation = self.lock().generation;
        let outcome = self.handshake(generation).await;
        let mut st = self.lock();
        match outcome {
            Ok(Some(roster)) if Self::is_current(&st, generation) => {
                st.reconnect_attempts = 0;
                self.set_roster(&mut st, roster);
                self.sync_events(&mut st, generation);
            }
            Ok(_) => {}
            Err(error) => self.fail(&mut st, generation, &error),
        }
    }

    async fn handshake(&self, generation: u64) -> Result<Option<Roster>, HerdrError> {
        assert_compatible(&self.call("ping", json!({}), REQUEST_TIMEOUT).await?)?;
        if !Self::is_current(&self.lock(), generation) {
            return Ok(None);
        }
        self.read_roster().await.map(Some)
    }

    async fn refresh(self: Arc<Self>, generation: u64) {
        let outcome = self.read_roster().await;
        let mut st = self.lock();
        match outcome {
            Ok(roster) if Self::is_current(&st, generation) => {
                self.set_roster(&mut st, roster);
                self.sync_events(&mut st, generation);
            }
            Ok(_) => {}
            Err(error) => self.fail(&mut st, generation, &error),
        }
    }

    fn fail(self: &Arc<Self>, st: &mut State, generation: u64, error: &HerdrError) {
        if !Self::is_current(st, generation) {
            return;
        }
        st.generation += 1;
        disarm(&mut st.refresh);
        disarm(&mut st.sleep_poll);
        Self::close_events(st);
        self.publish(st, unavailable(&error.message));
        self.schedule_reconnect(st);
    }

    fn schedule_reconnect(self: &Arc<Self>, st: &mut State) {
        let factor = 1_u64.checked_shl(st.reconnect_attempts).unwrap_or(u64::MAX);
        let delay = RECONNECT_BASE_MS
            .saturating_mul(factor)
            .min(RECONNECT_MAX_MS);
        st.reconnect_attempts = st.reconnect_attempts.saturating_add(1);
        let timer = self.arm(st, Duration::from_millis(delay), |link, st, id| {
            if st.reconnect.as_ref().is_some_and(|timer| timer.id == id) {
                st.reconnect = None;
                tokio::spawn(Arc::clone(link).connect());
            }
        });
        st.reconnect = Some(timer);
    }

    fn schedule_refresh(self: &Arc<Self>, st: &mut State) {
        if st.refresh.is_some() {
            return;
        }
        let generation = st.generation;
        let timer = self.arm(st, REFRESH_DELAY, move |link, st, id| {
            if st.refresh.as_ref().is_some_and(|timer| timer.id == id) {
                st.refresh = None;
                tokio::spawn(Arc::clone(link).refresh(generation));
            }
        });
        st.refresh = Some(timer);
    }

    /// Re-reads the roster on a timer too, since a sleep writes the registry without any event.
    fn schedule_sleep_poll(self: &Arc<Self>, st: &mut State) {
        disarm(&mut st.sleep_poll);
        let generation = st.generation;
        let timer = self.arm(st, SLEEP_POLL, move |link, st, id| {
            if st.sleep_poll.as_ref().is_some_and(|timer| timer.id == id) {
                st.sleep_poll = None;
                tokio::spawn(Arc::clone(link).refresh(generation));
            }
        });
        st.sleep_poll = Some(timer);
    }

    /// Keeps the status subscription aligned with the pane set; any event reconciles.
    fn sync_events(self: &Arc<Self>, st: &mut State, generation: u64) {
        let panes: Vec<&str> = st
            .roster
            .agents
            .iter()
            .map(|a| a.pane_id.as_str())
            .collect();
        let key = serde_json::to_string(&panes).unwrap_or_default();
        if st.events.is_some() && st.events_key.as_deref() == Some(key.as_str()) {
            return;
        }
        let mut subscriptions: Vec<Value> = MEMBERSHIP_EVENTS
            .iter()
            .map(|event| json!({ "type": event }))
            .collect();
        subscriptions.extend(
            panes
                .iter()
                .map(|pane| json!({ "type": "pane.agent_status_changed", "pane_id": pane })),
        );
        Self::close_events(st);
        st.events_key = Some(key);
        let id = st.next_id();
        let handler = StatusStream {
            link: Arc::clone(self),
            id,
            generation,
        };
        let abort = wire::subscribe(self.endpoint.clone(), Value::from(subscriptions), handler);
        st.events = Some(Stream { id, abort });
    }

    fn close_events(st: &mut State) {
        if let Some(stream) = st.events.take() {
            stream.abort.abort();
        }
        st.events_key = None;
    }

    fn set_roster(self: &Arc<Self>, st: &mut State, roster: Roster) {
        st.roster = roster;
        self.publish_roster(st);
        let cwds: Vec<String> = st
            .roster
            .agents
            .iter()
            .filter_map(|agent| agent.cwd.clone())
            .chain(st.roster.sleeping.iter().filter_map(|s| s.cwd.clone()))
            .collect();
        for cwd in cwds {
            self.lookup_checkout(st, cwd);
        }
        self.schedule_sleep_poll(st);
    }

    /// Publishes the last roster with the labels, checkouts and folders known so far.
    fn publish_roster(&self, st: &mut State) {
        let Roster {
            agents,
            labels,
            sleeping,
            folders,
        } = &st.roster;
        let message = HerdrAgentsMessage {
            available: true,
            reason: None,
            agents: agents
                .iter()
                .map(|agent| decorate_agent(agent, labels, &st.checkouts, folders))
                .collect(),
            sleeping: sleeping
                .iter()
                .map(|session| decorate_sleeping(session, labels, &st.checkouts, folders))
                .collect(),
        };
        self.publish(st, message);
    }

    /// Mirror first, event second, so a listener's `snapshot()` already sees the new roster.
    fn publish(&self, st: &mut State, next: HerdrAgentsMessage) {
        if next == st.message {
            return;
        }
        st.message = next;
        let message = agents_json(&st.message);
        self.replica.publish(replica_state(&message));
        self.hub.notify(&format!("{NAME}.agents"), &message);
        self.changes
            .send_modify(|count| *count = count.wrapping_add(1));
    }

    /// The roster as last published (what Node's `snapshot()` reads).
    pub(crate) fn roster(&self) -> HerdrAgentsMessage {
        self.lock().message.clone()
    }

    /// Wakes on every published roster.
    pub(crate) fn subscribe(&self) -> tokio::sync::watch::Receiver<u64> {
        self.changes.subscribe()
    }

    /// Starts a git lookup for `cwd` unless one is cached or running; the roster never waits.
    fn lookup_checkout(self: &Arc<Self>, st: &mut State, cwd: String) {
        if st.checkouts.contains_key(&cwd) || !st.pending_checkouts.insert(cwd.clone()) {
            return;
        }
        let link = Arc::clone(self);
        tokio::spawn(async move {
            let checkout = read_git_checkout(&cwd, &link.git).await;
            let mut st = link.lock();
            st.pending_checkouts.remove(&cwd);
            st.checkouts.insert(cwd.clone(), checkout);
            let expired = cwd.clone();
            // Never cancelled, as in Node: the entry simply ages out.
            let _ttl = link.arm(&mut st, GIT_CACHE_TTL, move |_, st, _| {
                st.checkouts.remove(&expired);
            });
            if st.running && st.message.available {
                link.publish_roster(&mut st);
            }
        });
    }

    /// Reads agents, labels and sleeping sessions together, then the folders of their cwds.
    async fn read_roster(&self) -> Result<Roster, HerdrError> {
        let (agents, labels, sleeping) = tokio::join!(
            self.call("agent.list", json!({}), REQUEST_TIMEOUT),
            self.read_workspace_labels(),
            self.read_sleeping(),
        );
        let mut roster = Roster {
            agents: parse_agent_list(&agents?)?,
            labels,
            sleeping,
            folders: HashMap::new(),
        };
        roster.folders = self.folders_for(&roster).await;
        Ok(roster)
    }

    async fn read_workspace_labels(&self) -> HashMap<String, String> {
        // Labels are decoration: a failed workspace.list must not drop the roster.
        self.call("workspace.list", json!({}), REQUEST_TIMEOUT)
            .await
            .map_or_default(|reply| parse_workspace_labels(&reply))
    }

    /// Sleeping sessions as herdr's panes show them; a failed pane read lists none.
    async fn read_sleeping(&self) -> Vec<SleepingSession> {
        let Ok(panes) = self
            .call("pane.list", json!({}), REQUEST_TIMEOUT)
            .await
            .and_then(|reply| parse_pane_list(&reply))
        else {
            return Vec::new();
        };
        self.sleep.sleeping_sessions(&panes).await
    }

    /// Node's open folder for each cwd (reverse `workspaceFor`), outside any lock.
    async fn folders_for(&self, roster: &Roster) -> HashMap<String, String> {
        let cwds: HashSet<String> = roster
            .agents
            .iter()
            .filter_map(|agent| agent.cwd.clone())
            .chain(roster.sleeping.iter().filter_map(|s| s.cwd.clone()))
            .collect();
        let mut lookups = JoinSet::new();
        for cwd in cwds {
            let hub = self.hub.clone();
            lookups.spawn(async move {
                let folder = workspace_for(&hub, &cwd).await;
                (cwd, folder)
            });
        }
        let mut folders = HashMap::new();
        while let Some(joined) = lookups.join_next().await {
            if let Ok((cwd, Some(folder))) = joined {
                folders.insert(cwd, folder);
            }
        }
        folders
    }

    /// Re-tags the roster against the open folders as they now stand.
    pub(crate) async fn rescope(self: &Arc<Self>) {
        let (generation, roster) = {
            let st = self.lock();
            if !st.running || !st.message.available {
                return;
            }
            (st.generation, st.roster.clone())
        };
        let folders = self.folders_for(&roster).await;
        let mut st = self.lock();
        if !Self::is_current(&st, generation) {
            return;
        }
        st.roster = Roster { folders, ..roster };
        self.publish_roster(&mut st);
    }

    /// One request on its own connection, bounded by `timeout` on the link's scheduler.
    async fn call(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, HerdrError> {
        let id = format!("omp-{}", self.requests.fetch_add(1, Ordering::SeqCst) + 1);
        let (expire, expired) = tokio::sync::oneshot::channel::<()>();
        let deadline = self.scheduler.schedule(
            timeout,
            Box::new(move || {
                let _ = expire.send(());
            }),
        );
        let outcome = tokio::select! {
            reply = wire::request(&self.endpoint, &id, method, &params) => reply,
            Ok(()) = expired => Err(HerdrError::new(Code::Timeout, TIMEOUT_MESSAGE)),
        };
        deadline.cancel();
        outcome
    }

    async fn read_pane_text(
        &self,
        pane_id: &str,
        lines: u64,
    ) -> Result<Option<String>, HerdrError> {
        // herdr ignores strip_ansi; format 'ansi' is the one that keeps SGR colour.
        let params = json!({ "target": pane_id, "source": "recent_unwrapped", "lines": lines, "format": "ansi" });
        let reply = self.call("agent.read", params, READ_TIMEOUT).await?;
        Ok(read_text(&reply))
    }

    pub(crate) async fn read(&self, pane_id: &str, lines: u64) -> Result<Value, HerdrError> {
        let text = self
            .read_pane_text(pane_id, lines)
            .await?
            .ok_or_else(HerdrError::invalid_reply)?;
        Ok(screen_message(pane_id, &text))
    }

    /// Opens, renews (`watching`) or closes the live screen watch on a pane.
    pub(crate) fn watch(self: &Arc<Self>, pane_id: &str, watching: bool) {
        let mut st = self.lock();
        if !watching {
            Self::close_watch(&mut st, pane_id);
            return;
        }
        if let Some(index) = st.watch_index(pane_id) {
            self.renew_lease(&mut st, index);
            return;
        }
        if st.watches.len() >= MAX_SCREEN_WATCHES {
            let oldest = st.watches[0].pane_id.clone();
            Self::close_watch(&mut st, &oldest);
        }
        let id = st.next_id();
        st.watches.push(Watch {
            id,
            pane_id: pane_id.to_owned(),
            expiry: None,
            throttle: None,
            revision: None,
            dirty: false,
            reads: 0,
            shown: 0,
            digest: None,
        });
        let index = st.watches.len() - 1;
        self.renew_lease(&mut st, index);
        self.open_screen_events(&mut st);
        // A new watch has no digest yet, so its first reading is always emitted.
        self.start_read_screen(&mut st, index);
    }

    /// The watch closes after a full lease passes without another renewal.
    fn renew_lease(self: &Arc<Self>, st: &mut State, index: usize) {
        disarm(&mut st.watches[index].expiry);
        let watch = st.watches[index].id;
        let timer = self.arm(st, SCREEN_WATCH, move |_, st, id| {
            let Some(index) = st.watch_by_id(watch) else {
                return;
            };
            if st.watches[index]
                .expiry
                .as_ref()
                .is_some_and(|timer| timer.id == id)
            {
                st.watches[index].expiry = None;
                let pane = st.watches[index].pane_id.clone();
                Self::close_watch(st, &pane);
            }
        });
        st.watches[index].expiry = Some(timer);
    }

    /// Opens the one `pane.updated` stream every watch shares, unless it is open.
    fn open_screen_events(self: &Arc<Self>, st: &mut State) {
        if st.screen_events.is_some() {
            return;
        }
        let id = st.next_id();
        let handler = ScreenStream {
            link: Arc::clone(self),
            id,
        };
        let abort = wire::subscribe(
            self.endpoint.clone(),
            json!([{ "type": "pane.updated" }]),
            handler,
        );
        st.screen_events = Some(Stream { id, abort });
    }

    /// Signals the watch of a pane whose revision moved; others and repeats read nothing.
    fn on_pane_updated(self: &Arc<Self>, st: &mut State, data: &Value) {
        let Some(pane) = field(data, "pane") else {
            return;
        };
        let (Some(pane_id), Some(revision)) = (
            non_empty_field(pane, "pane_id"),
            field(pane, "revision").and_then(Value::as_f64),
        ) else {
            return;
        };
        let Some(index) = st.watch_index(pane_id) else {
            return;
        };
        if st.watches[index].revision == Some(revision) {
            return;
        }
        st.watches[index].revision = Some(revision);
        self.signal_screen(st, index);
    }

    /// Leading-plus-trailing throttle: the first update reads at once, later ones coalesce.
    fn signal_screen(self: &Arc<Self>, st: &mut State, index: usize) {
        if st.watches[index].throttle.is_some() {
            st.watches[index].dirty = true;
            return;
        }
        self.start_read_screen(st, index);
        self.arm_throttle(st, index);
    }

    fn arm_throttle(self: &Arc<Self>, st: &mut State, index: usize) {
        let watch = st.watches[index].id;
        let timer = self.arm(st, SCREEN_THROTTLE, move |link, st, id| {
            let Some(index) = st.watch_by_id(watch) else {
                return;
            };
            if st.watches[index]
                .throttle
                .as_ref()
                .is_none_or(|timer| timer.id != id)
            {
                return;
            }
            st.watches[index].throttle = None;
            if !st.watches[index].dirty {
                return;
            }
            st.watches[index].dirty = false;
            link.start_read_screen(st, index);
            link.arm_throttle(st, index);
        });
        st.watches[index].throttle = Some(timer);
    }

    /// Numbers a read of the watched pane now, as Node does when it sends it.
    fn start_read_screen(self: &Arc<Self>, st: &mut State, index: usize) {
        let watch = &mut st.watches[index];
        watch.reads += 1;
        let (id, pane, sequence) = (watch.id, watch.pane_id.clone(), watch.reads);
        tokio::spawn(Arc::clone(self).read_screen(id, pane, sequence));
    }

    /// Emits the text only if the watch is open, the reply is the newest, and the text changed.
    async fn read_screen(self: Arc<Self>, watch: u64, pane_id: String, sequence: u64) {
        let outcome = self
            .read_pane_text(&pane_id, HERDR_DEFAULT_READ_LINES)
            .await;
        let mut st = self.lock();
        let Some(index) = st.watch_by_id(watch) else {
            return;
        };
        let text = match outcome {
            Ok(Some(text)) => text,
            Ok(None) => return,
            Err(_) => {
                Self::close_watch(&mut st, &pane_id);
                return;
            }
        };
        let watch = &mut st.watches[index];
        // A late reply must not move the screen back in time.
        if sequence <= watch.shown {
            return;
        }
        watch.shown = sequence;
        let digest = Sha256::digest(text.as_bytes()).to_vec();
        if watch.digest.as_ref() == Some(&digest) {
            return;
        }
        watch.digest = Some(digest);
        self.hub
            .notify(&format!("{NAME}.screen"), &screen_message(&pane_id, &text));
    }

    fn close_watch(st: &mut State, pane_id: &str) {
        let Some(index) = st.watch_index(pane_id) else {
            return;
        };
        let mut watch = st.watches.remove(index);
        disarm(&mut watch.expiry);
        disarm(&mut watch.throttle);
        if st.watches.is_empty()
            && let Some(stream) = st.screen_events.take()
        {
            stream.abort.abort();
        }
    }

    fn close_all_watches(st: &mut State) {
        let panes: Vec<String> = st.watches.iter().map(|w| w.pane_id.clone()).collect();
        for pane in panes {
            Self::close_watch(st, &pane);
        }
    }

    /// Sends a prompt, again while herdr answers `agent_not_ready`, up to 90 s.
    pub(crate) async fn prompt(&self, pane_id: &str, text: &str) -> Result<(), HerdrError> {
        let params = json!({ "target": pane_id, "text": text });
        for attempt in 1_u64.. {
            match self
                .call("agent.prompt", params.clone(), PROMPT_TIMEOUT)
                .await
            {
                Ok(_) => return Ok(()),
                Err(error) if !error.is_not_ready() || attempt * 2_000 >= PROMPT_READY_WAIT_MS => {
                    return Err(error);
                }
                Err(_) => wait(self.scheduler.as_ref(), PROMPT_READY_RETRY).await,
            }
        }
        Ok(())
    }

    pub(crate) async fn keys(&self, pane_id: &str, keys: Vec<String>) -> Result<(), HerdrError> {
        self.call(
            "agent.send_keys",
            json!({ "target": pane_id, "keys": keys }),
            REQUEST_TIMEOUT,
        )
        .await
        .map(drop)
    }

    pub(crate) async fn focus(&self, pane_id: &str) -> Result<(), HerdrError> {
        self.call("agent.focus", json!({ "target": pane_id }), REQUEST_TIMEOUT)
            .await
            .map(drop)
    }

    /// Reconciles soon, when running: a change may not reach the roster through an event.
    fn refresh_soon(self: &Arc<Self>) {
        let mut st = self.lock();
        if st.running {
            self.schedule_refresh(&mut st);
        }
    }

    pub(crate) async fn rename(
        self: &Arc<Self>,
        pane_id: &str,
        name: &str,
    ) -> Result<(), HerdrError> {
        let params = json!({ "target": pane_id, "name": name });
        self.call("agent.rename", params, REQUEST_TIMEOUT).await?;
        self.refresh_soon();
        Ok(())
    }

    pub(crate) async fn info(&self, pane_id: &str) -> Result<Value, HerdrError> {
        let listed = self.call("agent.list", json!({}), REQUEST_TIMEOUT).await?;
        let listed = find_listed_agent(&listed, pane_id)?;
        let (foreground_cwd, read) =
            tokio::join!(self.foreground_cwd(pane_id), self.read_transcript(&listed));
        let info = compose_agent_info(AgentInfoFacts {
            roster_cwd: non_empty_field(&listed, "cwd").map(str::to_owned),
            foreground_cwd,
            read,
            collected_at: now_iso(),
        });
        Ok(serde_json::to_value(info).unwrap_or_default())
    }

    /// The foreground process's cwd; `None` when herdr cannot describe the pane.
    async fn foreground_cwd(&self, pane_id: &str) -> Option<String> {
        let reply = self
            .call(
                "pane.process_info",
                json!({ "pane_id": pane_id }),
                REQUEST_TIMEOUT,
            )
            .await
            .ok()?;
        foreground_process_cwd(&reply)
    }

    /// Reads the agent's omp transcript under a deadline; every failure becomes a note.
    async fn read_transcript(&self, listed: &Value) -> TranscriptRead {
        if str_field(listed, "agent") != Some("omp") {
            return TranscriptRead::Note(NOTE_NOT_OMP);
        }
        let session = field(listed, "agent_session");
        let file = session
            .filter(|session| str_field(session, "kind") == Some("path"))
            .and_then(|session| non_empty_field(session, "value"))
            .map(str::to_owned);
        let Some(file) = file else {
            return TranscriptRead::Note(NOTE_NO_SESSION_PATH);
        };
        let reading = tokio::task::spawn_blocking(move || read_omp_transcript(&file));
        let (expire, expired) = tokio::sync::oneshot::channel::<()>();
        let deadline = self.scheduler.schedule(
            OMP_TRANSCRIPT_TIMEOUT,
            Box::new(move || {
                let _ = expire.send(());
            }),
        );
        let read = tokio::select! {
            joined = reading => match joined {
                Ok(Ok(summary)) => TranscriptRead::Summary(summary),
                _ => TranscriptRead::Note(NOTE_NO_TRANSCRIPT),
            },
            Ok(()) = expired => TranscriptRead::Note(NOTE_TRANSCRIPT_SLOW),
        };
        deadline.cancel();
        read
    }

    pub(crate) async fn close(self: &Arc<Self>, pane_id: &str) -> Result<(), HerdrError> {
        // A deep sleep already closed its pane: `zz:` names the registry record, not a pane.
        if pane_id.starts_with("zz:") {
            if let Some(closed) = self.assert_sleeping(pane_id).await? {
                self.sleep.forget_closed(&closed.file).await;
            }
        } else {
            self.call("pane.close", json!({ "pane_id": pane_id }), REQUEST_TIMEOUT)
                .await?;
        }
        self.refresh_soon();
        Ok(())
    }

    /// Opens a tab in `cwd` labelled `name` and returns its pane.
    async fn open_tab(&self, cwd: &str, name: &str) -> Result<String, HerdrError> {
        let params = json!({ "cwd": cwd, "label": name, "focus": false });
        let created = self.call("tab.create", params, REQUEST_TIMEOUT).await?;
        new_pane_id(&created).ok_or_else(|| HerdrError::invalid(NO_NEW_PANE_MESSAGE))
    }

    async fn close_quietly(&self, pane_id: &str) {
        let _ = self
            .call("pane.close", json!({ "pane_id": pane_id }), REQUEST_TIMEOUT)
            .await;
    }

    pub(crate) async fn start_agent(
        self: &Arc<Self>,
        input: AgentStart,
    ) -> Result<String, HerdrError> {
        let pane_id = self.open_tab(&input.cwd, &input.name).await?;
        let params = json!({
            "name": input.name,
            "kind": input.kind,
            "pane_id": pane_id,
            "args": input.args,
            "timeout_ms": AGENT_START_TIMEOUT_MS,
        });
        let timeout = Duration::from_millis(AGENT_START_TIMEOUT_MS) + REQUEST_TIMEOUT;
        if let Err(error) = self.call("agent.start", params, timeout).await {
            // An agent that never came up leaves no empty shell tab behind.
            self.close_quietly(&pane_id).await;
            return Err(error);
        }
        // The roster lists the pane before this resolves, so a caller that assigns work sees it.
        let generation = {
            let st = self.lock();
            st.running.then_some(st.generation)
        };
        if let Some(generation) = generation {
            Arc::clone(self).refresh(generation).await;
        }
        if let Some(prompt) = &input.prompt {
            self.prompt(&pane_id, prompt).await?;
        }
        Ok(pane_id)
    }

    pub(crate) async fn start_cli(self: &Arc<Self>, input: CliStart) -> Result<String, HerdrError> {
        let pane_id = self.open_tab(&input.cwd, &input.name).await?;
        if let Err(error) = self.type_cli(&pane_id, &input).await {
            self.close_quietly(&pane_id).await;
            return Err(error);
        }
        self.refresh_soon();
        Ok(pane_id)
    }

    async fn type_cli(&self, pane_id: &str, input: &CliStart) -> Result<(), HerdrError> {
        let command = format!("& {}", validate::ps_quote(&input.command));
        self.type_line(pane_id, Some(&command)).await?;
        let prompt = input
            .prompt
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty());
        if prompt.is_some() {
            self.type_line(pane_id, prompt).await?;
        }
        Ok(())
    }

    /// Types `text` (when given) into a pane, then presses Enter.
    async fn type_line(&self, pane_id: &str, text: Option<&str>) -> Result<(), HerdrError> {
        if let Some(text) = text {
            let params = json!({ "pane_id": pane_id, "text": text });
            self.call("pane.send_text", params, REQUEST_TIMEOUT).await?;
        }
        let params = json!({ "pane_id": pane_id, "keys": ["enter"] });
        self.call("pane.send_keys", params, REQUEST_TIMEOUT)
            .await
            .map(drop)
    }

    /// Wakes a sleeping session in its pane, or in a new tab when the sleep closed it.
    pub(crate) async fn wake(
        self: &Arc<Self>,
        pane_id: &str,
        prompt: Option<&str>,
    ) -> Result<String, HerdrError> {
        self.hold_wake(pane_id)?;
        match self.wake_now(pane_id, prompt).await {
            Ok(awake) => {
                self.refresh_soon();
                Ok(awake)
            }
            Err(error) => {
                if let Some(timer) = self.lock().pending_wakes.remove(pane_id) {
                    timer.cancel.cancel();
                }
                Err(error)
            }
        }
    }

    /// Refuses a second wake of a pane for 20 s while herdr brings omp back up.
    fn hold_wake(self: &Arc<Self>, pane_id: &str) -> Result<(), HerdrError> {
        let mut st = self.lock();
        if st.pending_wakes.contains_key(pane_id) {
            return Err(HerdrError::new(Code::NotSleeping, WAKE_PENDING_MESSAGE));
        }
        let pane = pane_id.to_owned();
        let timer = self.arm(&mut st, WAKE_PENDING, move |_, st, id| {
            if st
                .pending_wakes
                .get(&pane)
                .is_some_and(|timer| timer.id == id)
            {
                st.pending_wakes.remove(&pane);
            }
        });
        st.pending_wakes.insert(pane_id.to_owned(), timer);
        Ok(())
    }

    async fn wake_now(&self, pane_id: &str, prompt: Option<&str>) -> Result<String, HerdrError> {
        if let Some(plan) = self.assert_sleeping(pane_id).await? {
            self.wake_in_new_tab(&plan, prompt).await
        } else {
            self.type_line(pane_id, prompt).await?;
            Ok(pane_id.to_owned())
        }
    }

    /// Refuses unless herdr's panes and the registry still show this pane holding a sleeping
    /// session; returns how to reopen it when the sleep closed its pane.
    async fn assert_sleeping(&self, pane_id: &str) -> Result<Option<ClosedSleepWake>, HerdrError> {
        let panes = parse_pane_list(&self.call("pane.list", json!({}), REQUEST_TIMEOUT).await?)?;
        // The registry lists records in write order, so the last one for a pane is its live state.
        let judgements = self.sleep.judge(&panes).await;
        match judgements
            .into_iter()
            .rev()
            .find(|j| j.pane_id() == pane_id)
        {
            None => Err(HerdrError::new(Code::NotSleeping, WAKE_NOT_FOUND_MESSAGE)),
            Some(SleepJudgement::Dropped { reason, .. }) => {
                Err(HerdrError::new(Code::NotSleeping, reason.refusal()))
            }
            Some(SleepJudgement::Sleeping { closed, .. }) => Ok(closed),
        }
    }

    /// A new tab in the session's folder runs the wake script with -Ngay.
    async fn wake_in_new_tab(
        &self,
        plan: &ClosedSleepWake,
        prompt: Option<&str>,
    ) -> Result<String, HerdrError> {
        let tab = json!({ "cwd": plan.cwd, "focus": false });
        let created = match &plan.workspace_id {
            None => self.call("tab.create", tab, REQUEST_TIMEOUT).await?,
            Some(workspace) => {
                let mut in_workspace = tab.clone();
                in_workspace["workspace_id"] = Value::from(workspace.as_str());
                match self.call("tab.create", in_workspace, REQUEST_TIMEOUT).await {
                    Ok(created) => created,
                    // The workspace may be gone (herdr restarted): any workspace will do.
                    Err(_) => self.call("tab.create", tab, REQUEST_TIMEOUT).await?,
                }
            }
        };
        let pane = new_pane_id(&created).ok_or_else(|| HerdrError::invalid(NO_NEW_PANE_MESSAGE))?;
        let command = validate::closed_wake_command(&self.wake_stub, plan, prompt);
        self.type_line(&pane, Some(&command)).await?;
        // The wake is under way in its own tab: the record has done its job.
        self.sleep.forget_closed(&plan.file).await;
        Ok(pane)
    }
}

/// What a new interactive agent tab runs (`HerdrAgentStart`).
pub(crate) struct AgentStart {
    pub(crate) cwd: String,
    pub(crate) kind: String,
    pub(crate) name: String,
    pub(crate) args: Vec<String>,
    pub(crate) prompt: Option<String>,
}

/// What a wrapped CLI tab runs (`HerdrCliStart`).
pub(crate) struct CliStart {
    pub(crate) cwd: String,
    pub(crate) name: String,
    pub(crate) command: String,
    pub(crate) prompt: Option<String>,
}

fn screen_message(pane_id: &str, text: &str) -> Value {
    json!({ "type": "herdrScreen", "paneId": pane_id, "text": text, "at": now_iso() })
}

/// Refuses a herdr whose `ping` reports another protocol generation.
fn assert_compatible(pong: &Value) -> Result<(), HerdrError> {
    let reported = field(pong, "protocol");
    if reported.and_then(Value::as_f64) == Some(HERDR_PROTOCOL_VERSION) {
        return Ok(());
    }
    let shown = reported
        .filter(|value| value.is_number())
        .map_or_else(|| "không rõ".to_owned(), Value::to_string);
    Err(HerdrError::new(
        Code::Rejected,
        format!("Giao thức herdr không khớp (herdr báo {shown}, board cần 22)."),
    ))
}

/// Node's open folder holding `cwd`; a failed or timed-out answer is no folder (§5.8.7).
async fn workspace_for(hub: &Hub, cwd: &str) -> Option<String> {
    let reply = hub
        .call(
            &format!("{NAME}.workspaceFor"),
            json!([cwd]),
            WORKSPACE_FOR_TIMEOUT,
        )
        .await
        .ok()?;
    reply.as_str().map(str::to_owned)
}

/// The status subscription: any event or restart reconciles from `agent.list`.
struct StatusStream {
    link: Arc<Link>,
    id: u64,
    generation: u64,
}

impl StatusStream {
    fn live(&self, st: &State) -> bool {
        st.events
            .as_ref()
            .is_some_and(|stream| stream.id == self.id)
            && Link::is_current(st, self.generation)
    }
}

impl StreamHandler for StatusStream {
    fn started(&self) {
        let mut st = self.link.lock();
        if self.live(&st) {
            self.link.schedule_refresh(&mut st);
        }
    }

    fn event(&self, _event: &str, _data: &Value) {
        self.started();
    }

    fn failed(&self, code: Option<&str>, error: HerdrError) {
        let mut st = self.link.lock();
        if !self.live(&st) {
            return;
        }
        if code == Some("events_lost") {
            // Cached state may be stale: drop the stream and reconcile from agent.list.
            Link::close_events(&mut st);
            self.link.schedule_refresh(&mut st);
            return;
        }
        self.link.fail(&mut st, self.generation, &error);
    }
}

/// The `pane.updated` stream every screen watch shares.
struct ScreenStream {
    link: Arc<Link>,
    id: u64,
}

impl ScreenStream {
    fn live(&self, st: &State) -> bool {
        st.screen_events
            .as_ref()
            .is_some_and(|stream| stream.id == self.id)
    }
}

impl StreamHandler for ScreenStream {
    fn started(&self) {
        let mut st = self.link.lock();
        if !self.live(&st) {
            return;
        }
        // Revisions that moved before the subscription took effect would otherwise be missed.
        for index in 0..st.watches.len() {
            self.link.start_read_screen(&mut st, index);
        }
    }

    fn event(&self, event: &str, data: &Value) {
        let mut st = self.link.lock();
        // herdr sends the event as `pane_updated`; the dotted subscription name is accepted too.
        if self.live(&st) && (event == "pane_updated" || event == "pane.updated") {
            self.link.on_pane_updated(&mut st, data);
        }
    }

    fn failed(&self, _code: Option<&str>, _error: HerdrError) {
        let mut st = self.link.lock();
        // One stream serves every watch, so its failure ends them all.
        if self.live(&st) {
            Link::close_all_watches(&mut st);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_herdr_on_another_protocol_should_be_refused_with_its_number() {
        let error = assert_compatible(&json!({ "protocol": 21 })).unwrap_err();
        assert_eq!(
            error.message,
            "Giao thức herdr không khớp (herdr báo 21, board cần 22)."
        );
    }

    #[test]
    fn a_pong_without_protocol_should_be_refused_as_unknown() {
        let error = assert_compatible(&json!({})).unwrap_err();
        assert!(error.message.contains("không rõ"));
    }

    #[test]
    fn the_agents_message_should_carry_its_type() {
        let value = agents_json(&unavailable("x"));
        assert_eq!(value["type"], "herdrAgents");
        assert_eq!(value["reason"], "x");
    }
}
