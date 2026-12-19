//! The params Node's stub sends the runners service (camelCase, as Node writes them).

use serde::Deserialize;

/// `runners.claudeStart`: one Claude Code run. Node mints `run_id` and formats the two limits as
/// `String(n)` does, so the argv is the one Node builds.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ClaudeStart {
    pub run_id: String,
    pub cwd: String,
    pub prompt: String,
    pub mode: String,
    pub permission: String,
    pub allowed_tools: Vec<String>,
    pub session_id: String,
    pub resume: bool,
    pub agent: Option<String>,
    pub max_turns: String,
    pub max_budget_usd: String,
    /// The `--mcp-config` JSON; it goes to a file, never to argv.
    pub mcp_config: String,
}

/// `runners.agyStart`: one agy run.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct AgyStart {
    pub run_id: String,
    pub cwd: String,
    pub prompt: String,
    pub conversation_id: Option<String>,
}

/// `runners.claudeKill`, `claudeForget`, `agyKill`, `agyForget`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RunRef {
    pub run_id: String,
}

/// `runners.claudeAuthCheck`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct AuthCheck {
    #[serde(default)]
    pub force: bool,
}

/// The omp launch of a leader turn: a program and its leading arguments.
#[derive(Debug, Deserialize)]
pub(super) struct OmpCommand {
    pub file: String,
    pub args: Vec<String>,
}

/// `runners.turn`: one leader or judge turn. `id` is Node's, for `runners.cancel` and the live updates.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Turn {
    pub id: String,
    /// `omp`, `claude` or `agy`.
    pub kind: String,
    pub cwd: String,
    pub prompt: String,
    /// Who the turn is for in the errors the user reads; `None` is the squad leader.
    pub label: Option<String>,
    pub timeout_ms: Option<u64>,
    /// Whether Node wants `runners.turnLive` updates (omp only).
    #[serde(default)]
    pub live: bool,
    pub command: Option<OmpCommand>,
    pub model: Option<String>,
    pub thinking: Option<String>,
    /// The answer's JSON schema, as text (Claude Code and agy).
    pub schema: Option<String>,
}

/// `runners.cancel`.
#[derive(Debug, Deserialize)]
pub(super) struct Cancel {
    pub id: String,
}
