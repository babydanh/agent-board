//! Company permission policy, ported from `server/src/company/permissionPolicy.ts` (task 3.9,
//! port-only, design §12b.2 P): what a company role may do and when it must ask. Fails closed on
//! role, scope and content; an approval is bound to the exact payload by [`action_digest`].
//!
//! Scope: per call. Every function is pure over its arguments plus the read-only [`FileStore`]
//! probes (`exists_no_follow` / `canonicalize`) that canonicalize a write target; nothing here writes,
//! spawns, keeps state or belongs to a Node generation or a socket.
//!
//! Decisions (differences from Node):
//! - Tool arguments are [`ToolArgs`], an order-preserving JSON object, not a sorted map, so
//!   [`action_digest`] hashes the same `JSON.stringify` text Node hashes (numbers print as
//!   ECMAScript does, a repeated key keeps its first position).
//! - `ToolCallRequest.approval` is not ported: Node's `decideToolCall` never reads it (the
//!   answer is applied by the caller, and a refusal is not approvable whatever it says).
//! - The approved commands are the wire [`VerificationCommand`], which carries the four fields
//!   Node's `ApprovedVerificationCommand` has plus a timeout the policy ignores.
//! - `workspace_root` must be absolute; see [`resolve_workspace_target`]. The verification `cwd`
//!   comparison folds `.` / `..` lexically and never consults a process cwd, so a relative `cwd` only
//!   matches an approved `cwd` spelled the same way (Node resolves both against its own cwd).
//! - The sensitive-path regular expressions are hand-matched (the crate has no regex); the
//!   lockfile names match exactly (Node escapes their dots too).
//! - The sensitive check runs on the target's real path relative to the canonical root (links
//!   inside the workspace followed, see [`resolve_workspace_target`]), and folds each segment as
//!   Windows does (trailing `.` and spaces dropped), so `src/.env `, `.git./hooks/x` or
//!   `package-lock.json.` still ask; a segment with `:` (an NTFS alternate data stream) or an
//!   8.3 short-name tail (`~` and a digit) always asks. Node matches the requested text
//!   verbatim (`permissionPolicy.ts:74-84`) and still has this hole; Node parity is left to a
//!   later task.
//! - A repeated `company_*` branch for read-only roles in Node returns the same value on both
//!   sides; here it is one branch.
//!
//! Node cases ported (`companyPermissions.test.ts`):
//! - "allows a worker to write inside an approved scope"
//! - "asks the user for a write outside every approved scope"
//! - "refuses a traversal out of the workspace even when approval is granted"
//! - "asks before deleting, even inside an approved scope"
//! - "asks before touching a lockfile, a secret file or a database file"
//! - "auto-runs only an exact approved verification command"
//! - "never auto-runs a shell string with operators"
//! - "keeps non-worker roles off any effectful tool"
//! - "gives QA the verification tool but not general shell access"
//! - "lets every role read"
//! - "binds an approval to the exact action payload"
//! - "refuses a write that escapes through a junction or symlink"

mod args;
pub(crate) mod paths;
#[cfg(test)]
mod tests;

use std::path::Path;

use pa_protocol::messages::{CompanyRole, VerificationCommand, WriteScope};

use crate::company::store::{FileStore, sha256_hex};

pub(crate) use args::js_number;
pub use args::{JsonValue, ToolArgs};
pub use paths::resolve_workspace_target;

const READ_TOOLS: [&str; 6] = ["read", "grep", "glob", "ls", "list_dir", "search"];
const ASK_TOOLS: [&str; 4] = ["ask", "todo", "wait", "sleep"];
const WORKER_WRITE_TOOLS: [&str; 3] = ["write", "edit", "multi_edit"];
const WORKER_ASK_TOOLS: [&str; 4] = ["task", "bash", "eval", "exec"];
const COMPANY_VERIFY_TOOL: &str = "company_verify";

/// One tool call to judge (`ToolCallRequest`).
#[derive(Debug, Clone)]
pub struct ToolCallRequest<'a> {
    /// Role of the calling session.
    pub role: CompanyRole,
    /// Tool name.
    pub tool: &'a str,
    /// Arguments.
    pub args: &'a ToolArgs,
    /// Canonical workspace root; nothing outside it is ever writable.
    pub workspace_root: &'a Path,
    /// Write scopes of the approved contract.
    pub write_scopes: &'a [WriteScope],
    /// Verification commands the contract approved to run unattended.
    pub approved_commands: &'a [VerificationCommand],
}

/// The verdict (`PermissionDecision`); the text is the Node reason, shown to the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PermissionDecision {
    /// Run it (`allowed: true`).
    Allow {
        /// Why.
        reason: String,
    },
    /// Never, not approvable (`allowed: false, requiresApproval: false`).
    Deny {
        /// Why.
        reason: String,
    },
    /// Ask the user first (`allowed: false, requiresApproval: true`).
    Ask {
        /// Why.
        reason: String,
    },
}

/// What an approval is bound to (`ApprovalBinding`).
#[derive(Debug, Clone)]
pub struct ApprovalBinding<'a> {
    /// Session id.
    pub session_id: &'a str,
    /// Task id.
    pub task_id: &'a str,
    /// Run epoch.
    pub run_epoch: i64,
    /// Tool call id.
    pub tool_call_id: &'a str,
    /// Tool name.
    pub tool: &'a str,
    /// Arguments.
    pub args: &'a ToolArgs,
}

fn allow(reason: &str) -> PermissionDecision {
    PermissionDecision::Allow {
        reason: reason.to_owned(),
    }
}

fn deny(reason: impl Into<String>) -> PermissionDecision {
    PermissionDecision::Deny {
        reason: reason.into(),
    }
}

fn ask(reason: impl Into<String>) -> PermissionDecision {
    PermissionDecision::Ask {
        reason: reason.into(),
    }
}

fn is_read_only_role(role: CompanyRole) -> bool {
    matches!(
        role,
        CompanyRole::Director | CompanyRole::Advisor | CompanyRole::Judge
    )
}

/// `normalizeRelative`: forward slashes, one leading `./` dropped, lower case.
fn normalize_relative(target: &str) -> String {
    let slashed = target.replace('\\', "/");
    slashed
        .strip_prefix("./")
        .unwrap_or(&slashed)
        .to_lowercase()
}

fn is_inside_approved_scope(relative_path: &str, scopes: &[WriteScope]) -> bool {
    let target = normalize_relative(relative_path);
    scopes.iter().any(|scope| {
        let covered = normalize_relative(&scope.path);
        if covered.is_empty() || covered == "." {
            return true; // whole workspace
        }
        target == covered
            || target
                .strip_prefix(&covered)
                .is_some_and(|rest| rest.starts_with('/'))
    })
}

fn is_lockfile(name: &str) -> bool {
    [
        "package-lock.json",
        "yarn.lock",
        "pnpm-lock.yaml",
        "bun.lockb",
        "bun.lock",
    ]
    .contains(&name)
}

/// `([^/]*\.)?env(\.[^/]*)?` over one path segment: `env` standing alone or after a dot, and
/// followed by the end or a dot.
fn is_env_family(name: &str) -> bool {
    name.match_indices("env").any(|(at, _)| {
        let before_ok = at == 0 || name[..at].ends_with('.');
        let rest = &name[at + 3..];
        before_ok && (rest.is_empty() || rest.starts_with('.'))
    })
}

/// A segment Windows would open under another name: an alternate data stream (`name:stream`)
/// or an 8.3 short name (`PACKAG~1.JSO`), which no name rule can see through.
fn is_aliased_segment(segment: &str) -> bool {
    segment.contains(':')
        || segment
            .as_bytes()
            .windows(2)
            .any(|pair| pair[0] == b'~' && pair[1].is_ascii_digit())
}

fn is_sensitive(relative_path: &str) -> bool {
    let normalized = normalize_relative(relative_path);
    // Windows drops trailing dots and spaces of every segment when it opens a path.
    let mut segments: Vec<&str> = normalized
        .split('/')
        .map(|segment| segment.trim_end_matches(['.', ' ']))
        .collect();
    if segments.iter().any(|segment| is_aliased_segment(segment)) {
        return true;
    }
    let name = segments.pop().unwrap_or_default();
    let named = [
        "secret",
        "secrets",
        "credential",
        "credentials",
        ".npmrc",
        ".netrc",
        "id_rsa",
        "id_rsa.pub",
    ];
    let dir_marked = ["migration", "migrations", "migrate", ".git", "node_modules"];
    let key_suffixes = [".sqlite", ".sqlite3", ".db", ".pem", ".key"];
    is_lockfile(name)
        || is_env_family(name)
        || named.contains(&name)
        || key_suffixes.iter().any(|ext| name.ends_with(ext))
        || segments.iter().any(|segment| dir_marked.contains(segment))
}

/// Shell operators that turn a "command" into an unreviewable script.
fn has_shell_operators(command: &str) -> bool {
    command.contains(['|', ';', '&', '<', '>', '`', '\n'])
        || command.contains("$(")
        || command.contains("${")
}

fn matches_approved_command(call_args: &ToolArgs, approved: &VerificationCommand) -> bool {
    let (Some(executable), Some(dir), Some(JsonValue::Array(argv))) = (
        call_args.string("executable"),
        call_args.string("cwd"),
        call_args.get("argv"),
    ) else {
        return false;
    };
    let resolve = |text: &str| paths::lexical_resolve(None, Path::new(text));
    resolve(dir) == resolve(&approved.cwd)
        && executable == approved.executable
        && argv.len() == approved.argv.len()
        && argv
            .iter()
            .zip(&approved.argv)
            .all(|(value, expected)| matches!(value, JsonValue::String(s) if s == expected))
}

fn decide_verify(request: &ToolCallRequest<'_>) -> PermissionDecision {
    if request.role != CompanyRole::Qa {
        return deny("Only QA may run verification commands.");
    }
    let command_id = request.args.string("id");
    let approved = command_id.and_then(|id| request.approved_commands.iter().find(|c| c.id == id));
    let Some(approved) = approved else {
        return ask("Lệnh kiểm chứng không nằm trong hợp đồng đã duyệt.");
    };
    if !matches_approved_command(request.args, approved) {
        return ask("Tham số của lệnh kiểm chứng khác với hợp đồng đã duyệt.");
    }
    allow("Exact approved verification command.")
}

fn decide_write(fs: &impl FileStore, request: &ToolCallRequest<'_>) -> PermissionDecision {
    let Some(target) = request.args.string("path") else {
        return ask("Ghi tệp cần một đường dẫn tường minh.");
    };
    let Some(resolved) = paths::resolve_inside(fs, request.workspace_root, target) else {
        // Approve-once can expand scope inside the workspace, never leave it.
        return deny("Path resolves outside the canonical workspace.");
    };
    if !is_inside_approved_scope(target, request.write_scopes) {
        return ask("Đường dẫn nằm ngoài mọi phạm vi ghi đã duyệt; cần một bản Hợp đồng sửa đổi.");
    }
    if [&resolved.lexical, &resolved.real].into_iter().any(|path| {
        path.strip_prefix(&resolved.real_root)
            .map_or(true, |relative| is_sensitive(&relative.to_string_lossy()))
    }) {
        return ask("Tệp khóa, bí mật, cơ sở dữ liệu và bản migration luôn cần người dùng.");
    }
    allow("Write is inside an approved scope.")
}

/// `decideToolCall`: one tool call. It reads paths to canonicalize them, but performs no write and
/// starts no process.
#[must_use]
pub fn decide_tool_call(fs: &impl FileStore, request: &ToolCallRequest<'_>) -> PermissionDecision {
    let (role, tool) = (request.role, request.tool);

    // A chat session is the user's own omp: its tools and approvals are native, so company
    // policy never gates them. The bridge does not ask for these.
    if role == CompanyRole::Chat {
        return allow("Chat sessions use the user’s own OMP tools and approvals.");
    }
    if READ_TOOLS.contains(&tool) || ASK_TOOLS.contains(&tool) {
        return allow(&format!("{tool} is a read/no-side-effect tool."));
    }
    // QA's one extra capability: run the Contract's own verification commands.
    if tool == COMPANY_VERIFY_TOOL {
        return decide_verify(request);
    }
    if tool.starts_with("company_") {
        return allow("Company metadata tool.");
    }
    if is_read_only_role(role) {
        return deny(format!(
            "{} has no effectful tools; this is not approvable.",
            crate::company::state::role_name(role)
        ));
    }
    if role == CompanyRole::Qa {
        // QA runs verification and reads; everything else needs a different role.
        return deny("QA may read and run verification only; this is not approvable.");
    }
    if WORKER_WRITE_TOOLS.contains(&tool) {
        return decide_write(fs, request);
    }
    if matches!(tool, "bash" | "exec" | "eval") {
        let operators = request
            .args
            .string("command")
            .is_some_and(has_shell_operators);
        return if operators {
            ask("Toán tử shell biến thành một chuỗi lệnh không thể xem xét.")
        } else {
            ask("Shell tùy ý luôn cần người dùng; chỉ lệnh kiểm chứng đã duyệt mới chạy một mình.")
        };
    }
    if WORKER_ASK_TOOLS.contains(&tool) {
        return ask(format!("{tool} cần người dùng trước khi chạy."));
    }
    // Unknown or custom effectful tools fail closed.
    deny(format!("Unknown tool \"{tool}\" fails closed."))
}

/// `actionDigest`: the stable digest of the exact action an approval authorizes. Any change to the
/// tool, its arguments, the task or the run epoch gives a different digest, so an approval cannot
/// be carried onto a different edit.
#[must_use]
pub fn action_digest(binding: &ApprovalBinding<'_>) -> String {
    let quoted = |text: &str| {
        let mut out = String::new();
        args::write_string(&mut out, text);
        out
    };
    sha256_hex(&format!(
        "{{\"sessionId\":{},\"taskId\":{},\"runEpoch\":{},\"toolCallId\":{},\"tool\":{},\"args\":{}}}",
        quoted(binding.session_id),
        quoted(binding.task_id),
        binding.run_epoch,
        quoted(binding.tool_call_id),
        quoted(binding.tool),
        binding.args.to_js_json(),
    ))
}
