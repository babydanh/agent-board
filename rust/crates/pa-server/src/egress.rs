//! What one connected `/ws` socket may receive: a port of
//! `server/src/company/egress.ts` (`CompanyClientGate`), both halves: the
//! privilege half (company-private types and terminal frames) and the folder /
//! view-mode half (folder-tagged state follows the active folder unless the
//! socket chose `all`).
//!
//! Scope: one gate per socket; [`TerminalLeases`] is one map per front door
//! (per server process), shared by every socket's gate, as Node's
//! `currentTerminalLeases`.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::Value;

/// Server messages that carry company-private state.
pub const COMPANY_PRIVATE_TYPES: [&str; 23] = [
    "companySnapshot",
    "companyStateChanged",
    "companyWorkItems",
    "companySquad",
    "companyCommandResult",
    "companyTextDelta",
    "companySessionLog",
    "companySessionInfo",
    "companyModelCatalog",
    "companyWorkspaces",
    "companyOmpSessions",
    "companyArtifactPage",
    "companyFileList",
    "companyFileRead",
    "companyAttachmentUploaded",
    "herdrAgents",
    "herdrScreen",
    "herdrInfo",
    "browserReaperStatus",
    "usageLimits",
    "usageHistory",
    "usageStats",
    "usageClaude",
];

/// Broadcasts a read-only socket may receive. Node lets every type outside
/// [`COMPANY_PRIVATE_TYPES`] reach an observer as office traffic; the Rust
/// board classifies each type it broadcasts instead, and a type in neither
/// list is withheld from read-only sockets (fail-closed, 3.10 decision 3).
/// Public: the office's own traffic (what an observer always saw). Ledger,
/// fleet, project, library and share state stays with privileged sockets
/// (Node sends ledger snapshots to privileged sockets only, `httpServer.ts:477-480`).
pub const PUBLIC_BROADCAST_TYPES: [&str; 19] = [
    "agentClosed",
    "agentContextUsage",
    "agentCreated",
    "agentDiagnostics",
    "agentStatus",
    "agentTeamInfo",
    "agentToolDone",
    "agentToolPermission",
    "agentToolPermissionClear",
    "agentToolsClear",
    "agentToolStart",
    "existingAgents",
    "layoutLoaded",
    "subagentClear",
    "subagentToolDone",
    "subagentToolPermission",
    "subagentToolStart",
    "terminalSessionClosed",
    "terminalSessionOpened",
];

/// Server messages bound to exactly one attached session.
pub const TERMINAL_SESSION_TYPES: [&str; 4] = [
    "terminalAttached",
    "terminalData",
    "terminalSnapshot",
    "terminalClosed",
];

/// Which folders a socket's company views cover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompanyViewMode {
    /// Every open folder.
    All,
    /// Only the active folder (the default).
    Folder,
}

/// Where the gate learns the active folder.
pub trait CompanyViewSource: Send + Sync {
    /// The active folder, or `None` when the process has none.
    fn active_path(&self) -> Option<String>;
}

/// A process without a folder registry: no active folder.
#[derive(Debug, Default)]
pub struct NoCompanyView;

impl CompanyViewSource for NoCompanyView {
    fn active_path(&self) -> Option<String> {
        None
    }
}

/// The current terminal lease per session id, shared by every gate of one front door.
pub type TerminalLeases = Arc<Mutex<HashMap<String, String>>>;

/// The per-socket egress gate (`CompanyClientGate`).
pub struct CompanyClientGate {
    privileged: bool,
    /// Leases this socket holds: session id to lease id.
    terminal_leases: HashMap<String, String>,
    current: TerminalLeases,
    view_source: Arc<dyn CompanyViewSource>,
    disposed: bool,
    view_mode: CompanyViewMode,
}

impl CompanyClientGate {
    /// A gate for one socket; `current` is the front door's lease map.
    #[must_use]
    pub fn new(
        privileged: bool,
        current: TerminalLeases,
        view_source: Arc<dyn CompanyViewSource>,
    ) -> Self {
        Self {
            privileged,
            terminal_leases: HashMap::new(),
            current,
            view_source,
            disposed: false,
            view_mode: CompanyViewMode::Folder,
        }
    }

    /// Which folders this socket's company views cover.
    #[must_use]
    pub fn company_view_mode(&self) -> CompanyViewMode {
        self.view_mode
    }

    /// Switches the company view.
    pub fn set_company_view(&mut self, mode: CompanyViewMode) {
        self.view_mode = mode;
    }

    /// True when this socket may receive company-private messages.
    #[must_use]
    pub fn is_privileged(&self) -> bool {
        self.privileged
    }

    fn current(&self) -> std::sync::MutexGuard<'_, HashMap<String, String>> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether this socket holds the current lease of `session_id` (and, when
    /// given, that exact lease).
    #[must_use]
    pub fn is_attached(&self, session_id: &str, lease_id: Option<&str>) -> bool {
        let Some(held) = self.terminal_leases.get(session_id) else {
            return false;
        };
        if self.current().get(session_id) != Some(held) {
            return false;
        }
        lease_id.is_none_or(|lease| lease == held)
    }

    /// Records a reply sent to this socket: `terminalAttached` grants the lease.
    pub fn observe_outbound(&mut self, message: &Value) {
        if message.get("type").and_then(Value::as_str) != Some("terminalAttached") {
            return;
        }
        let session = message.get("sessionId").and_then(Value::as_str);
        let lease = message.get("leaseId").and_then(Value::as_str);
        if let (Some(session), Some(lease)) = (session, lease) {
            self.grant(session, lease);
        }
    }

    /// Grants this socket the lease of a session's terminal.
    pub fn grant(&mut self, session_id: &str, lease_id: &str) {
        if self.disposed || session_id.is_empty() || lease_id.is_empty() {
            return;
        }
        self.terminal_leases
            .insert(session_id.to_owned(), lease_id.to_owned());
        self.current()
            .insert(session_id.to_owned(), lease_id.to_owned());
    }

    /// Gives a lease back; a stale lease id leaves a newer lease alone.
    pub fn release(&mut self, session_id: &str, lease_id: Option<&str>) {
        let Some(held) = self.terminal_leases.get(session_id).cloned() else {
            return;
        };
        if lease_id.is_some_and(|lease| lease != held) {
            return;
        }
        self.terminal_leases.remove(session_id);
        let mut current = self.current();
        if current.get(session_id) == Some(&held) {
            current.remove(session_id);
        }
    }

    /// The socket closed: every lease it holds goes back.
    pub fn dispose(&mut self) {
        if self.disposed {
            return;
        }
        self.disposed = true;
        let held: Vec<(String, String)> = self.terminal_leases.drain().collect();
        let mut current = self.current();
        for (session, lease) in held {
            if current.get(&session) == Some(&lease) {
                current.remove(&session);
            }
        }
    }

    /// True when this socket may receive `message` (a broadcast).
    #[must_use]
    pub fn allows_delivery(&self, message: &Value) -> bool {
        let Some(kind) = message.get("type").and_then(Value::as_str) else {
            return self.privileged; // unidentifiable: unclassified, so fail-closed
        };
        if TERMINAL_SESSION_TYPES.contains(&kind) {
            let session = message.get("sessionId").and_then(Value::as_str);
            return self.privileged && session.is_some_and(|s| self.is_attached(s, None));
        }
        if let Some(path) = message.get("workspacePath").and_then(Value::as_str) {
            // A folder-tagged message is that folder's company state, whatever its type.
            return self.privileged && self.shows_folder(path);
        }
        self.privileged || PUBLIC_BROADCAST_TYPES.contains(&kind)
    }

    fn shows_folder(&self, workspace_path: &str) -> bool {
        if self.view_mode == CompanyViewMode::All {
            return true;
        }
        self.view_source
            .active_path()
            .is_some_and(|active| path_key(&active) == path_key(workspace_path))
    }
}

/// `toPathKey`: the absolute, lexically normalised path, lower-cased on Windows.
#[must_use]
pub fn path_key(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    let absolute = std::path::absolute(Path::new(path)).unwrap_or_else(|_| PathBuf::from(path));
    let mut normal = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::ParentDir => {
                normal.pop();
            }
            Component::CurDir => {}
            other => normal.push(other.as_os_str()),
        }
    }
    let key = normal.to_string_lossy().into_owned();
    if cfg!(windows) {
        key.to_lowercase()
    } else {
        key
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    struct Active(Option<String>);
    impl CompanyViewSource for Active {
        fn active_path(&self) -> Option<String> {
            self.0.clone()
        }
    }

    fn gate(privileged: bool, leases: &TerminalLeases, active: Option<&str>) -> CompanyClientGate {
        CompanyClientGate::new(
            privileged,
            Arc::clone(leases),
            Arc::new(Active(active.map(str::to_owned))),
        )
    }

    /// TC-EGRESS-01 (unit half): a read-only socket gets no private type at all.
    #[test]
    fn read_only_socket_receives_no_private_type() {
        let leases = TerminalLeases::default();
        let read_only = gate(false, &leases, Some("C:/work"));
        for kind in COMPANY_PRIVATE_TYPES
            .iter()
            .chain(TERMINAL_SESSION_TYPES.iter())
        {
            let message = json!({ "type": kind, "sessionId": "s1" });
            assert!(
                !read_only.allows_delivery(&message),
                "{kind} leaked to a read-only socket"
            );
        }
        let tagged = json!({ "type": "agentCreated", "workspacePath": "C:/work" });
        assert!(
            !read_only.allows_delivery(&tagged),
            "folder-tagged state leaked"
        );
        assert!(read_only.allows_delivery(&json!({ "type": "agentCreated", "id": 1 })));
        // An untyped message is unclassified: withheld since decision 3 (3.10 b).
        assert!(!read_only.allows_delivery(&json!({ "id": 1 })));
    }

    #[test]
    fn privileged_socket_sees_company_state_of_its_view() {
        let leases = TerminalLeases::default();
        let mut privileged = gate(true, &leases, Some("C:/work"));
        assert!(privileged.allows_delivery(&json!({ "type": "companySnapshot" })));
        assert!(privileged.allows_delivery(&json!({ "type": "x", "workspacePath": "C:/work" })));
        assert!(!privileged.allows_delivery(&json!({ "type": "x", "workspacePath": "C:/other" })));
        privileged.set_company_view(CompanyViewMode::All);
        assert_eq!(privileged.company_view_mode(), CompanyViewMode::All);
        assert!(privileged.allows_delivery(&json!({ "type": "x", "workspacePath": "C:/other" })));
        let no_folder = gate(true, &leases, None);
        assert!(!no_folder.allows_delivery(&json!({ "type": "x", "workspacePath": "C:/work" })));
    }

    #[test]
    fn folder_match_uses_the_path_key() {
        let leases = TerminalLeases::default();
        let active = std::env::temp_dir().join("pa-egress").join("work");
        let spelled = active.join("..").join("work");
        let privileged = gate(true, &leases, Some(&active.to_string_lossy()));
        let message = json!({ "type": "x", "workspacePath": spelled.to_string_lossy() });
        assert!(privileged.allows_delivery(&message));
    }

    #[test]
    fn terminal_frames_reach_only_the_current_lease_holder() {
        let leases = TerminalLeases::default();
        let mut first = gate(true, &leases, None);
        let mut second = gate(true, &leases, None);
        let data = json!({ "type": "terminalData", "sessionId": "s1", "data": "x" });
        assert!(!first.allows_delivery(&data));
        first.observe_outbound(
            &json!({ "type": "terminalAttached", "sessionId": "s1", "leaseId": "l1" }),
        );
        assert!(first.allows_delivery(&data));
        assert!(first.is_attached("s1", Some("l1")));
        // A later attach elsewhere takes the lease: the first socket stops receiving.
        second.grant("s1", "l2");
        assert!(!first.allows_delivery(&data));
        assert!(second.allows_delivery(&data));
        // A stale release does not drop the newer lease.
        first.release("s1", Some("l1"));
        assert!(second.allows_delivery(&data));
        second.dispose();
        assert!(!second.allows_delivery(&data));
        second.grant("s1", "l3");
        assert!(
            !second.is_attached("s1", None),
            "a disposed gate never takes a lease again"
        );
    }

    #[test]
    fn read_only_socket_never_gets_terminal_frames_even_with_a_lease() {
        let leases = TerminalLeases::default();
        let mut read_only = gate(false, &leases, None);
        read_only.grant("s1", "l1");
        assert!(!read_only.allows_delivery(&json!({ "type": "terminalData", "sessionId": "s1" })));
    }
    #[test]
    fn a_read_only_socket_gets_only_classified_public_broadcasts() {
        let leases = TerminalLeases::default();
        let observer = gate(false, &leases, Some("C:/work"));
        // Decision 3 (3.10 b): a type in neither list is withheld (fail-closed).
        assert!(!observer.allows_delivery(&json!({ "type": "fleetSnapshot" })));
        assert!(!observer.allows_delivery(&json!({ "type": "brandNewBroadcast" })));
        assert!(!observer.allows_delivery(&json!({ "untyped": true })));
        let owner = gate(true, &leases, Some("C:/work"));
        assert!(owner.allows_delivery(&json!({ "type": "brandNewBroadcast" })));
    }

    /// TC-EGRESS-02: the types the 3.10 (b) company core now sends (work items, squad, the
    /// fleet / projects / ledger replies) never reach a read-only socket; the owner gets them.
    #[test]
    fn types_added_in_3_10_b_stay_with_privileged_sockets() {
        let leases = TerminalLeases::default();
        let observer = gate(false, &leases, Some("C:/work"));
        let owner = gate(true, &leases, Some("C:/work"));
        for kind in [
            "companyWorkItems",
            "companySquad",
            "companySquadLive",
            "fleetSnapshot",
            "fleetCommandResult",
            "projectTreeSnapshot",
            "projectCommandResult",
            "ledgerCommandResult",
            "ledgerTimeline",
            "ledgerOpenSpecFile",
            // Node sends ledger snapshots to privileged sockets only (`httpServer.ts:477-480`).
            "ledgerSnapshot",
            "ledgerOpenSpecSnapshot",
        ] {
            let message = json!({ "type": kind });
            assert!(
                !observer.allows_delivery(&message),
                "{kind} leaked to a read-only socket"
            );
            assert!(
                owner.allows_delivery(&message),
                "{kind} withheld from the owner"
            );
        }
    }
}
