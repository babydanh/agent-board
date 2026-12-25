//! The ledger's live state (`ledgerService.ts`). Polls activity.db every 10 s
//! while Node has listeners or a recent request, keeps git scans cached per
//! repo, runs overlap scans one at a time in the background, and notifies a
//! snapshot only when the view content changes. Nothing here writes to
//! activity.db. Node's open folders come back through the reverse calls
//! `ledger.extraRepoPaths` and `ledger.workspaceFor`; a failed one counts as
//! none (design §5.8.7), and a lost Node ends the poll until the next one
//! sends its listeners (§5.8.1). No lock is held across an await.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use pa_protocol::messages::{
    LedgerAgentMessage, LedgerDatabaseStatus, LedgerDatabaseStatusState, LedgerHandoff,
    LedgerOverlapScan, LedgerView, LedgerWorktree,
};
use pa_rpc::{Hub, RpcError};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::watch;

use super::commands::{self, DiffOutcome, SendOutcome};
use super::constants::{
    ACTIVITY_WINDOW_MS, DAY_MS, GIT_BUSY_WINDOW_MS, GIT_IDLE_REFRESH_MS, GIT_REFRESH_MS,
    OVERLAP_BASE, OVERLAP_BUDGET_SECONDS, OVERLAP_INTERVAL_MS, OVERLAP_MAX_BYTES, OVERLAP_TIMEOUT,
    POLL_INTERVAL_MS, REASON_DB_MISSING, REASON_DB_UNREADABLE, REASON_TOOL_USAGE_FAILED,
    REASON_TOOL_USAGE_TIMEOUT, REPO_CAP, TOOL_USAGE_MAX_BYTES, TOOL_USAGE_TIMEOUT,
};
use super::coordination::{handoff_section, message_content, read_handoff_files};
use super::db::{EventRow, NoticeRow, PendingRow, SessionRow, Source};
use super::git::{Git, RepoScan, read_repo};
use super::merge_blocks::{CommonDir, MergeBlockCache, ask_common_dir};
use super::overlap::{OverlapRecord, parse_result};
use super::process::{RunOptions, run};
use super::text::{format_time, normalize_path, now_ms, path_key};
use super::timeline::{self, event_of};
use super::tool_usage;
use super::view::{self, ViewInput, content_digest, spam_rule};

/// How long a background refresh waits for others to join it.
const COALESCE: Duration = Duration::from_secs(1);

/// Longest wait for Node's answer to a reverse call.
const REVERSE_TIMEOUT: Duration = Duration::from_secs(10);

/// Where the ledger reads and what it runs.
#[derive(Debug, Clone)]
pub(crate) struct LedgerConfig {
    pub(crate) db: PathBuf,
    pub(crate) git: Git,
    /// The python program and its leading arguments; the script comes next.
    pub(crate) python: Vec<String>,
    pub(crate) who_script: PathBuf,
    pub(crate) overlap_script: PathBuf,
    pub(crate) tool_usage_script: PathBuf,
    pub(crate) tool_usage_file: PathBuf,
    pub(crate) poll: Duration,
}

struct GitEntry {
    repo: String,
    scan: Option<RepoScan>,
    read_at: Option<i64>,
    /// Becomes true when the read in flight has finished.
    in_flight: Option<watch::Receiver<bool>>,
    /// Set when a forced refresh arrives during a read: the read runs again afterwards.
    rerun: bool,
}

/// The `ledger.snapshot` notification, written from the view itself.
#[derive(Serialize)]
struct Snapshot<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    view: &'a LedgerView,
}

#[derive(Default)]
struct State {
    /// Snapshot listeners of the attached Node.
    watchers: usize,
    last_request: Option<i64>,
    timer: Option<tokio::task::AbortHandle>,
    /// A refresh started by the poll is still running: the next tick skips.
    tick_busy: bool,
    git: HashMap<String, GitEntry>,
    busy: Option<(i64, Arc<HashSet<String>>)>,
    overlaps: HashMap<String, OverlapRecord>,
    overlap_queue: VecDeque<String>,
    overlap_current: Option<String>,
    /// Digest of the last view notified.
    last_content: Option<[u8; 32]>,
    /// A background refresh is waiting to start.
    refresh_asked: bool,
    refresh_count: u64,
    applied_count: u64,
    tool_usage_error: String,
    tool_usage_running: bool,
}

impl State {
    fn active(&self, now: i64) -> bool {
        self.watchers > 0
            || self
                .last_request
                .is_some_and(|at| now - at < ACTIVITY_WINDOW_MS)
    }

    fn entry_for(&mut self, repo: &str) -> &mut GitEntry {
        self.git.entry(path_key(repo)).or_insert_with(|| GitEntry {
            repo: normalize_path(repo),
            scan: None,
            read_at: None,
            in_flight: None,
            rerun: false,
        })
    }

    fn stop_timer(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.abort();
        }
    }
}

/// The ledger service state shared by its calls, timers and background reads.
pub(crate) struct Inner {
    hub: Hub,
    config: LedgerConfig,
    source: Arc<Mutex<Source>>,
    merge: Arc<Mutex<MergeBlockCache>>,
    state: Mutex<State>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn wait(mut done: watch::Receiver<bool>) {
    // A dropped sender (a read that panicked) ends the wait too.
    let _ = done.wait_for(|finished| *finished).await;
}

/// The day's database reads a view is built from.
struct Rows {
    database: LedgerDatabaseStatus,
    sessions: Vec<SessionRow>,
    pending: Vec<PendingRow>,
    notices: Vec<NoticeRow>,
    main_writes: Vec<EventRow>,
}

impl Inner {
    pub(crate) fn new(hub: Hub, config: LedgerConfig) -> Arc<Self> {
        Arc::new(Self {
            hub,
            source: Arc::new(Mutex::new(Source::new(config.db.clone()))),
            config,
            merge: Arc::new(Mutex::new(MergeBlockCache::default())),
            state: Mutex::new(State::default()),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// Runs one blocking read of the ledger database off the async workers.
    async fn db<T: Send + 'static>(
        &self,
        read: impl FnOnce(&mut Source) -> T + Send + 'static,
    ) -> Option<T> {
        let source = Arc::clone(&self.source);
        match tokio::task::spawn_blocking(move || read(&mut lock(&source))).await {
            Ok(value) => Some(value),
            Err(error) => {
                self.log("warn", &format!("activity.db read failed: {error}"));
                None
            }
        }
    }

    /// Sends a log line to Node's console (the host's stderr never reaches the board log).
    fn log(&self, level: &str, message: &str) {
        self.hub
            .notify("ledger.log", &json!({ "level": level, "message": message }));
    }

    fn is_active(&self) -> bool {
        self.state().active(now_ms())
    }

    /// A lost Node: its listeners and requests end with it, so the poll stops (§5.8.1).
    fn on_reverse_error(&self, error: &RpcError) {
        if matches!(error, RpcError::NotConnected | RpcError::Disconnected) {
            let mut state = self.state();
            state.watchers = 0;
            state.last_request = None;
        }
    }

    async fn extra_repo_paths(&self) -> Vec<String> {
        match self
            .hub
            .call("ledger.extraRepoPaths", json!([]), REVERSE_TIMEOUT)
            .await
        {
            Ok(Value::Array(items)) => items
                .into_iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect(),
            Ok(_) => Vec::new(),
            Err(error) => {
                self.on_reverse_error(&error);
                Vec::new()
            }
        }
    }

    async fn workspace_for(&self, target: &str) -> Option<String> {
        match self
            .hub
            .call("ledger.workspaceFor", json!([target]), REVERSE_TIMEOUT)
            .await
        {
            Ok(Value::String(folder)) => Some(folder),
            Ok(_) => None,
            Err(error) => {
                self.on_reverse_error(&error);
                None
            }
        }
    }

    // ── Poll ──

    fn touch(self: &Arc<Self>) {
        let mut state = self.state();
        state.last_request = Some(now_ms());
        self.ensure_timer(&mut state);
    }

    fn ensure_timer(self: &Arc<Self>, state: &mut State) {
        if state.timer.is_some() {
            return;
        }
        let weak = Arc::downgrade(self);
        let poll = self.config.poll;
        let task = tokio::spawn(async move {
            loop {
                tokio::time::sleep(poll).await;
                let Some(inner) = weak.upgrade() else {
                    break;
                };
                if !inner.tick() {
                    break;
                }
            }
        });
        state.timer = Some(task.abort_handle());
    }

    /// One poll tick; false ends the poll.
    fn tick(self: &Arc<Self>) -> bool {
        let mut state = self.state();
        if !state.active(now_ms()) {
            // The timer task ends itself on false; only its handle goes.
            state.timer = None;
            return false;
        }
        if !state.tick_busy {
            state.tick_busy = true;
            let inner = Arc::clone(self);
            tokio::spawn(async move {
                inner.refresh(false).await;
                inner.state().tick_busy = false;
            });
        }
        true
    }

    /// Node's listener count; above 0 keeps the poll alive and makes the next refresh notify,
    /// since a snapshot sent while Node was away (or before it listened) never reached it.
    /// Whether a board is looking at the ledger (Node's `watched()`).
    pub(crate) fn watched(&self) -> bool {
        self.state().watchers > 0
    }

    pub(crate) fn watch(self: &Arc<Self>, watchers: usize) {
        let mut state = self.state();
        state.watchers = watchers;
        if watchers > 0 {
            state.last_content = None;
            self.ensure_timer(&mut state);
        } else if !state.active(now_ms()) {
            state.stop_timer();
        }
    }

    /// Refreshes shortly; everything that asks before it starts is served by that one.
    fn refresh_in_background(self: &Arc<Self>) {
        if std::mem::replace(&mut self.state().refresh_asked, true) {
            return;
        }
        let inner = Arc::clone(self);
        tokio::spawn(async move {
            tokio::time::sleep(COALESCE).await;
            inner.state().refresh_asked = false;
            inner.refresh(false).await;
        });
    }

    // ── View ──

    /// Builds the view, notifies it when its content changed, and returns it.
    async fn refresh(self: &Arc<Self>, await_missing: bool) -> LedgerView {
        let sequence = {
            let mut state = self.state();
            state.refresh_count += 1;
            state.refresh_count
        };
        let mut view = self.assemble(now_ms(), await_missing).await;
        let content = content_digest(&mut view);
        let mut state = self.state();
        // A slower refresh that started earlier must not overwrite a newer snapshot.
        if sequence < state.applied_count {
            return view;
        }
        state.applied_count = sequence;
        if state.last_content != Some(content) {
            state.last_content = Some(content);
            // Under the lock, so snapshots go out in the order they were applied.
            self.hub.notify(
                "ledger.snapshot",
                &Snapshot {
                    kind: "ledgerSnapshot",
                    view: &view,
                },
            );
        }
        drop(state);
        view
    }

    /// The repositories of the last day with what git said of each; reads it again when due.
    async fn scanned(
        self: &Arc<Self>,
        since: String,
        await_missing: bool,
    ) -> Vec<(String, RepoScan)> {
        let events = self
            .db(move |source| source.event_rows(&since))
            .await
            .unwrap_or_default();
        let extra = self.extra_repo_paths().await;
        let repos = recent_repos(&events, &extra);
        // Held rows are not kept across the awaits below: the next read would copy them all.
        drop(events);
        let mut reads = Vec::new();
        for repo in &repos {
            let pending = self.refresh_git(repo, false).await;
            let unread = self.state().entry_for(repo).scan.is_none();
            if let (true, true, Some(done)) = (await_missing, unread, pending) {
                reads.push(done);
            }
        }
        for done in reads {
            wait(done).await;
        }
        let mut state = self.state();
        repos
            .iter()
            .filter_map(|repo| {
                let entry = state.entry_for(repo);
                entry.scan.clone().map(|scan| (entry.repo.clone(), scan))
            })
            .collect()
    }

    /// The overlap scans read so far, without waiting for one and without building the view.
    pub(crate) async fn overlaps_now(self: &Arc<Self>) -> Vec<LedgerOverlapScan> {
        self.touch();
        let since = format_time(now_ms() - DAY_MS);
        let scanned = self.scanned(since, false).await;
        self.overlap_snapshots(&scanned)
    }

    async fn assemble(self: &Arc<Self>, now: i64, await_missing: bool) -> LedgerView {
        let day_start = format_time(now - DAY_MS);
        let scanned = self.scanned(day_start.clone(), await_missing).await;
        let overlaps = self.overlap_snapshots(&scanned);
        let merge_blocks = self.merge_blocks(&scanned, now).await;
        let rows = self.rows(day_start.clone()).await;
        let folder_of = self.folder_tags(&scanned).await;
        let events = self
            .db(move |source| source.event_rows(&day_start))
            .await
            .unwrap_or_default();
        view::build(ViewInput {
            now_ms: now,
            database: rows.database,
            sessions: &rows.sessions,
            events: &events,
            pending: &rows.pending,
            notices: &rows.notices,
            main_writes: &rows.main_writes,
            repos: &scanned,
            overlaps,
            merge_blocks,
            folder_of: &folder_of,
        })
    }

    async fn rows(&self, day_start: String) -> Rows {
        let read = self
            .db(move |source| Rows {
                database: source.status(),
                sessions: source.session_rows(),
                pending: source.pending_rows(),
                notices: source.notice_rows(),
                main_writes: source.main_write_rows(&day_start),
            })
            .await;
        read.unwrap_or_else(|| Rows {
            database: LedgerDatabaseStatus {
                state: LedgerDatabaseStatusState::Unreadable,
                error: Some("ledger read failed".to_owned()),
            },
            sessions: Vec::new(),
            pending: Vec::new(),
            notices: Vec::new(),
            main_writes: Vec::new(),
        })
    }

    /// Queues the due overlap scans and returns the scans of repos with two or more checkouts.
    fn overlap_snapshots(
        self: &Arc<Self>,
        scanned: &[(String, RepoScan)],
    ) -> Vec<LedgerOverlapScan> {
        let mut state = self.state();
        let mut overlaps = Vec::new();
        for (repo, scan) in scanned {
            let RepoScan::Repo { worktrees } = scan else {
                continue;
            };
            if worktrees.len() < 2 {
                continue;
            }
            self.enqueue_if_due(&mut state, repo);
            if let Some(record) = state.overlaps.get(&path_key(repo)) {
                overlaps.push(record.scan.clone());
            }
        }
        overlaps
    }

    async fn merge_blocks(
        &self,
        scanned: &[(String, RepoScan)],
        now: i64,
    ) -> Vec<pa_protocol::messages::LedgerMergeBlock> {
        let mut targets = Vec::with_capacity(scanned.len());
        for (repo, _) in scanned {
            let known = lock(&self.merge).common_dir(repo);
            let common = if let CommonDir::Known(dir) = known {
                dir
            } else {
                let (dir, answered) = ask_common_dir(&self.config.git, repo).await;
                // Only a git answer is kept; after a failed call the next refresh asks again.
                if answered {
                    lock(&self.merge).remember_common_dir(repo, dir.clone());
                }
                dir
            };
            targets.push((repo.clone(), common));
        }
        // The brief folders are listed and read off the async workers, as the database is.
        let merge = Arc::clone(&self.merge);
        let read = tokio::task::spawn_blocking(move || {
            let mut cache = lock(&merge);
            targets
                .iter()
                .flat_map(|(repo, common)| cache.read(repo, common.as_deref(), now))
                .collect::<Vec<_>>()
        })
        .await;
        read.unwrap_or_else(|error| {
            self.log("warn", &format!("merge-lane briefs read failed: {error}"));
            Vec::new()
        })
    }

    /// The open folder of every repo and checkout in view, keyed by `path_key`.
    async fn folder_tags(&self, scanned: &[(String, RepoScan)]) -> HashMap<String, String> {
        let mut paths: Vec<&str> = Vec::new();
        for (repo, scan) in scanned {
            paths.push(repo);
            if let RepoScan::Repo { worktrees } = scan {
                paths.extend(worktrees.iter().map(|worktree| worktree.path.as_str()));
            }
        }
        let mut seen = HashSet::new();
        let mut tags = HashMap::new();
        for target in paths.into_iter().filter(|target| seen.insert(*target)) {
            if let Some(folder) = self.workspace_for(target).await {
                tags.insert(path_key(target), folder);
            }
        }
        tags
    }

    // ── Git ──

    /// Starts a git read unless one is in flight or the cached scan is fresh; returns what to
    /// wait on for the read, if one runs.
    async fn refresh_git(
        self: &Arc<Self>,
        repo: &str,
        force: bool,
    ) -> Option<watch::Receiver<bool>> {
        if let Some(done) = self.join_read(repo, force) {
            return Some(done);
        }
        let busy = self.busy_repo_keys().await;
        let (sender, done) = watch::channel(false);
        let (key, normalized) = {
            let mut state = self.state();
            let entry = state.entry_for(repo);
            if let Some(running) = &entry.in_flight {
                if force {
                    entry.rerun = true;
                }
                return Some(running.clone());
            }
            let ttl = if busy.contains(&path_key(&entry.repo)) {
                GIT_REFRESH_MS
            } else {
                GIT_IDLE_REFRESH_MS
            };
            let fresh = entry.read_at.is_some_and(|at| now_ms() - at < ttl);
            if !force && fresh {
                return None;
            }
            entry.in_flight = Some(done.clone());
            (path_key(repo), entry.repo.clone())
        };
        tokio::spawn(Arc::clone(self).read_git(key, normalized, sender));
        Some(done)
    }

    fn join_read(&self, repo: &str, force: bool) -> Option<watch::Receiver<bool>> {
        let mut state = self.state();
        let entry = state.entry_for(repo);
        let running = entry.in_flight.clone()?;
        if force {
            entry.rerun = true;
        }
        Some(running)
    }

    async fn read_git(self: Arc<Self>, key: String, repo: String, done: watch::Sender<bool>) {
        loop {
            if let Some(entry) = self.state().git.get_mut(&key) {
                entry.rerun = false;
            }
            let scan = read_repo(&self.config.git, &repo).await;
            let rerun = self.state().git.get_mut(&key).is_some_and(|entry| {
                entry.scan = Some(scan);
                entry.rerun
            });
            if !rerun {
                break;
            }
        }
        if let Some(entry) = self.state().git.get_mut(&key) {
            entry.in_flight = None;
            // Failed reads count as read, so a broken repo waits a full interval before retrying.
            entry.read_at = Some(now_ms());
        }
        let _ = done.send(true);
        if self.is_active() {
            self.refresh_in_background();
        }
    }

    /// Repos an agent touched lately, re-read once per poll at most: one ledger query, no git.
    async fn busy_repo_keys(&self) -> Arc<HashSet<String>> {
        let now = now_ms();
        if let Some((at, keys)) = &self.state().busy
            && now - at < POLL_INTERVAL_MS
        {
            return Arc::clone(keys);
        }
        let since = format_time(now - GIT_BUSY_WINDOW_MS);
        let events = self
            .db(move |source| source.event_rows(&since))
            .await
            .unwrap_or_default();
        let keys: HashSet<String> = events
            .iter()
            .filter_map(|event| {
                event
                    .repo
                    .as_deref()
                    .filter(|repo| !repo.is_empty())
                    .map(path_key)
            })
            .collect();
        let keys = Arc::new(keys);
        self.state().busy = Some((now, Arc::clone(&keys)));
        keys
    }

    fn force_git_refresh(self: &Arc<Self>) {
        let repos: Vec<String> = self
            .state()
            .git
            .values()
            .map(|entry| entry.repo.clone())
            .collect();
        let inner = Arc::clone(self);
        tokio::spawn(async move {
            for repo in repos {
                inner.refresh_git(&repo, true).await;
            }
        });
    }

    // ── Overlap scans ──

    fn enqueue_if_due(self: &Arc<Self>, state: &mut State, repo: &str) {
        let key = path_key(repo);
        let record = state
            .overlaps
            .entry(key.clone())
            .or_insert_with(|| OverlapRecord::new(normalize_path(repo)));
        let recent = record
            .finished_ms
            .is_some_and(|finished| now_ms() - finished < OVERLAP_INTERVAL_MS);
        if state.overlap_current.as_deref() == Some(key.as_str())
            || state.overlap_queue.contains(&key)
            || recent
        {
            return;
        }
        state.overlap_queue.push_back(key);
        self.pump(state);
    }

    fn pump(self: &Arc<Self>, state: &mut State) {
        if state.overlap_current.is_some() {
            return;
        }
        let Some(key) = state.overlap_queue.pop_front() else {
            return;
        };
        let Some(record) = state.overlaps.get_mut(&key) else {
            return;
        };
        record.start(now_ms());
        let repo = record.scan.repo.clone();
        state.overlap_current = Some(key.clone());
        tokio::spawn(Arc::clone(self).run_scan(key, repo));
    }

    async fn run_scan(self: Arc<Self>, key: String, repo: String) {
        let args = [
            self.config.overlap_script.to_string_lossy().into_owned(),
            repo.clone(),
            "--json".to_owned(),
            "--base".to_owned(),
            OVERLAP_BASE.to_owned(),
            "--budget".to_owned(),
            OVERLAP_BUDGET_SECONDS.to_string(),
        ];
        let options = RunOptions {
            cwd: Some(Path::new(&repo)),
            timeout: OVERLAP_TIMEOUT,
            ok_codes: &[0, 1, 2],
            max_bytes: OVERLAP_MAX_BYTES,
            env: &[],
        };
        let outcome = parse_result(&run(&self.config.python, &args, &options).await);
        {
            let mut state = self.state();
            state.overlap_current = None;
            if let Some(record) = state.overlaps.get_mut(&key) {
                record.apply(outcome, now_ms());
            }
        }
        if self.is_active() {
            self.refresh_in_background();
        }
        let mut state = self.state();
        self.pump(&mut state);
    }

    // ── Members ──

    /// The one reader of activity.db.
    pub(crate) fn source(&self) -> Arc<Mutex<Source>> {
        Arc::clone(&self.source)
    }

    /// Where this ledger reads and what it runs (the projects tree reads the same database).
    pub(crate) fn config(&self) -> &LedgerConfig {
        &self.config
    }

    pub(crate) async fn get_view(self: &Arc<Self>) -> LedgerView {
        self.touch();
        self.refresh(true).await
    }

    pub(crate) async fn overlap_scans(
        self: &Arc<Self>,
        await_missing: bool,
    ) -> Vec<LedgerOverlapScan> {
        self.refresh(await_missing).await.overlaps
    }

    /// One repo's scan from the shared cache: a stale scan comes back at once while a refresh
    /// runs; only a never-read repo waits for its first read.
    pub(crate) async fn repo_scan(self: &Arc<Self>, repo: &str) -> RepoScan {
        let pending = self.refresh_git(repo, false).await;
        let unread = self.state().entry_for(repo).scan.is_none();
        if let (true, Some(done)) = (unread, pending) {
            wait(done).await;
        }
        self.state()
            .entry_for(repo)
            .scan
            .clone()
            .unwrap_or(RepoScan::NotRepo)
    }

    pub(crate) fn rescope(self: &Arc<Self>) {
        if self.is_active() {
            self.refresh_in_background();
        }
    }

    pub(crate) async fn timeline(
        self: &Arc<Self>,
        window_minutes: i64,
    ) -> pa_protocol::messages::LedgerTimeline {
        self.touch();
        let now = now_ms();
        let since = format_time(now - window_minutes.saturating_mul(60_000));
        let (events, sessions) = self
            .db(move |source| (source.event_rows(&since), source.session_rows()))
            .await
            .unwrap_or_default();
        let events = events.iter().filter_map(event_of).collect();
        timeline::build(window_minutes, now, events, &sessions, &spam_rule())
    }

    pub(crate) async fn file_diff(self: &Arc<Self>, worktree: &str, path: &str) -> DiffOutcome {
        self.touch();
        let known = known_worktrees(self.refresh(true).await);
        commands::file_diff(&self.config.git, worktree, path, &known).await
    }

    pub(crate) async fn file_history(self: &Arc<Self>, path: &str) -> Value {
        self.touch();
        let key = path_key(path);
        let since = format_time(now_ms() - DAY_MS * 7);
        let read = self
            .db(move |source| (source.file_history(&key, &since), source.status()))
            .await;
        let Some((entries, database)) = read else {
            return json!({ "entries": [], "reason": REASON_DB_UNREADABLE });
        };
        match database.state {
            LedgerDatabaseStatusState::Ok => json!({ "entries": entries }),
            LedgerDatabaseStatusState::Missing => {
                json!({ "entries": entries, "reason": REASON_DB_MISSING })
            }
            LedgerDatabaseStatusState::Unreadable => {
                json!({ "entries": entries, "reason": REASON_DB_UNREADABLE })
            }
        }
    }

    pub(crate) async fn coordination(self: &Arc<Self>, request_id: &str) -> Value {
        self.touch();
        let since = format_time(now_ms() - DAY_MS * 7);
        let rows = self
            .db(move |source| source.agent_message_rows(&since))
            .await
            .unwrap_or_default();
        let messages: Vec<LedgerAgentMessage> = rows.into_iter().map(agent_message).collect();
        let worktrees = known_worktrees(self.refresh(true).await);
        let handoffs = tokio::task::spawn_blocking(move || handoffs_of(&worktrees))
            .await
            .unwrap_or_default();
        json!({ "type": "ledgerCoordination", "requestId": request_id, "messages": messages, "handoffs": handoffs })
    }

    /// The statistics file as it is now; `refresh` starts one regeneration, never two at once.
    pub(crate) async fn tool_usage(self: &Arc<Self>, request_id: &str, refresh: bool) -> Value {
        self.touch();
        let start = {
            let mut state = self.state();
            let start = refresh && !state.tool_usage_running;
            if start {
                state.tool_usage_error.clear();
                state.tool_usage_running = true;
            }
            start
        };
        if start {
            tokio::spawn(Arc::clone(self).run_tool_usage());
        }
        let file = self.config.tool_usage_file.clone();
        let id = request_id.to_owned();
        let mut reply = tokio::task::spawn_blocking(move || tool_usage::read(&id, &file))
            .await
            .unwrap_or_else(|_| tool_usage::failure(request_id, REASON_TOOL_USAGE_FAILED));
        let state = self.state();
        // While the script runs, keep showing the previous statistics.
        if state.tool_usage_running {
            reply["running"] = Value::Bool(true);
        } else if !state.tool_usage_error.is_empty() {
            reply["ok"] = Value::Bool(false);
            reply["reason"] = Value::String(state.tool_usage_error.clone());
        }
        reply
    }

    async fn run_tool_usage(self: Arc<Self>) {
        let args = [self.config.tool_usage_script.to_string_lossy().into_owned()];
        let options = RunOptions {
            cwd: None,
            timeout: TOOL_USAGE_TIMEOUT,
            ok_codes: &[0],
            max_bytes: TOOL_USAGE_MAX_BYTES,
            env: &[],
        };
        let result = run(&self.config.python, &args, &options).await;
        let mut state = self.state();
        state.tool_usage_error = if result.ok {
            String::new()
        } else if result.timed_out {
            REASON_TOOL_USAGE_TIMEOUT.to_owned()
        } else {
            REASON_TOOL_USAGE_FAILED.to_owned()
        };
        state.tool_usage_running = false;
    }

    pub(crate) async fn send_message(
        self: &Arc<Self>,
        session_id: &str,
        text: &str,
    ) -> SendOutcome {
        self.touch();
        let mut who = self.config.python.clone();
        who.push(self.config.who_script.to_string_lossy().into_owned());
        let outcome = commands::send_message(&who, session_id, text).await;
        // As Node does after every attempt: a delivered message may have changed a checkout.
        self.force_git_refresh();
        self.refresh_in_background();
        outcome
    }
}

fn known_worktrees(view: LedgerView) -> Vec<LedgerWorktree> {
    view.repos
        .into_iter()
        .flat_map(|repo| repo.worktrees)
        .collect()
}

fn agent_message(row: NoticeRow) -> LedgerAgentMessage {
    LedgerAgentMessage {
        id: row.id,
        ts: row.ts,
        to_session: row.to_session,
        from_session: row.from_session,
        rel_key: row.rel_key,
        content: message_content(&row.content),
        delivered: row.delivered,
        from_kind: row.from_kind,
        from_cwd: row.from_cwd,
        to_kind: row.to_kind,
        to_cwd: row.to_cwd,
    }
}

fn handoffs_of(worktrees: &[LedgerWorktree]) -> Vec<LedgerHandoff> {
    worktrees
        .iter()
        .flat_map(|worktree| {
            read_handoff_files(&worktree.path)
                .into_iter()
                .map(|file| LedgerHandoff {
                    worktree: worktree.path.clone(),
                    branch: worktree.branch.clone(),
                    goal: handoff_section(&file.text, "Mục tiêu"),
                    status: handoff_section(&file.text, "Trạng thái"),
                    open_questions: handoff_section(&file.text, "Câu hỏi còn mở"),
                    path: file.path,
                    modified_at: file.modified_at,
                })
        })
        .collect()
}

/// Repos from the last day's events, newest first and capped, then the extra folders.
fn recent_repos(events: &[EventRow], extra: &[String]) -> Vec<String> {
    let mut keys = HashSet::new();
    let mut repos = Vec::new();
    let mut add = |raw: &str, repos: &mut Vec<String>| {
        let normalized = normalize_path(raw);
        if keys.insert(path_key(&normalized)) {
            repos.push(normalized);
        }
    };
    let mut spelled = HashSet::new();
    for event in events.iter().rev() {
        if repos.len() >= REPO_CAP {
            break;
        }
        if let Some(repo) = event.repo.as_deref().filter(|repo| !repo.is_empty())
            && spelled.insert(repo)
        {
            add(repo, &mut repos);
        }
    }
    for folder in extra {
        add(folder, &mut repos);
    }
    repos
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(repo: &str) -> EventRow {
        EventRow {
            repo: Some(repo.to_owned()),
            ..EventRow::default()
        }
    }

    #[test]
    fn recent_repos_should_be_newest_first_without_duplicates() {
        let events = [event("C:/a"), event("C:\\B"), event("c:/a/")];
        assert_eq!(
            recent_repos(&events, &["C:/b".to_owned(), "C:/x".to_owned()]),
            vec!["c:/a", "C:/B", "C:/x"]
        );
    }

    #[tokio::test]
    async fn merge_blocks_should_read_the_briefs_of_a_known_common_dir() {
        let common =
            std::env::temp_dir().join(format!("pa-ledger-svc-merge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&common);
        std::fs::create_dir_all(common.join("merge-lane")).unwrap();
        let now = now_ms();
        let stamp = format_time(now - 60_000)
            .replace(['-', ':'], "")
            .replace(' ', "-");
        std::fs::write(
            common
                .join("merge-lane")
                .join(format!("conflict-feat-{stamp}.md")),
            "# Xung dot khi rebase `feat` len main\n## a.ts\n",
        )
        .unwrap();
        let config = LedgerConfig {
            db: common.join("activity.db"),
            git: Git::new(vec!["git".to_owned()]),
            python: vec!["python".to_owned()],
            who_script: PathBuf::new(),
            overlap_script: PathBuf::new(),
            tool_usage_script: PathBuf::new(),
            tool_usage_file: PathBuf::new(),
            poll: Duration::from_secs(10),
        };
        let inner = Inner::new(Hub::default(), config);
        lock(&inner.merge).remember_common_dir("r", Some(common.clone()));
        let blocks = inner
            .merge_blocks(&[("r".to_owned(), RepoScan::NotRepo)], now)
            .await;
        std::fs::remove_dir_all(&common).unwrap();
        assert_eq!(
            blocks
                .iter()
                .map(|block| block.branch.as_str())
                .collect::<Vec<_>>(),
            ["feat"]
        );
    }

    /// TC-IO-03: each repo read that finishes asks for a refresh; together they make one.
    #[tokio::test]
    async fn refreshes_asked_together_should_run_once() {
        let config = LedgerConfig {
            db: std::env::temp_dir().join("pa-ledger-svc-none/activity.db"),
            git: Git::new(vec!["git".to_owned()]),
            python: vec!["python".to_owned()],
            who_script: PathBuf::new(),
            overlap_script: PathBuf::new(),
            tool_usage_script: PathBuf::new(),
            tool_usage_file: PathBuf::new(),
            poll: Duration::from_secs(10),
        };
        let inner = Inner::new(Hub::default(), config);
        for _ in 0..20 {
            inner.refresh_in_background();
        }
        tokio::time::sleep(COALESCE * 2).await;
        assert_eq!(inner.state().refresh_count, 1);
        inner.refresh_in_background();
        tokio::time::sleep(COALESCE * 2).await;
        assert_eq!(inner.state().refresh_count, 2);
    }

    /// TC-IO-08: the projects tree asks for the overlaps every few seconds; no view is built.
    #[tokio::test]
    async fn the_overlaps_should_be_read_without_building_the_view() {
        let config = LedgerConfig {
            db: std::env::temp_dir().join("pa-ledger-svc-none/activity.db"),
            git: Git::new(vec!["git".to_owned()]),
            python: vec!["python".to_owned()],
            who_script: PathBuf::new(),
            overlap_script: PathBuf::new(),
            tool_usage_script: PathBuf::new(),
            tool_usage_file: PathBuf::new(),
            poll: Duration::from_secs(10),
        };
        let inner = Inner::new(Hub::default(), config);
        assert_eq!(inner.overlaps_now().await.len(), 0);
        assert_eq!(inner.state().refresh_count, 0);
    }

    #[test]
    fn a_state_with_a_listener_should_be_active() {
        let state = State {
            watchers: 1,
            ..State::default()
        };
        assert!(state.active(0));
    }

    #[test]
    fn a_request_should_keep_the_state_active_for_the_window_only() {
        let state = State {
            last_request: Some(0),
            ..State::default()
        };
        assert!(state.active(ACTIVITY_WINDOW_MS - 1) && !state.active(ACTIVITY_WINDOW_MS));
    }
}
