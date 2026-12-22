//! Ingress under `--engine rust`, part (a) of task 3.10: the privilege tier
//! of every client message (design §6b) and a correlated answer for every
//! command family the front door does not run yet.
//!
//! An unprivileged socket gets Node's own refusals (`clientCommands.ts`,
//! `ledger/handler.ts`, `fleet/handler.ts`, `share/handler.ts`,
//! `projects/handler.ts`); a privileged one gets the family's failure reply
//! with [`PENDING_REASON`] until parts (b) and (c) port the dispatcher, so no
//! UI spinner waits forever. `webviewReady` answers the two tier messages
//! (`officeAccess`, `terminalAvailability`); the rest of that handshake is
//! part (b). Legacy office messages are logged once and dropped (decision D2).
//!
//! Scope: one [`PendingIngress`] per front door; replies go to the socket that
//! asked.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Map, Value, json};

/// Correlation id for a command that carries none (Node's `FALLBACK_REQUEST_ID`).
pub const FALLBACK_REQUEST_ID: &str = "00000000-0000-4000-8000-000000000000";
/// `errorCode` of a company command the Rust engine does not run yet.
pub const PENDING_CODE: &str = "engine_rust_pending";
/// Reason of every command the Rust engine does not run yet.
pub const PENDING_REASON: &str =
    "Lệnh này chưa chạy trên engine rust (task 3.10 b/c); chạy board với --engine node.";

/// Where a reply goes: the socket that sent the message. Shared, so a
/// command that answers later (an async family) keeps its socket's sender.
pub trait Outbound: Send + Sync {
    /// Sends one reply to this socket (no egress filter, as Node's direct replies).
    fn reply(&self, message: Value);
    /// Sends one reply that other sockets get too, read from the shared message: a sink that
    /// writes text needs no copy of a big one, and a wrapper hands it on.
    fn reply_ref(&self, message: &Value) {
        self.reply(message.clone());
    }
    /// Switches the socket's company view (`companyViewMode`); a sink without a gate ignores it.
    fn set_company_view(&self, _mode: crate::egress::CompanyViewMode) {}
    /// The socket's company view; `Folder` (Node's default) for a sink without a gate.
    fn company_view(&self) -> crate::egress::CompanyViewMode {
        crate::egress::CompanyViewMode::Folder
    }
    /// An attach granted `lease_id` on `session_id` (`onTerminalAttached`): the socket's egress
    /// lease moves to it; a sink without a gate ignores it.
    fn terminal_attached(&self, _session_id: &str, _lease_id: &str) {}
    /// A detach of `session_id` with `lease_id` went through (`onTerminalDetached`): the
    /// socket's egress lease goes back; a sink without a gate ignores it.
    fn terminal_detached(&self, _session_id: &str, _lease_id: &str) {}
}

/// The socket a message came from.
#[derive(Debug, Clone)]
pub struct SocketInfo {
    /// Unique per `/ws` connection.
    pub socket_id: String,
    /// The handshake's privilege verdict.
    pub privileged: bool,
}

/// What the front door does with one client message.
pub trait Ingress: Send + Sync {
    /// Handles one parsed client message (a JSON object).
    fn handle(&self, socket: &SocketInfo, msg: &Map<String, Value>, out: &Arc<dyn Outbound>);
    /// A socket opened, before its first message (Node's per-connection subscriptions).
    fn socket_opened(&self, _socket: &SocketInfo, _out: &Arc<dyn Outbound>) {}
    /// The socket closed: forget its per-socket state.
    fn socket_closed(&self, _socket_id: &str) {}
}

/// `TERMINAL_REQUIRES_TOKEN_REASON` (`constants.ts`).
pub const TERMINAL_REQUIRES_TOKEN_REASON: &str = "Open the URL the CLI printed (with its ?token=), at localhost or a name passed with --allowed-host, to launch agents from this browser.";

const COMPANY_FORBIDDEN: &str = "Kết nối này không được phép chạy lệnh công ty.";
const LEDGER_READ_ONLY: &str = "Kết nối này chỉ xem được; không gửi được lệnh cây git.";
const FLEET_READ_ONLY: &str = "Kết nối chỉ đọc không được phép xem Cloud.";
const SHARE_READ_ONLY: &str = "Kết nối chỉ đọc không được phép share session.";
const PROJECT_READ_ONLY: &str = "Chỉ kết nối được cấp quyền mới được quản lý Project.";

/// `COMPANY_COMMAND_TYPES` of `company/clientCommands.ts` (herdr, folder, usage
/// and terminal commands included).
const COMPANY_TYPES: [&str; 62] = [
    "companySnapshotRequest",
    "herdrRead",
    "herdrPrompt",
    "herdrKeys",
    "herdrFocus",
    "herdrRename",
    "herdrClose",
    "herdrInfoRequest",
    "herdrWake",
    "herdrWatch",
    "companyPromptSubmit",
    "companyContractDecision",
    "companyQuestionAnswer",
    "companySessionControl",
    "companySessionRename",
    "companySessionInfoRequest",
    "companyPromptCancel",
    "companyOmpSessionsRequest",
    "companySessionResume",
    "companyChatNew",
    "companySettingsUpdate",
    "companyModelCatalogRequest",
    "companyArtifactRequest",
    "companyFileListRequest",
    "companyFileReadRequest",
    "companySessionLogRequest",
    "companyAttachmentUpload",
    "companyWorkspaceOpen",
    "companyWorkItemCreate",
    "companyWorkItemAssign",
    "companyWorkItemFollowUp",
    "companyWorkItemMark",
    "companyWorkItemCancel",
    "companyWorkItemDependencies",
    "companyWorkItemJudge",
    "companyWorkItemCleanWorktree",
    "companyWorkItemCloudPush",
    "companyWorkItemCloudPull",
    "companyCloudIssueClose",
    "companySquadSettingsSet",
    "companySquadRequest",
    "companySquadApprove",
    "companySquadDismiss",
    "companySquadCancel",
    "companySquadRemove",
    "companySquadRetry",
    "companySquadReply",
    "companySquadClose",
    "companySquadClaudeCheck",
    "companyAgentRoleSet",
    "companyFolderPick",
    "companyFolderName",
    "companyFolderForget",
    "usageLimitsRequest",
    "usageHistoryRequest",
    "usageStatsRequest",
    "usageClaudeRequest",
    "companyViewMode",
    "terminalAttach",
    "terminalInput",
    "terminalResize",
    "terminalDetach",
];
const LIBRARY_TYPES: [&str; 8] = [
    "librarySnapshotRequest",
    "libraryClaudeRoleSet",
    "librarySkillModeSet",
    "librarySkillPreviewRequest",
    "libraryStorageSearchRequest",
    "libraryWorkItemRestore",
    "libraryAccountLogin",
    "libraryMcpCheckRequest",
];
pub(crate) const LEDGER_TYPES: [&str; 9] = [
    "ledgerViewRequest",
    "ledgerOpenSpecRequest",
    "ledgerOpenSpecFileRequest",
    "ledgerTimelineRequest",
    "ledgerFileDiffRequest",
    "ledgerFileHistoryRequest",
    "ledgerCoordinationRequest",
    "ledgerToolUsageRequest",
    "ledgerSendMessage",
];
pub(crate) const FLEET_TYPES: [&str; 16] = [
    "fleetRequest",
    "fleetTerminalOpen",
    "fleetTaskCreate",
    "fleetTaskClean",
    "fleetMachineWake",
    "fleetLavishOpen",
    "fleetLavishDelete",
    "fleetSessionRestart",
    "fleetDiffRequest",
    "fleetHistoryRequest",
    "fleetCloudCommentSend",
    "fleetBranchAction",
    "fleetCommandQueue",
    "fleetCommandHistoryRequest",
    "fleetCleanupPlanRequest",
    "fleetCleanupStart",
];
const SHARE_TYPES: [&str; 3] = ["shareCreate", "shareRevoke", "shareListRequest"];
pub(crate) const PROJECT_TYPES: [&str; 17] = [
    "projectTreeRequest",
    "projectNodeCreate",
    "projectNodeUpdate",
    "projectNodeDelete",
    "projectNodeMove",
    "projectDiffRequest",
    "projectComment",
    "projectSettingsRequest",
    "projectSettingsSet",
    "projectSettingsClear",
    "projectSessionStart",
    "projectSessionStop",
    "projectSessionWake",
    "projectStoppedRequest",
    "projectImageSave",
    "projectMergePreviewRequest",
    "projectBranchCompareRequest",
];

/// Distinct message types logged once each before the log goes quiet.
const MAX_REPORTED_TYPES: usize = 256;
/// What a client-sent type that is not a plain name is logged as.
const INVALID_TYPE: &str = "<invalid type>";

/// A client-sent `type` as it may reach the log: a plain name of at most 64
/// characters, else [`INVALID_TYPE`] (no control sequences, no megabyte lines).
#[must_use]
pub fn loggable_type(kind: &str) -> &str {
    let plain = (1..=64).contains(&kind.len())
        && kind.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    if plain { kind } else { INVALID_TYPE }
}

/// The message families with their own correlated result type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    Company,
    Library,
    Ledger,
    Fleet,
    Share,
    Project,
}

/// True for the types `handleCompanyCommand` owns (`COMPANY_COMMAND_TYPES`).
#[must_use]
pub fn is_company_type(kind: &str) -> bool {
    COMPANY_TYPES.contains(&kind)
}

fn family_of(kind: &str) -> Option<Family> {
    let families: [(&[&str], Family); 6] = [
        (&COMPANY_TYPES, Family::Company),
        (&LIBRARY_TYPES, Family::Library),
        (&LEDGER_TYPES, Family::Ledger),
        (&FLEET_TYPES, Family::Fleet),
        (&SHARE_TYPES, Family::Share),
        (&PROJECT_TYPES, Family::Project),
    ];
    families
        .iter()
        .find(|(types, _)| types.contains(&kind))
        .map(|(_, family)| *family)
}

fn text<'a>(msg: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    msg.get(key).and_then(Value::as_str)
}

/// `requestId`, or a nested `prompt`/`answer` one (`requestIdOf`), else the fallback.
fn company_request_id(msg: &Map<String, Value>) -> String {
    let nested = msg.get("prompt").or_else(|| msg.get("answer"));
    text(msg, "requestId")
        .or_else(|| {
            nested
                .and_then(|n| n.get("requestId"))
                .and_then(Value::as_str)
        })
        .unwrap_or(FALLBACK_REQUEST_ID)
        .to_owned()
}

fn request_id(msg: &Map<String, Value>) -> String {
    text(msg, "requestId")
        .unwrap_or(FALLBACK_REQUEST_ID)
        .to_owned()
}

fn company_fail(msg: &Map<String, Value>, code: &str, message: &str) -> Value {
    json!({ "type": "companyCommandResult", "requestId": company_request_id(msg), "ok": false, "errorCode": code, "message": message })
}

/// `projectCommandResult`'s `command` for a request type (`commandFor`).
fn project_command(kind: &str) -> &'static str {
    match kind {
        "projectNodeCreate" => "create",
        "projectNodeUpdate" => "update",
        "projectNodeDelete" => "delete",
        "projectNodeMove" => "move",
        "projectComment" => "comment",
        "projectSettingsClear" => "settingsClear",
        "projectSessionStop" => "stop",
        "projectSessionWake" => "wake",
        "projectImageSave" => "imageSave",
        _ => "settingsSet",
    }
}

fn project_result(rid: &str, command: &str, reason: &str, node_id: Option<&str>) -> Value {
    let mut reply = json!({ "type": "projectCommandResult", "requestId": rid, "command": command, "ok": false, "reason": reason });
    if let Some(node) = node_id {
        reply["nodeId"] = json!(node);
    }
    reply
}

/// The project family's special failure shapes shared by refusals and failures.
fn project_special(msg: &Map<String, Value>, kind: &str, rid: &str, reason: &str) -> Option<Value> {
    let field = |key: &str| text(msg, key).unwrap_or("").to_owned();
    match kind {
        "projectMergePreviewRequest" => Some(json!({
            "type": "projectMergePreviewResult", "requestId": rid, "repo": field("repo"),
            "branchA": field("branchA"), "branchB": field("branchB"), "clean": false, "conflicts": [], "reason": reason,
        })),
        "projectBranchCompareRequest" => {
            let side = |branch: String| json!({ "branch": branch, "head": "", "lastCommitAt": null, "lastCommitSubject": null, "dirtyFiles": [] });
            Some(json!({
                "type": "projectBranchCompare", "requestId": rid, "repo": field("repo"), "branchA": field("branchA"),
                "branchB": field("branchB"), "a": side(field("branchA")), "b": side(field("branchB")),
                "mergeBase": null, "onlyA": [], "onlyB": [], "commitsTruncated": false, "files": [],
                "mergeClean": false, "conflicts": [], "reason": reason,
            }))
        }
        "projectStoppedRequest" => Some(
            json!({ "type": "projectStoppedPage", "requestId": rid, "ok": false, "reason": reason, "items": [], "total": 0 }),
        ),
        _ => None,
    }
}

/// `projectRequestFailure` of `projects/handler.ts` with `reason`.
fn project_failure(msg: &Map<String, Value>, kind: &str, rid: &str, reason: &str) -> Value {
    if let Some(reply) = project_special(msg, kind, rid, reason) {
        return reply;
    }
    match kind {
        "projectTreeRequest" => project_result(rid, "create", reason, None),
        "projectSessionStart" => {
            json!({ "type": "projectSessionStartResult", "requestId": rid, "ok": false, "reason": reason })
        }
        "projectSettingsRequest" => {
            let mut reply =
                json!({ "type": "projectSettings", "requestId": rid, "values": {}, "sources": {} });
            if let Some(node) = text(msg, "nodeId") {
                reply["nodeId"] = json!(node);
            }
            reply
        }
        "projectDiffRequest" => {
            let scope = text(msg, "scope")
                .filter(|s| ["uncommitted", "branch", "commit", "compare"].contains(s))
                .unwrap_or("uncommitted");
            json!({ "type": "projectDiff", "requestId": rid, "checkout": text(msg, "checkout").unwrap_or(""), "scope": scope, "sha": "", "files": [], "truncated": false, "reason": reason })
        }
        _ => project_result(rid, project_command(kind), reason, text(msg, "nodeId")),
    }
}

/// `safeReason` of `projects/handler.ts`.
fn project_safe_reason(kind: &str) -> &'static str {
    match kind {
        "projectNodeCreate" => "Không thể tạo nút Project.",
        "projectNodeUpdate" => "Không thể cập nhật nút Project.",
        "projectNodeDelete" => "Không thể xóa nút Project.",
        "projectNodeMove" => "Không thể di chuyển nút Project.",
        "projectComment" => "Không thể gửi bình luận.",
        "projectSettingsSet" | "projectSettingsClear" => "Không thể cập nhật cài đặt Project.",
        "projectSessionStop" => "Không thể tắt phiên.",
        "projectSessionWake" => "Không mở lại được phiên.",
        "projectStoppedRequest" => "Không tải được danh sách phiên đã tắt.",
        "projectImageSave" => "Không lưu được ảnh.",
        _ => "Không thể thực hiện yêu cầu Project.",
    }
}

/// `projectRequestFailure(msg, requestId)` of `projects/handler.ts` (its own safe reason).
#[must_use]
pub fn project_request_failure(msg: &Map<String, Value>, rid: &str) -> Value {
    let kind = text(msg, "type").unwrap_or("");
    project_failure(msg, kind, rid, project_safe_reason(kind))
}

/// `errorMessage` of `library/handler.ts` with `reason`.
fn library_failure(msg: &Map<String, Value>, kind: &str, rid: &str, reason: &str) -> Value {
    let command = |command: &str| json!({ "type": "libraryCommandResult", "requestId": rid, "command": command, "ok": false, "reason": reason });
    match (kind, text(msg, "section")) {
        ("librarySnapshotRequest", Some("accounts")) => {
            json!({ "type": "libraryAccountsSnapshot", "requestId": rid, "accounts": [], "reason": reason })
        }
        ("librarySnapshotRequest", Some("skills")) => {
            json!({ "type": "librarySkillsSnapshot", "requestId": rid, "skills": [], "reason": reason })
        }
        ("librarySnapshotRequest", Some("mcp")) => {
            json!({ "type": "libraryMcpSnapshot", "requestId": rid, "servers": [], "reason": reason })
        }
        ("librarySnapshotRequest", Some("claudeRoles")) => {
            json!({ "type": "libraryClaudeRolesSnapshot", "requestId": rid, "roles": [], "reason": reason })
        }
        ("librarySnapshotRequest", _) => {
            json!({ "type": "libraryStorageSearchResult", "requestId": rid, "kind": "workItems", "results": [], "reason": reason })
        }
        ("librarySkillPreviewRequest", _) => {
            let mut reply = json!({ "type": "librarySkillPreview", "requestId": rid, "id": text(msg, "id").unwrap_or(""), "content": "", "truncated": false, "reason": reason });
            if let Some(source) = text(msg, "sourceId") {
                reply["sourceId"] = json!(source);
            }
            reply
        }
        ("libraryStorageSearchRequest", _) => {
            let kind = text(msg, "kind")
                .filter(|k| ["workItems", "sessions", "openViking", "proofs"].contains(k))
                .unwrap_or("workItems");
            json!({ "type": "libraryStorageSearchResult", "requestId": rid, "kind": kind, "results": [], "reason": reason })
        }
        ("libraryWorkItemRestore", _) => command("restoreWorkItem"),
        ("libraryAccountLogin", _) => command("login"),
        ("libraryClaudeRoleSet", _) => command("setClaudeRole"),
        ("librarySkillModeSet", _) => command("setSkillMode"),
        _ => command("checkMcp"),
    }
}

/// Refusal for an unprivileged socket, Node-exact; `None` = Node sends nothing.
fn refusal(family: Family, msg: &Map<String, Value>, kind: &str) -> Option<Value> {
    let rid = request_id(msg);
    match family {
        Family::Company => Some(company_fail(msg, "forbidden", COMPANY_FORBIDDEN)),
        Family::Library => None,
        Family::Ledger => Some(
            json!({ "type": "ledgerCommandResult", "requestId": rid, "ok": false, "reason": LEDGER_READ_ONLY }),
        ),
        Family::Fleet => Some(
            json!({ "type": "fleetCommandResult", "requestId": rid, "ok": false, "code": "forbidden", "reason": FLEET_READ_ONLY }),
        ),
        Family::Share => Some(
            json!({ "type": "shareResult", "requestId": rid, "ok": false, "shares": [], "reason": SHARE_READ_ONLY }),
        ),
        Family::Project => Some(
            project_special(msg, kind, &rid, PROJECT_READ_ONLY).unwrap_or_else(|| {
                project_result(&rid, project_command(kind), PROJECT_READ_ONLY, None)
            }),
        ),
    }
}

/// Why a request past the socket's in-flight cap did not run.
pub const BUSY_REASON: &str = "Kết nối này đang chạy quá nhiều yêu cầu; thử lại sau.";

/// The family failure a request past the socket's in-flight cap gets; `None` outside the
/// families (nothing is sent, as for an unknown type).
#[must_use]
pub fn busy_failure(msg: &Map<String, Value>) -> Option<Value> {
    let kind = text(msg, "type")?;
    let family = family_of(kind)?;
    Some(family_failure(family, msg, kind, "busy", BUSY_REASON))
}

/// The failure a privileged socket gets for a family not ported yet.
fn pending(family: Family, msg: &Map<String, Value>, kind: &str) -> Value {
    family_failure(family, msg, kind, PENDING_CODE, PENDING_REASON)
}

/// A family's failure shape with `reason`; `code` goes where the family has a code
/// (company `errorCode`; fleet keeps `unavailable` for pending, `busy` otherwise).
fn family_failure(
    family: Family,
    msg: &Map<String, Value>,
    kind: &str,
    code: &str,
    reason: &str,
) -> Value {
    let rid = request_id(msg);
    match family {
        Family::Company => company_fail(msg, code, reason),
        Family::Library => library_failure(msg, kind, &rid, reason),
        Family::Ledger => {
            json!({ "type": "ledgerCommandResult", "requestId": rid, "ok": false, "reason": reason })
        }
        Family::Fleet => {
            let code = if code == PENDING_CODE {
                "unavailable"
            } else {
                code
            };
            json!({ "type": "fleetCommandResult", "requestId": rid, "ok": false, "code": code, "reason": reason })
        }
        Family::Share => {
            json!({ "type": "shareResult", "requestId": rid, "ok": false, "shares": [], "reason": reason })
        }
        Family::Project => project_failure(msg, kind, &rid, reason),
    }
}

/// Part (a)'s ingress: tiers, refusals and pending failures.
pub struct PendingIngress {
    /// `terminalAvailability.reason` for every socket (`--no-terminal`); `None` when the
    /// terminal runs, so the tier decides.
    terminal_reason: Option<String>,
    /// Message types already reported once (Node's `reportedRefusals`).
    reported: Mutex<BTreeSet<String>>,
}

impl PendingIngress {
    /// An ingress whose `terminalAvailability` gives `terminal_reason`.
    #[must_use]
    pub fn new(terminal_reason: String) -> Self {
        Self {
            terminal_reason: Some(terminal_reason),
            reported: Mutex::new(BTreeSet::new()),
        }
    }

    /// An ingress for a board whose terminal runs: privileged sockets may launch.
    #[must_use]
    pub fn with_terminal() -> Self {
        Self {
            terminal_reason: None,
            reported: Mutex::new(BTreeSet::new()),
        }
    }

    /// Logs one line per message type for the process; the set is capped and
    /// keeps only plain type names, since any browser can send any string.
    fn report_once(&self, kind: &str, line: impl Fn(&str) -> String) {
        let name = loggable_type(kind);
        let mut reported = self.reported.lock().unwrap_or_else(PoisonError::into_inner);
        if reported.len() >= MAX_REPORTED_TYPES && !reported.contains(name) {
            return;
        }
        if reported.insert(name.to_owned()) {
            eprintln!("[Pixel Agents] {}", line(name));
        }
    }

    fn webview_ready(&self, socket: &SocketInfo, out: &dyn Outbound) {
        // Access first: a read-only office hides every control that would send a change.
        out.reply(json!({ "type": "officeAccess", "readOnly": !socket.privileged }));
        out.reply(json!({
            "type": "providerCapabilities",
            "readingTools": ["Read", "Grep", "Glob", "WebFetch", "WebSearch"],
            "subagentToolNames": ["Task", "Agent"],
        }));
        out.reply(match (&self.terminal_reason, socket.privileged) {
            (Some(reason), _) => {
                json!({ "type": "terminalAvailability", "available": false, "reason": reason })
            }
            (None, true) => json!({ "type": "terminalAvailability", "available": true }),
            (None, false) => {
                json!({ "type": "terminalAvailability", "available": false, "reason": TERMINAL_REQUIRES_TOKEN_REASON })
            }
        });
    }
}

impl Ingress for PendingIngress {
    fn handle(&self, socket: &SocketInfo, msg: &Map<String, Value>, out: &Arc<dyn Outbound>) {
        self.handle_on(socket, msg, out.as_ref());
    }
}

impl PendingIngress {
    /// [`Ingress::handle`] on a borrowed sender: the families the Rust
    /// engine does not run get their refusal or pending failure here.
    pub fn handle_on(&self, socket: &SocketInfo, msg: &Map<String, Value>, out: &dyn Outbound) {
        let Some(kind) = text(msg, "type") else {
            return;
        };
        if let Some(family) = family_of(kind) {
            let reply = if socket.privileged {
                Some(pending(family, msg, kind))
            } else {
                refusal(family, msg, kind)
            };
            if let Some(reply) = reply {
                out.reply(reply);
                return;
            }
        }
        if kind == "webviewReady" {
            self.webview_ready(socket, out);
        } else if !socket.privileged {
            // Settings re-sends of the legacy office are decision D2's: logged, not answered.
            self.report_once(kind, |name| format!("Ignoring {name} from a read-only client. Changes need the tokened URL the CLI printed (at localhost or an --allowed-host name)."));
        } else if family_of(kind).is_none() {
            // Privileged: Node drops an unknown type silently; legacy office messages are D2's (logged once).
            self.report_once(kind, |name| format!("Ignoring {name}: not served by the Rust engine (legacy office, decision D2, or task 3.10 b/c)."));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use serde_json::json;

    use super::*;

    #[derive(Default)]
    struct Collect(Mutex<Vec<Value>>);
    impl Outbound for Collect {
        fn reply(&self, message: Value) {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(message);
        }
    }

    fn send(privileged: bool, msg: &Value) -> Vec<Value> {
        let ingress = PendingIngress::new("Terminal pending.".to_owned());
        let out = Collect::default();
        let socket = SocketInfo {
            socket_id: "s".to_owned(),
            privileged,
        };
        if let Some(map) = msg.as_object() {
            ingress.handle_on(&socket, map, &out);
        }
        out.0.into_inner().unwrap_or_default()
    }

    const RID: &str = "00000000-0000-4000-8000-000000000001";

    /// TC-INFLIGHT-02: a request past the socket's cap gets its family's failure shape.
    #[test]
    fn a_busy_request_gets_its_familys_failure() {
        let failure = |msg: Value| busy_failure(msg.as_object().expect("object"));
        assert_eq!(
            failure(json!({ "type": "ledgerViewRequest", "requestId": RID })),
            Some(
                json!({ "type": "ledgerCommandResult", "requestId": RID, "ok": false, "reason": BUSY_REASON })
            )
        );
        assert_eq!(
            failure(json!({ "type": "companySnapshotRequest", "requestId": RID })),
            Some(
                json!({ "type": "companyCommandResult", "requestId": RID, "ok": false, "errorCode": "busy", "message": BUSY_REASON })
            )
        );
        assert_eq!(failure(json!({ "type": "webviewReady" })), None);
    }

    #[test]
    fn webview_ready_tells_the_tier_first() {
        let replies = send(false, &json!({ "type": "webviewReady" }));
        assert_eq!(
            replies[0],
            json!({ "type": "officeAccess", "readOnly": true })
        );
        // Node's order: access, provider capabilities, then terminal availability.
        assert_eq!(replies[1]["type"], "providerCapabilities");
        assert_eq!(
            replies[2],
            json!({ "type": "terminalAvailability", "available": false, "reason": "Terminal pending." })
        );
        let replies = send(true, &json!({ "type": "webviewReady" }));
        assert_eq!(
            replies[0],
            json!({ "type": "officeAccess", "readOnly": false })
        );
    }

    /// The terminal is per connection (`clientMessageHandler.ts:647-661`): a tokened socket may
    /// launch, an untokened one is told how to get the token.
    #[test]
    fn terminal_availability_follows_the_tier_when_the_terminal_runs() {
        let ingress = PendingIngress::with_terminal();
        let availability = |privileged: bool| {
            let out = Collect::default();
            let socket = SocketInfo {
                socket_id: "s".to_owned(),
                privileged,
            };
            let msg = json!({ "type": "webviewReady" });
            ingress.handle_on(&socket, msg.as_object().expect("object"), &out);
            out.0.into_inner().unwrap_or_default()[2].clone()
        };
        assert_eq!(
            availability(true),
            json!({ "type": "terminalAvailability", "available": true })
        );
        assert_eq!(
            availability(false),
            json!({ "type": "terminalAvailability", "available": false, "reason": TERMINAL_REQUIRES_TOKEN_REASON })
        );
    }

    #[test]
    fn read_only_refusals_are_node_exact() {
        assert_eq!(
            send(
                false,
                &json!({ "type": "companySnapshotRequest", "requestId": RID })
            ),
            [
                json!({ "type": "companyCommandResult", "requestId": RID, "ok": false, "errorCode": "forbidden", "message": "Kết nối này không được phép chạy lệnh công ty." })
            ]
        );
        assert_eq!(
            send(
                false,
                &json!({ "type": "companyPromptSubmit", "prompt": { "requestId": RID } })
            )[0]["requestId"],
            RID
        );
        assert_eq!(
            send(false, &json!({ "type": "terminalInput" }))[0]["requestId"],
            FALLBACK_REQUEST_ID
        );
        assert_eq!(
            send(
                false,
                &json!({ "type": "ledgerViewRequest", "requestId": RID })
            ),
            [
                json!({ "type": "ledgerCommandResult", "requestId": RID, "ok": false, "reason": "Kết nối này chỉ xem được; không gửi được lệnh cây git." })
            ]
        );
        assert_eq!(
            send(false, &json!({ "type": "fleetRequest", "requestId": RID })),
            [
                json!({ "type": "fleetCommandResult", "requestId": RID, "ok": false, "code": "forbidden", "reason": "Kết nối chỉ đọc không được phép xem Cloud." })
            ]
        );
        assert_eq!(
            send(
                false,
                &json!({ "type": "shareListRequest", "requestId": RID })
            ),
            [
                json!({ "type": "shareResult", "requestId": RID, "ok": false, "shares": [], "reason": "Kết nối chỉ đọc không được phép share session." })
            ]
        );
        assert_eq!(
            send(
                false,
                &json!({ "type": "projectTreeRequest", "requestId": RID })
            ),
            [
                json!({ "type": "projectCommandResult", "requestId": RID, "command": "settingsSet", "ok": false, "reason": "Chỉ kết nối được cấp quyền mới được quản lý Project." })
            ]
        );
        assert_eq!(
            send(
                false,
                &json!({ "type": "projectNodeDelete", "requestId": RID })
            )[0]["command"],
            "delete"
        );
        assert_eq!(
            send(
                false,
                &json!({ "type": "projectStoppedRequest", "requestId": RID })
            ),
            [
                json!({ "type": "projectStoppedPage", "requestId": RID, "ok": false, "reason": "Chỉ kết nối được cấp quyền mới được quản lý Project.", "items": [], "total": 0 })
            ]
        );
        let merge = send(
            false,
            &json!({ "type": "projectMergePreviewRequest", "requestId": RID, "repo": "r", "branchA": "a", "branchB": "b" }),
        );
        assert_eq!(merge[0]["type"], "projectMergePreviewResult");
        assert_eq!(merge[0]["clean"], false);
        let compare = send(
            false,
            &json!({ "type": "projectBranchCompareRequest", "requestId": RID, "branchA": "a" }),
        );
        assert_eq!(compare[0]["type"], "projectBranchCompare");
        assert_eq!(
            compare[0]["a"],
            json!({ "branch": "a", "head": "", "lastCommitAt": null, "lastCommitSubject": null, "dirtyFiles": [] })
        );
    }

    #[test]
    fn read_only_library_and_office_messages_get_no_reply() {
        assert_eq!(
            send(
                false,
                &json!({ "type": "librarySnapshotRequest", "requestId": RID, "section": "skills" })
            )
            .len(),
            0
        );
        assert_eq!(
            send(false, &json!({ "type": "saveLayout", "layout": {} })).len(),
            0
        );
        assert_eq!(send(false, &json!({ "type": "launchAgent" })).len(), 0);
    }

    #[test]
    fn privileged_commands_not_ported_yet_get_a_correlated_failure() {
        let company = send(
            true,
            &json!({ "type": "companySnapshotRequest", "requestId": RID }),
        );
        assert_eq!(company[0]["errorCode"], PENDING_CODE);
        assert_eq!(company[0]["ok"], false);
        let ledger = send(
            true,
            &json!({ "type": "ledgerViewRequest", "requestId": RID }),
        );
        assert_eq!(
            (ledger[0]["type"].as_str(), ledger[0]["reason"].as_str()),
            (Some("ledgerCommandResult"), Some(PENDING_REASON))
        );
        let fleet = send(true, &json!({ "type": "fleetRequest", "requestId": RID }));
        assert_eq!(fleet[0]["code"], "unavailable");
        let share = send(true, &json!({ "type": "shareCreate", "requestId": RID }));
        assert_eq!(
            (share[0]["ok"].as_bool(), share[0]["shares"].clone()),
            (Some(false), json!([]))
        );
        let tree = send(
            true,
            &json!({ "type": "projectTreeRequest", "requestId": RID }),
        );
        assert_eq!(
            (tree[0]["command"].as_str(), tree[0]["reason"].as_str()),
            (Some("create"), Some(PENDING_REASON))
        );
        let start = send(
            true,
            &json!({ "type": "projectSessionStart", "requestId": RID }),
        );
        assert_eq!(
            start[0],
            json!({ "type": "projectSessionStartResult", "requestId": RID, "ok": false, "reason": PENDING_REASON })
        );
        let settings = send(
            true,
            &json!({ "type": "projectSettingsRequest", "requestId": RID, "nodeId": "n" }),
        );
        assert_eq!(
            settings[0],
            json!({ "type": "projectSettings", "requestId": RID, "nodeId": "n", "values": {}, "sources": {} })
        );
        let skills = send(
            true,
            &json!({ "type": "librarySnapshotRequest", "requestId": RID, "section": "skills" }),
        );
        assert_eq!(
            skills[0],
            json!({ "type": "librarySkillsSnapshot", "requestId": RID, "skills": [], "reason": PENDING_REASON })
        );
        let login = send(
            true,
            &json!({ "type": "libraryAccountLogin", "requestId": RID }),
        );
        assert_eq!(login[0]["command"], "login");
    }

    #[test]
    fn privileged_unknown_and_office_types_are_dropped() {
        assert_eq!(
            send(true, &json!({ "type": "noSuchType", "requestId": RID })).len(),
            0
        );
        assert_eq!(
            send(true, &json!({ "type": "saveLayout", "layout": {} })).len(),
            0
        );
        assert_eq!(send(true, &json!({ "requestId": RID })).len(), 0);
    }

    #[test]
    fn logged_types_are_bounded_and_only_plain_names_are_kept() {
        let ingress = PendingIngress::new("t".to_owned());
        let socket = SocketInfo {
            socket_id: "s".to_owned(),
            privileged: false,
        };
        let out = Collect::default();
        let hostile = format!("\u{1b}]0;x\u{7}{}", "z".repeat(4096));
        for i in 0..400 {
            let mut msg = Map::new();
            msg.insert("type".to_owned(), json!(format!("{hostile}{i}")));
            ingress.handle_on(&socket, &msg, &out);
            let mut plain = Map::new();
            plain.insert("type".to_owned(), json!(format!("plainType{i}")));
            ingress.handle_on(&socket, &plain, &out);
        }
        let reported = ingress
            .reported
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(
            reported.len() <= 256,
            "the set is capped, got {}",
            reported.len()
        );
        assert!(
            reported
                .iter()
                .all(|kind| kind.len() <= 64 && !kind.contains('\u{1b}'))
        );
    }
}
