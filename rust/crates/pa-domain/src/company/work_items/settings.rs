//! Port of `server/src/company/workItems/squadSettings.ts` (tests:
//! `server/__tests__/squadSettings.test.ts`, ported in `settings_tests.rs`): the per-folder limits
//! the scheduler reads, and the rules that keep them in range. A stored file may carry any value,
//! so reading keeps each valid field and falls back to the default for the rest. A command must
//! carry every field in range, or it is refused. Pure.

use std::collections::HashSet;

use pa_protocol::messages::{
    SquadSettings, SquadSettingsClaudePermission, SquadSettingsEngineJudge,
    SquadSettingsEngineLeader, SquadSettingsEngineWorker,
};
use serde_json::{Map, Value};

use super::js::{json_integer, utf16_len};

/// Bytes in one gibibyte, the unit RAM and disk thresholds are kept in.
pub const GIB: f64 = 1_073_741_824.0;

/// How many tool patterns a folder may allow.
pub const CLAUDE_ALLOWED_TOOL_MAX_COUNT: usize = 32;
/// How long one tool pattern may be, in UTF-16 code units.
pub const CLAUDE_ALLOWED_TOOL_MAX_LENGTH: usize = 120;
/// How many MCP servers a worker run may load.
pub const CLAUDE_WORKER_MCP_MAX_COUNT: usize = 32;
/// Longest MCP server name (`CLAUDE_MCP_NAME_MAX_CHARS` of `claudeMcp.ts`).
const CLAUDE_MCP_NAME_MAX_CHARS: usize = 64;

/// The tool patterns an editing run may use without asking, as a folder starts with them.
pub const CLAUDE_ALLOWED_TOOLS_DEFAULT: [&str; 16] = [
    "Bash(git status*)",
    "Bash(git diff*)",
    "Bash(git log*)",
    "Bash(git add*)",
    "Bash(git commit*)",
    "Bash(npm test*)",
    "Bash(npm run *)",
    "Bash(npx tsc*)",
    "Bash(npx vitest*)",
    "Bash(npx eslint*)",
    "Bash(bun test*)",
    "Bash(pnpm *)",
    "Bash(flutter test*)",
    "Bash(flutter analyze*)",
    "Bash(dart *)",
    "Bash(python *)",
];

/// Inclusive bounds the contract allows for one numeric setting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SettingBounds {
    /// Smallest allowed value.
    pub min: f64,
    /// Largest allowed value.
    pub max: f64,
}

/// `SQUAD_SETTINGS_BOUNDS`: the inclusive bounds of each numeric setting.
pub mod bounds {
    use super::SettingBounds;

    /// `maxParallel`.
    pub const MAX_PARALLEL: SettingBounds = SettingBounds {
        min: 1.0,
        max: 24.0,
    };
    /// `maxSquadSessions`.
    pub const MAX_SQUAD_SESSIONS: SettingBounds = SettingBounds {
        min: 0.0,
        max: 24.0,
    };
    /// `maxPerRepo`.
    pub const MAX_PER_REPO: SettingBounds = SettingBounds { min: 1.0, max: 8.0 };
    /// `minFreeRamGb`.
    pub const MIN_FREE_RAM_GB: SettingBounds = SettingBounds {
        min: 0.0,
        max: 256.0,
    };
    /// `minFreeDiskGb`.
    pub const MIN_FREE_DISK_GB: SettingBounds = SettingBounds {
        min: 0.0,
        max: 500.0,
    };
    /// `maxClaudeRuns`.
    pub const MAX_CLAUDE_RUNS: SettingBounds = SettingBounds { min: 1.0, max: 4.0 };
    /// `maxAgyRuns`.
    pub const MAX_AGY_RUNS: SettingBounds = SettingBounds { min: 1.0, max: 4.0 };
    /// `claudeMaxTurns`.
    pub const CLAUDE_MAX_TURNS: SettingBounds = SettingBounds {
        min: 1.0,
        max: 200.0,
    };
    /// `claudeMaxBudgetUsd`.
    pub const CLAUDE_MAX_BUDGET_USD: SettingBounds = SettingBounds {
        min: 0.1,
        max: 50.0,
    };
}

/// `SQUAD_SETTINGS_DEFAULT`: the settings a folder starts with, before the user changes any. Each
/// call returns a fresh copy.
#[must_use]
pub fn squad_settings_default() -> SquadSettings {
    SquadSettings {
        compact_squad: true,
        auto_judge: true,
        max_parallel: 12,
        max_squad_sessions: 12,
        max_per_repo: Some(4),
        min_free_ram_gb: 2.0,
        min_free_disk_gb: Some(10.0),
        auto_approve_next: false,
        engine_leader: SquadSettingsEngineLeader::Omp,
        engine_judge: SquadSettingsEngineJudge::Omp,
        engine_worker: SquadSettingsEngineWorker::Omp,
        claude_model_leader: "opus".to_owned(),
        claude_model_judge: "sonnet".to_owned(),
        max_claude_runs: 2,
        max_agy_runs: 2,
        claude_max_turns: 40,
        claude_max_budget_usd: 3.0,
        claude_permission: SquadSettingsClaudePermission::Auto,
        claude_allowed_tools: CLAUDE_ALLOWED_TOOLS_DEFAULT
            .iter()
            .map(|tool| (*tool).to_owned())
            .collect(),
        claude_worker_mcp: Vec::new(),
    }
}

fn integer_in(value: Option<&Value>, range: SettingBounds) -> Option<i64> {
    let int = json_integer(value?)?;
    #[allow(clippy::cast_precision_loss)]
    let as_float = int as f64;
    (as_float >= range.min && as_float <= range.max).then_some(int)
}

fn number_in(value: Option<&Value>, range: SettingBounds) -> Option<f64> {
    let number = value?.as_f64()?;
    (number.is_finite() && number >= range.min && number <= range.max).then_some(number)
}

/// `^[A-Za-z0-9][A-Za-z0-9._:/[\]-]{0,63}$`: a model alias or id `claude --model` takes.
fn is_claude_model(value: Option<&Value>) -> Option<&str> {
    let text = value?.as_str()?;
    let mut chars = text.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphanumeric());
    let rest_ok = chars.all(|c| c.is_ascii_alphanumeric() || "._:/[]-".contains(c));
    (first_ok && rest_ok && text.len() <= 64).then_some(text)
}

/// `^[A-Za-z][A-Za-z0-9_]*(\([^()\n]*\))?$` within the length limit: one `--allowedTools` pattern.
fn is_claude_allowed_tool(value: &Value) -> bool {
    let Some(text) = value.as_str() else {
        return false;
    };
    if utf16_len(text) > CLAUDE_ALLOWED_TOOL_MAX_LENGTH {
        return false;
    }
    let name_end = text.find('(').unwrap_or(text.len());
    let (name, argument) = text.split_at(name_end);
    let mut chars = name.chars();
    let name_ok = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    let argument_ok = argument.is_empty()
        || argument
            .strip_prefix('(')
            .and_then(|inner| inner.strip_suffix(')'))
            .is_some_and(|inner| !inner.contains(['(', ')', '\n']));
    name_ok && argument_ok
}

/// `isClaudeMcpServerName`: a string of 1 to 64 UTF-16 code units.
fn is_claude_mcp_server_name(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|name| (1..=CLAUDE_MCP_NAME_MAX_CHARS).contains(&utf16_len(name)))
}

fn engine_of(value: Option<&Value>) -> Option<&str> {
    value?
        .as_str()
        .filter(|engine| matches!(*engine, "omp" | "claude" | "agy"))
}

fn permission_of(value: Option<&Value>) -> Option<SquadSettingsClaudePermission> {
    match value?.as_str()? {
        "auto" => Some(SquadSettingsClaudePermission::Auto),
        "acceptEdits" => Some(SquadSettingsClaudePermission::AcceptEdits),
        _ => None,
    }
}

fn leader_engine(name: &str) -> SquadSettingsEngineLeader {
    match name {
        "claude" => SquadSettingsEngineLeader::Claude,
        "agy" => SquadSettingsEngineLeader::Agy,
        _ => SquadSettingsEngineLeader::Omp,
    }
}

fn judge_engine(name: &str) -> SquadSettingsEngineJudge {
    match name {
        "claude" => SquadSettingsEngineJudge::Claude,
        "agy" => SquadSettingsEngineJudge::Agy,
        _ => SquadSettingsEngineJudge::Omp,
    }
}

fn worker_engine(name: &str) -> SquadSettingsEngineWorker {
    match name {
        "claude" => SquadSettingsEngineWorker::Claude,
        "agy" => SquadSettingsEngineWorker::Agy,
        _ => SquadSettingsEngineWorker::Omp,
    }
}

fn is_claude_allowed_tools(value: Option<&Value>) -> bool {
    value.and_then(Value::as_array).is_some_and(|tools| {
        tools.len() <= CLAUDE_ALLOWED_TOOL_MAX_COUNT && tools.iter().all(is_claude_allowed_tool)
    })
}

fn is_claude_worker_mcp(value: Option<&Value>) -> bool {
    value.and_then(Value::as_array).is_some_and(|names| {
        let unique: HashSet<&str> = names.iter().filter_map(Value::as_str).collect();
        names.len() <= CLAUDE_WORKER_MCP_MAX_COUNT
            && names.iter().all(is_claude_mcp_server_name)
            && unique.len() == names.len()
    })
}

fn is_bool(value: Option<&Value>) -> bool {
    value.is_some_and(Value::is_boolean)
}

/// `isSquadSettings`: whether a command's settings are complete and in range. `maxPerRepo` and
/// `minFreeDiskGb` may be absent (older clients).
#[must_use]
pub fn is_squad_settings(value: &Value) -> bool {
    let Some(map) = value.as_object() else {
        return false;
    };
    let get = |key: &str| map.get(key);
    integer_in(get("maxParallel"), bounds::MAX_PARALLEL).is_some()
        && integer_in(get("maxSquadSessions"), bounds::MAX_SQUAD_SESSIONS).is_some()
        && (get("maxPerRepo").is_none()
            || integer_in(get("maxPerRepo"), bounds::MAX_PER_REPO).is_some())
        && number_in(get("minFreeRamGb"), bounds::MIN_FREE_RAM_GB).is_some()
        && (get("minFreeDiskGb").is_none()
            || number_in(get("minFreeDiskGb"), bounds::MIN_FREE_DISK_GB).is_some())
        && is_bool(get("autoJudge"))
        && is_bool(get("compactSquad"))
        && is_bool(get("autoApproveNext"))
        && engine_of(get("engineLeader")).is_some()
        && engine_of(get("engineJudge")).is_some()
        && engine_of(get("engineWorker")).is_some()
        && is_claude_model(get("claudeModelLeader")).is_some()
        && is_claude_model(get("claudeModelJudge")).is_some()
        && integer_in(get("maxClaudeRuns"), bounds::MAX_CLAUDE_RUNS).is_some()
        && integer_in(get("maxAgyRuns"), bounds::MAX_AGY_RUNS).is_some()
        && integer_in(get("claudeMaxTurns"), bounds::CLAUDE_MAX_TURNS).is_some()
        && number_in(get("claudeMaxBudgetUsd"), bounds::CLAUDE_MAX_BUDGET_USD).is_some()
        && permission_of(get("claudePermission")).is_some()
        && is_claude_allowed_tools(get("claudeAllowedTools"))
        && is_claude_worker_mcp(get("claudeWorkerMcp"))
}

/// Keeps each valid stored tool pattern in order; a stored value that is not a list falls back.
fn parse_allowed_tools(value: Option<&Value>, fallback: &[String]) -> Vec<String> {
    let Some(items) = value.and_then(Value::as_array) else {
        return fallback.to_vec();
    };
    items
        .iter()
        .filter(|item| is_claude_allowed_tool(item))
        .filter_map(|item| item.as_str().map(str::to_owned))
        .take(CLAUDE_ALLOWED_TOOL_MAX_COUNT)
        .collect()
}

/// Keeps each valid stored server name once, in order; anything but a list keeps none.
fn parse_worker_mcp(value: Option<&Value>) -> Vec<String> {
    let Some(items) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut names: Vec<String> = Vec::new();
    for item in items.iter().filter(|item| is_claude_mcp_server_name(item)) {
        if let Some(name) = item
            .as_str()
            .filter(|name| !names.iter().any(|kept| kept == name))
        {
            names.push(name.to_owned());
        }
    }
    names.truncate(CLAUDE_WORKER_MCP_MAX_COUNT);
    names
}

/// The legacy `brain` field: an engine for the leader and the judge when theirs are unset.
fn legacy_brain(map: &Map<String, Value>) -> Option<&str> {
    map.get("brain")
        .and_then(Value::as_str)
        .filter(|brain| matches!(*brain, "omp" | "claude"))
}

/// `parseSquadSettings`: reads a stored settings object (`None` for `undefined`), keeping each
/// valid field and defaulting the rest.
#[must_use]
pub fn parse_squad_settings(value: Option<&Value>) -> SquadSettings {
    let base = squad_settings_default();
    let Some(map) = value.and_then(Value::as_object) else {
        return base;
    };
    let get = |key: &str| map.get(key);
    let flag = |key: &str, fallback: bool| get(key).and_then(Value::as_bool).unwrap_or(fallback);
    let brain = legacy_brain(map);
    let worker = engine_of(get("engineWorker"))
        .or_else(|| (get("preferClaude") == Some(&Value::Bool(true))).then_some("claude"));
    SquadSettings {
        max_parallel: integer_in(get("maxParallel"), bounds::MAX_PARALLEL)
            .unwrap_or(base.max_parallel),
        max_squad_sessions: integer_in(get("maxSquadSessions"), bounds::MAX_SQUAD_SESSIONS)
            .unwrap_or(base.max_squad_sessions),
        max_per_repo: integer_in(get("maxPerRepo"), bounds::MAX_PER_REPO).or(base.max_per_repo),
        min_free_ram_gb: number_in(get("minFreeRamGb"), bounds::MIN_FREE_RAM_GB)
            .unwrap_or(base.min_free_ram_gb),
        min_free_disk_gb: number_in(get("minFreeDiskGb"), bounds::MIN_FREE_DISK_GB)
            .or(base.min_free_disk_gb),
        auto_judge: flag("autoJudge", base.auto_judge),
        compact_squad: flag("compactSquad", base.compact_squad),
        auto_approve_next: flag("autoApproveNext", base.auto_approve_next),
        engine_leader: engine_of(get("engineLeader"))
            .or(brain)
            .map_or(base.engine_leader, leader_engine),
        engine_judge: engine_of(get("engineJudge"))
            .or(brain)
            .map_or(base.engine_judge, judge_engine),
        claude_model_leader: is_claude_model(get("claudeModelLeader"))
            .map_or(base.claude_model_leader, str::to_owned),
        claude_model_judge: is_claude_model(get("claudeModelJudge"))
            .map_or(base.claude_model_judge, str::to_owned),
        engine_worker: worker.map_or(base.engine_worker, worker_engine),
        max_claude_runs: integer_in(get("maxClaudeRuns"), bounds::MAX_CLAUDE_RUNS)
            .unwrap_or(base.max_claude_runs),
        max_agy_runs: integer_in(get("maxAgyRuns"), bounds::MAX_AGY_RUNS)
            .unwrap_or(base.max_agy_runs),
        claude_max_turns: integer_in(get("claudeMaxTurns"), bounds::CLAUDE_MAX_TURNS)
            .unwrap_or(base.claude_max_turns),
        claude_max_budget_usd: number_in(get("claudeMaxBudgetUsd"), bounds::CLAUDE_MAX_BUDGET_USD)
            .unwrap_or(base.claude_max_budget_usd),
        claude_permission: permission_of(get("claudePermission")).unwrap_or(base.claude_permission),
        claude_allowed_tools: parse_allowed_tools(
            get("claudeAllowedTools"),
            &base.claude_allowed_tools,
        ),
        claude_worker_mcp: parse_worker_mcp(get("claudeWorkerMcp")),
    }
}
