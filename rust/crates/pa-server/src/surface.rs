//! What the Rust board adds in front of the company ingress (task 3.10 c): the legacy
//! terminal commands (`launchAgent`, `closeAgent`, the live terminals a reloaded page re-opens), the
//! share family, and the per-socket Project tree refresh of `httpServer.ts:410-497`.
//!
//! Scope: one [`Surface`] per board process. Per socket: its tree state (requested, a
//! pending refresh, the 10 s poll), dropped when the socket closes. Launched agent ids are per
//! process and never reused, as Node's `nextAgentId`.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use tokio::task::JoinHandle;

use crate::company::services::Services;
use crate::front_door::{BroadcastObserver, Hub};
use crate::ingress::{Ingress, Outbound, SocketInfo};
use crate::share::Shares;
use crate::terminals::{Spawn, Terminals};

/// `PROJECT_TREE_POLL_MS`: sessions change state without an event the board hears.
const PROJECT_TREE_POLL: Duration = Duration::from_secs(10);
/// The debounce of one socket's tree refresh.
const PROJECT_TREE_DEBOUNCE: Duration = Duration::from_millis(250);
/// The request id a refresh the board starts carries.
const REFRESH_REQUEST_ID: &str = "project-tree-refresh";
/// The provider the office launches (the claude provider's `buildLaunchCommand`).
const LAUNCH_PROGRAM: &str = "claude";

/// One socket's Project tree state.
struct Tree {
    socket: SocketInfo,
    out: Arc<dyn Outbound>,
    requested: bool,
    pending: bool,
    /// When the board last started a refresh of its own.
    refreshed: Option<Instant>,
    poll: Option<JoinHandle<()>>,
}

/// The broadcast slot the front door fills once it exists.
pub type HubSlot = Arc<OnceLock<Arc<Hub>>>;

/// The ingress the front door talks to under `--engine rust`.
pub struct Surface {
    inner: Arc<dyn Ingress>,
    terminals: Arc<Terminals>,
    shares: Arc<Shares>,
    hub: HubSlot,
    home: PathBuf,
    next_agent: AtomicI64,
    launched: Mutex<BTreeSet<i64>>,
    trees: Mutex<HashMap<String, Tree>>,
}

impl std::fmt::Debug for Surface {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Surface").finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn kind(msg: &Map<String, Value>) -> &str {
    msg.get("type").and_then(Value::as_str).unwrap_or_default()
}

/// The parts a [`Surface`] is built from.
pub struct SurfaceParts {
    /// The company ingress every other message goes to.
    pub inner: Arc<dyn Ingress>,
    /// The board's terminals.
    pub terminals: Arc<Terminals>,
    /// The share links.
    pub shares: Arc<Shares>,
    /// Where broadcasts go.
    pub hub: HubSlot,
    /// The home holding `.pixel-agents/config.json` (the permission posture).
    pub home: PathBuf,
    /// The services whose `herdr.agents` notifications refresh the tree.
    pub services: Arc<Services>,
}

impl Surface {
    /// The surface; `herdr.agents` schedules every shown tree.
    #[must_use]
    pub fn new(parts: SurfaceParts) -> Arc<Self> {
        let surface = Arc::new(Self {
            inner: parts.inner,
            terminals: parts.terminals,
            shares: parts.shares,
            hub: parts.hub,
            home: parts.home,
            next_agent: AtomicI64::new(1),
            launched: Mutex::default(),
            trees: Mutex::default(),
        });
        let weak = Arc::downgrade(&surface);
        parts.services.on(
            "herdr.agents",
            Arc::new(move |_: &Value| {
                if let Some(surface) = weak.upgrade() {
                    let ids: Vec<String> = lock(&surface.trees).keys().cloned().collect();
                    for id in ids {
                        surface.schedule_news(&id);
                    }
                }
            }),
        );
        surface
    }

    /// The hub observer: a `companyWorkspaces` broadcast refreshes every shown tree.
    #[must_use]
    pub fn broadcast_observer(self: &Arc<Self>) -> BroadcastObserver {
        let weak = Arc::downgrade(self);
        Arc::new(move |message: &Value| {
            if message["type"] == "companyWorkspaces"
                && let Some(surface) = weak.upgrade()
            {
                surface.schedule_all();
            }
        })
    }

    fn broadcast(&self, message: &Value) {
        if let Some(hub) = self.hub.get() {
            hub.broadcast(message);
        }
    }

    fn schedule_all(self: &Arc<Self>) {
        let ids: Vec<String> = lock(&self.trees).keys().cloned().collect();
        for id in ids {
            self.schedule(&id);
        }
    }

    /// News of sessions, which comes every few seconds while they work: a build runs over every
    /// checkout, so a tree younger than the poll stays.
    fn schedule_news(self: &Arc<Self>, socket_id: &str) {
        let is_fresh = lock(&self.trees)
            .get(socket_id)
            .and_then(|tree| tree.refreshed)
            .is_some_and(|at| at.elapsed() < PROJECT_TREE_POLL);
        if !is_fresh {
            self.schedule(socket_id);
        }
    }

    /// `scheduleProjectTree`: one refresh 250 ms out, only for a privileged socket that
    /// asked for the tree, and never two pending.
    fn schedule(self: &Arc<Self>, socket_id: &str) {
        {
            let mut trees = lock(&self.trees);
            let Some(tree) = trees.get_mut(socket_id) else {
                return;
            };
            if !tree.requested || !tree.socket.privileged || tree.pending {
                return;
            }
            tree.pending = true;
        }
        let weak = Arc::downgrade(self);
        let socket_id = socket_id.to_owned();
        tokio::spawn(async move {
            tokio::time::sleep(PROJECT_TREE_DEBOUNCE).await;
            let Some(surface) = weak.upgrade() else {
                return;
            };
            let target = {
                let mut trees = lock(&surface.trees);
                trees.get_mut(&socket_id).map(|tree| {
                    tree.pending = false;
                    tree.refreshed = Some(Instant::now());
                    (tree.socket.clone(), Arc::clone(&tree.out))
                })
            };
            if let Some((socket, out)) = target {
                let refresh =
                    json!({ "type": "projectTreeRequest", "requestId": REFRESH_REQUEST_ID });
                if let Some(msg) = refresh.as_object() {
                    surface.inner.handle(&socket, msg, &out);
                }
            }
        });
    }

    /// The first `projectTreeRequest` of a socket starts its 10 s poll.
    fn tree_requested(self: &Arc<Self>, socket_id: &str) {
        let mut trees = lock(&self.trees);
        let Some(tree) = trees.get_mut(socket_id) else {
            return;
        };
        // A read-only socket never gets a refresh (`scheduleProjectTree`, httpServer.ts:422).
        if tree.requested || !tree.socket.privileged {
            return;
        }
        tree.requested = true;
        let weak: Weak<Self> = Arc::downgrade(self);
        let id = socket_id.to_owned();
        tree.poll = Some(tokio::spawn(async move {
            let mut tick = tokio::time::interval(PROJECT_TREE_POLL);
            tick.tick().await;
            loop {
                tick.tick().await;
                let Some(surface) = weak.upgrade() else {
                    return;
                };
                surface.schedule(&id);
            }
        }));
    }

    /// `standalone.bypassPermissions` of the shared config (default off).
    fn bypass_permissions(&self) -> bool {
        let path = crate::company::config::config_path(&self.home);
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|config| config["standalone"]["bypassPermissions"].as_bool())
            .unwrap_or(false)
    }

    /// `launchStandaloneAgent` (`standaloneAgentLauncher.ts:57-170`): claude in a board PTY.
    fn launch(self: &Arc<Self>, msg: &Map<String, Value>) {
        if !self.terminals.is_available() {
            eprintln!(
                "[Pixel Agents] Terminal: cannot launch -- Terminal disabled with --no-terminal."
            );
            return;
        }
        let cwd = match msg.get("directoryPath").and_then(Value::as_str) {
            Some(path) => path.to_owned(),
            None => std::env::current_dir()
                .map_or_else(|_| String::new(), |d| d.to_string_lossy().into_owned()),
        };
        let Ok(session_id) = crate::discovery::random_uuid() else {
            eprintln!("[Pixel Agents] Terminal: spawn failed: no session id");
            return;
        };
        let mut args = vec!["--session-id".to_owned(), session_id];
        if self.bypass_permissions() {
            args.push("--dangerously-skip-permissions".to_owned());
        }
        let id = self.next_agent.fetch_add(1, Ordering::Relaxed);
        let spawn = Spawn {
            id,
            file: LAUNCH_PROGRAM.to_owned(),
            args,
            cwd: cwd.clone(),
            env: vec![("PWD".to_owned(), cwd.clone())],
        };
        let Some(session) = self.terminals.create(&spawn) else {
            return;
        };
        lock(&self.launched).insert(id);
        println!("[Pixel Agents] Terminal: Agent {id} - spawned {LAUNCH_PROGRAM} in {cwd}");
        self.broadcast(&json!({ "type": "terminalSessionOpened", "agentId": id }));
        let weak = Arc::downgrade(self);
        session.on_exit(move |code| {
            println!("[Pixel Agents] Terminal: Agent {id} - exited (code {code})");
            if let Some(surface) = weak.upgrade() {
                lock(&surface.launched).remove(&id);
                surface.broadcast(
                    &json!({ "type": "terminalSessionClosed", "agentId": id, "exitCode": code }),
                );
            }
        });
    }

    /// `closeAgent`: kills a terminal this board launched (a cloud terminal is no agent).
    fn close(&self, msg: &Map<String, Value>) {
        let Some(id) = msg.get("id").and_then(Value::as_i64) else {
            return;
        };
        if lock(&self.launched).contains(&id) {
            self.terminals.dispose(id);
        }
    }

    /// Step 9 of the handshake: a privileged page re-opens the drawer tab of each live terminal.
    fn announce_terminals(&self, out: &Arc<dyn Outbound>) {
        let ids: Vec<i64> = lock(&self.launched).iter().copied().collect();
        for id in ids.into_iter().filter(|id| self.terminals.has(*id)) {
            out.reply(json!({ "type": "terminalSessionOpened", "agentId": id }));
        }
    }
}

/// The socket's own sender as the ledger sees it: a snapshot it pushes is news for the tree.
struct LedgerOut {
    out: Arc<dyn Outbound>,
    surface: Weak<Surface>,
    socket_id: String,
}

impl Outbound for LedgerOut {
    fn reply(&self, message: Value) {
        self.reply_ref(&message);
    }

    fn reply_ref(&self, message: &Value) {
        self.out.reply_ref(message);
        if let Some(surface) = self.surface.upgrade() {
            surface.schedule_news(&self.socket_id);
        }
    }

    fn set_company_view(&self, mode: crate::egress::CompanyViewMode) {
        self.out.set_company_view(mode);
    }

    fn company_view(&self) -> crate::egress::CompanyViewMode {
        self.out.company_view()
    }
}

/// The ingress half; `Ingress` takes `&self`, so the surface is held by an `Arc`.
pub struct SurfaceIngress(pub Arc<Surface>);

impl Ingress for SurfaceIngress {
    fn handle(&self, socket: &SocketInfo, msg: &Map<String, Value>, out: &Arc<dyn Outbound>) {
        let surface = &self.0;
        let kind = kind(msg);
        if kind == "projectTreeRequest" {
            surface.tree_requested(&socket.socket_id);
        }
        // Read-only sockets get the inner refusals; these commands need the token.
        if socket.privileged {
            match kind {
                "launchAgent" => return surface.launch(msg),
                "closeAgent" => return surface.close(msg),
                "shareCreate" | "shareRevoke" | "shareListRequest" => {
                    if let Some(reply) = surface.shares.handle(msg, true) {
                        out.reply(reply);
                    }
                    return;
                }
                _ => {}
            }
        }
        surface.inner.handle(socket, msg, out);
        if kind == "webviewReady" && socket.privileged && surface.terminals.is_available() {
            surface.announce_terminals(out);
        }
    }

    fn socket_opened(&self, socket: &SocketInfo, out: &Arc<dyn Outbound>) {
        let surface = &self.0;
        lock(&surface.trees).insert(
            socket.socket_id.clone(),
            Tree {
                socket: socket.clone(),
                out: Arc::clone(out),
                requested: false,
                pending: false,
                refreshed: None,
                poll: None,
            },
        );
        let observed: Arc<dyn Outbound> = Arc::new(LedgerOut {
            out: Arc::clone(out),
            surface: Arc::downgrade(surface),
            socket_id: socket.socket_id.clone(),
        });
        surface.inner.socket_opened(socket, &observed);
    }

    fn socket_closed(&self, socket_id: &str) {
        if let Some(tree) = lock(&self.0.trees).remove(socket_id)
            && let Some(poll) = tree.poll
        {
            poll.abort();
        }
        self.0.inner.socket_closed(socket_id);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    /// What reached the company ingress, by socket.
    #[derive(Default)]
    struct Inner(Mutex<Vec<(String, Value)>>);

    impl Ingress for Inner {
        fn handle(&self, socket: &SocketInfo, msg: &Map<String, Value>, _out: &Arc<dyn Outbound>) {
            lock(&self.0).push((socket.socket_id.clone(), Value::Object(msg.clone())));
        }
    }

    #[derive(Default)]
    struct Out(Mutex<Vec<Value>>);

    impl Outbound for Out {
        fn reply(&self, message: Value) {
            lock(&self.0).push(message);
        }
    }

    async fn surface(inner: Arc<Inner>) -> Arc<Surface> {
        let services = Arc::new(
            Services::start(
                "terminal",
                &pa_services::Settings::default(),
                pa_rpc::Registry::new(),
            )
            .await
            .expect("services"),
        );
        let terminals = Terminals::new(Arc::clone(&services), false);
        let herdr = Arc::new(Mutex::new((0, json!({}))));
        let shares = Shares::new(Arc::clone(&terminals), Arc::clone(&services), herdr);
        Surface::new(SurfaceParts {
            inner,
            terminals,
            shares,
            hub: HubSlot::default(),
            home: std::env::temp_dir(),
            services,
        })
    }

    fn msg(value: &Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap_or_default()
    }

    /// TC-PROJ-TREE-01: a shown tree refreshes once per burst, only on a privileged socket that
    /// asked for it; a closed socket gets none.
    #[tokio::test]
    async fn a_burst_of_changes_refreshes_each_shown_tree_once() {
        let inner = Arc::new(Inner::default());
        let surface = surface(Arc::clone(&inner) as Arc<Inner>).await;
        let ingress = SurfaceIngress(Arc::clone(&surface));
        let out: Arc<dyn Outbound> = Arc::new(Out::default());
        let sockets = [("p", true), ("r", false), ("idle", true)];
        for (id, privileged) in sockets {
            ingress.socket_opened(
                &SocketInfo {
                    socket_id: id.to_owned(),
                    privileged,
                },
                &out,
            );
        }
        for (id, privileged) in &sockets[..2] {
            let socket = SocketInfo {
                socket_id: (*id).to_owned(),
                privileged: *privileged,
            };
            ingress.handle(
                &socket,
                &msg(&json!({ "type": "projectTreeRequest", "requestId": "r1" })),
                &out,
            );
        }
        let observer = surface.broadcast_observer();
        for _ in 0..3 {
            observer(&json!({ "type": "companyWorkspaces" }));
        }
        observer(&json!({ "type": "companySnapshot" }));
        tokio::time::sleep(PROJECT_TREE_DEBOUNCE * 2).await;
        let refreshes: Vec<String> = lock(&inner.0)
            .iter()
            .filter(|(_, m)| m["requestId"] == REFRESH_REQUEST_ID)
            .map(|(id, _)| id.clone())
            .collect();
        assert_eq!(refreshes, ["p"]);
        ingress.socket_closed("p");
        observer(&json!({ "type": "companyWorkspaces" }));
        tokio::time::sleep(PROJECT_TREE_DEBOUNCE * 2).await;
        assert_eq!(
            lock(&inner.0)
                .iter()
                .filter(|(_, m)| m["requestId"] == REFRESH_REQUEST_ID)
                .count(),
            1
        );
    }

    /// TC-RAM-SERVER-02: the snapshot every socket shares reaches each one uncopied, and still
    /// refreshes the tree it shows.
    #[tokio::test]
    async fn a_shared_snapshot_is_handed_on_by_reference_and_refreshes_the_tree() {
        #[derive(Default)]
        struct ByRef(Mutex<usize>);
        impl Outbound for ByRef {
            fn reply(&self, _message: Value) {}
            fn reply_ref(&self, _message: &Value) {
                *lock(&self.0) += 1;
            }
        }
        let inner = Arc::new(Inner::default());
        let surface = surface(Arc::clone(&inner)).await;
        let ingress = SurfaceIngress(Arc::clone(&surface));
        let sink = Arc::new(ByRef::default());
        let out: Arc<dyn Outbound> = sink.clone();
        let socket = SocketInfo {
            socket_id: "p".to_owned(),
            privileged: true,
        };
        ingress.socket_opened(&socket, &out);
        ingress.handle(
            &socket,
            &msg(&json!({ "type": "projectTreeRequest", "requestId": "r1" })),
            &out,
        );
        let ledger_out = LedgerOut {
            out,
            surface: Arc::downgrade(&surface),
            socket_id: socket.socket_id,
        };
        ledger_out.reply_ref(&json!({ "type": "ledgerSnapshot" }));
        tokio::time::sleep(PROJECT_TREE_DEBOUNCE * 2).await;
        let refreshed = lock(&inner.0)
            .iter()
            .any(|(_, m)| m["requestId"] == REFRESH_REQUEST_ID);
        assert_eq!((*lock(&sink.0), refreshed), (1, true));
    }

    /// TC-PROJ-TREE-02: sessions at work tell of themselves every few seconds; the tree is built
    /// again for them once in a poll, and at once for a change the user made.
    #[tokio::test]
    async fn news_of_sessions_refreshes_the_tree_no_more_often_than_the_poll() {
        let inner = Arc::new(Inner::default());
        let surface = surface(Arc::clone(&inner)).await;
        let ingress = SurfaceIngress(Arc::clone(&surface));
        let out: Arc<dyn Outbound> = Arc::new(Out::default());
        let socket = SocketInfo {
            socket_id: "p".to_owned(),
            privileged: true,
        };
        ingress.socket_opened(&socket, &out);
        ingress.handle(
            &socket,
            &msg(&json!({ "type": "projectTreeRequest", "requestId": "r1" })),
            &out,
        );
        let refreshes = || {
            lock(&inner.0)
                .iter()
                .filter(|(_, m)| m["requestId"] == REFRESH_REQUEST_ID)
                .count()
        };
        let ledger_out = LedgerOut {
            out,
            surface: Arc::downgrade(&surface),
            socket_id: socket.socket_id,
        };
        for _ in 0..3 {
            ledger_out.reply_ref(&json!({ "type": "ledgerSnapshot" }));
            tokio::time::sleep(PROJECT_TREE_DEBOUNCE * 2).await;
        }
        assert_eq!(refreshes(), 1);
        surface.broadcast_observer()(&json!({ "type": "companyWorkspaces" }));
        tokio::time::sleep(PROJECT_TREE_DEBOUNCE * 2).await;
        assert_eq!(refreshes(), 2);
    }

    /// A read-only socket never gets a tree refresh (`scheduleProjectTree` returns for it,
    /// httpServer.ts:421-422), so its `projectTreeRequest` starts no poll task.
    #[tokio::test]
    async fn a_read_only_tree_request_starts_no_poll() {
        let surface = surface(Arc::new(Inner::default())).await;
        let ingress = SurfaceIngress(Arc::clone(&surface));
        let out: Arc<dyn Outbound> = Arc::new(Out::default());
        for (id, privileged) in [("p", true), ("r", false)] {
            let socket = SocketInfo {
                socket_id: id.to_owned(),
                privileged,
            };
            ingress.socket_opened(&socket, &out);
            ingress.handle(
                &socket,
                &msg(&json!({ "type": "projectTreeRequest", "requestId": "r1" })),
                &out,
            );
        }
        let trees = lock(&surface.trees);
        assert!(trees["p"].poll.is_some());
        assert!(trees["r"].poll.is_none());
    }

    /// The terminal and share commands need the token; a read-only socket's go to the company
    /// ingress, which refuses them.
    #[tokio::test]
    async fn privileged_commands_stop_here_and_read_only_ones_go_on() {
        let inner = Arc::new(Inner::default());
        let surface = surface(Arc::clone(&inner) as Arc<Inner>).await;
        let ingress = SurfaceIngress(surface);
        let out = Arc::new(Out::default());
        let dyn_out: Arc<dyn Outbound> = Arc::clone(&out) as Arc<dyn Outbound>;
        let tokened = SocketInfo {
            socket_id: "t".to_owned(),
            privileged: true,
        };
        let observer = SocketInfo {
            socket_id: "o".to_owned(),
            privileged: false,
        };
        for socket in [&tokened, &observer] {
            ingress.handle(
                socket,
                &msg(&json!({ "type": "shareListRequest", "requestId": "r" })),
                &dyn_out,
            );
            ingress.handle(socket, &msg(&json!({ "type": "launchAgent" })), &dyn_out);
        }
        let reached: Vec<String> = lock(&inner.0).iter().map(|(id, _)| id.clone()).collect();
        assert_eq!(reached, ["o", "o"]);
        assert_eq!(
            lock(&out.0)[0],
            json!({ "type": "shareResult", "requestId": "r", "ok": true, "shares": [] })
        );
    }
}
