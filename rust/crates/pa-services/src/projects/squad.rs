//! The setting rules `settingsLayers.ts` checks against (`validSetting`) and `squadSettings.ts`'s
//! `isSquadSettings`, over JSON as Node receives it. Lengths count UTF-16 units.

use serde_json::Value;

use crate::ledger::text::js_len;

use super::text::js_trim;

/// `SETTING_FIELDS`, in order.
pub(crate) const SETTING_FIELDS: [&str; 11] = [
    "engineLeader",
    "engineJudge",
    "engineWorker",
    "claudeModelLeader",
    "claudeModelJudge",
    "maxParallel",
    "maxPerRepo",
    "minFreeDiskGb",
    "maxClaudeRuns",
    "maxAgyRuns",
    "worktreePrepare",
];

/// `SQUAD_FIELDS`: every setting a folder's scheduler takes (all but `worktreePrepare`).
pub(crate) fn squad_fields() -> impl Iterator<Item = &'static str> {
    SETTING_FIELDS
        .into_iter()
        .filter(|field| *field != "worktreePrepare")
}

const MAX_PARALLEL: (f64, f64) = (1.0, 24.0);
const MAX_SQUAD_SESSIONS: (f64, f64) = (0.0, 24.0);
const MAX_PER_REPO: (f64, f64) = (1.0, 8.0);
const MIN_FREE_RAM_GB: (f64, f64) = (0.0, 256.0);
const MIN_FREE_DISK_GB: (f64, f64) = (0.0, 500.0);
const MAX_CLAUDE_RUNS: (f64, f64) = (1.0, 4.0);
const MAX_AGY_RUNS: (f64, f64) = (1.0, 4.0);
const CLAUDE_MAX_TURNS: (f64, f64) = (1.0, 200.0);
const CLAUDE_MAX_BUDGET_USD: (f64, f64) = (0.1, 50.0);
const ALLOWED_TOOLS_MAX_COUNT: usize = 32;
const ALLOWED_TOOL_MAX_LENGTH: usize = 120;
const WORKER_MCP_MAX_COUNT: usize = 32;
const MCP_NAME_MAX_CHARS: usize = 64;
const PREPARE_MAX_ARGS: usize = 128;
const PREPARE_ARG_MAX_LENGTH: usize = 4096;
const PREPARE_TIMEOUT_MS: (f64, f64) = (1_000.0, 600_000.0);

/// `SQUAD_SETTINGS_DEFAULT`'s value of a squad field, as JSON.
pub(crate) fn squad_default(field: &str) -> Value {
    match field {
        "engineLeader" | "engineJudge" | "engineWorker" => Value::from("omp"),
        "claudeModelLeader" => Value::from("opus"),
        "claudeModelJudge" => Value::from("sonnet"),
        "maxParallel" => Value::from(12),
        "maxPerRepo" => Value::from(4),
        "minFreeDiskGb" => Value::from(10),
        "maxClaudeRuns" | "maxAgyRuns" => Value::from(2),
        _ => Value::Null,
    }
}

/// The global layer (`createProjectSettingsServices`'s `globalSettings`): the scheduler's
/// defaults, without `maxPerRepo` or a prepare script.
pub(crate) fn global_layer() -> Vec<(&'static str, Value)> {
    squad_fields()
        .filter(|field| *field != "maxPerRepo")
        .map(|field| (field, squad_default(field)))
        .collect()
}

/// Two JSON values JavaScript's `!==` would call the same (numbers by value).
pub(crate) fn same_value(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        #[expect(clippy::float_cmp, reason = "JavaScript's `!==` on numbers is exact")]
        (Some(a), Some(b)) => a == b,
        _ => a == b,
    }
}

fn integer_in(value: &Value, (min, max): (f64, f64)) -> bool {
    value
        .as_f64()
        .is_some_and(|n| n.is_finite() && n.fract() == 0.0 && n >= min && n <= max)
}

fn number_in(value: &Value, (min, max): (f64, f64)) -> bool {
    value
        .as_f64()
        .is_some_and(|n| n.is_finite() && n >= min && n <= max)
}

fn is_engine(value: &Value) -> bool {
    matches!(value.as_str(), Some("omp" | "claude" | "agy"))
}

/// `/^[A-Za-z0-9][A-Za-z0-9._:/[\]-]{0,63}$/`.
pub(crate) fn is_model(value: &Value) -> bool {
    let Some(text) = value.as_str() else {
        return false;
    };
    let mut chars = text.chars();
    let first = chars.next().is_some_and(|ch| ch.is_ascii_alphanumeric());
    let rest_ok = chars.all(|ch| ch.is_ascii_alphanumeric() || "._:/[]-".contains(ch));
    first && rest_ok && text.len() <= 64
}

/// `/^[A-Za-z][A-Za-z0-9_]*(\([^()\n]*\))?$/` and at most 120 units.
fn is_allowed_tool(value: &Value) -> bool {
    let Some(text) = value.as_str() else {
        return false;
    };
    if js_len(text) > ALLOWED_TOOL_MAX_LENGTH {
        return false;
    }
    let name_end = text
        .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
        .unwrap_or(text.len());
    let (name, rest) = text.split_at(name_end);
    if !name
        .chars()
        .next()
        .is_some_and(|ch| ch.is_ascii_alphabetic())
    {
        return false;
    }
    rest.is_empty()
        || rest
            .strip_prefix('(')
            .and_then(|inner| inner.strip_suffix(')'))
            .is_some_and(|inner| !inner.contains(['(', ')', '\n']))
}

fn is_mcp_name(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|name| (1..=MCP_NAME_MAX_CHARS).contains(&js_len(name)))
}

fn is_worker_mcp(value: &Value) -> bool {
    let Some(items) = value.as_array() else {
        return false;
    };
    let mut seen = std::collections::HashSet::new();
    items.len() <= WORKER_MCP_MAX_COUNT
        && items.iter().all(is_mcp_name)
        && items.iter().all(|item| seen.insert(item.as_str()))
}

fn is_allowed_tools(value: &Value) -> bool {
    value.as_array().is_some_and(|items| {
        items.len() <= ALLOWED_TOOLS_MAX_COUNT && items.iter().all(is_allowed_tool)
    })
}

/// `worktreePrepare`: an argv run by exact name and a bounded timeout.
fn is_prepare_script(value: &Value) -> bool {
    let (Some(argv), Some(timeout)) = (
        value.get("argv").and_then(Value::as_array),
        value.get("timeoutMs"),
    ) else {
        return false;
    };
    let args_ok = argv.iter().all(|arg| {
        arg.as_str()
            .is_some_and(|text| js_len(text) <= PREPARE_ARG_MAX_LENGTH && !text.contains('\0'))
    });
    // The program is spawned by exact name: a pasted trailing newline made it a file that does not exist.
    let program_ok = argv
        .first()
        .and_then(Value::as_str)
        .is_some_and(|program| !program.is_empty() && js_trim(program) == program);
    value.is_object()
        && !argv.is_empty()
        && argv.len() <= PREPARE_MAX_ARGS
        && args_ok
        && program_ok
        && integer_in(timeout, PREPARE_TIMEOUT_MS)
}

/// `validSetting`; an unknown field is never valid.
pub(crate) fn valid_setting(field: &str, value: &Value) -> bool {
    match field {
        "engineLeader" | "engineJudge" | "engineWorker" => is_engine(value),
        "claudeModelLeader" | "claudeModelJudge" => is_model(value),
        "maxParallel" => integer_in(value, MAX_PARALLEL),
        "maxPerRepo" => integer_in(value, MAX_PER_REPO),
        "minFreeDiskGb" => number_in(value, MIN_FREE_DISK_GB),
        "maxClaudeRuns" => integer_in(value, MAX_CLAUDE_RUNS),
        "maxAgyRuns" => integer_in(value, MAX_AGY_RUNS),
        "worktreePrepare" => is_prepare_script(value),
        _ => false,
    }
}

fn optional(value: Option<&Value>, check: impl Fn(&Value) -> bool) -> bool {
    value.is_none_or(check)
}

/// `isSquadSettings`: complete and in range.
pub(crate) fn is_squad_settings(value: &Value) -> bool {
    let Some(settings) = value.as_object() else {
        return false;
    };
    let field = |key: &str| settings.get(key).unwrap_or(&Value::Null);
    let flag = |key: &str| field(key).is_boolean();
    integer_in(field("maxParallel"), MAX_PARALLEL)
        && integer_in(field("maxSquadSessions"), MAX_SQUAD_SESSIONS)
        && optional(settings.get("maxPerRepo"), |v| integer_in(v, MAX_PER_REPO))
        && number_in(field("minFreeRamGb"), MIN_FREE_RAM_GB)
        && optional(settings.get("minFreeDiskGb"), |v| {
            number_in(v, MIN_FREE_DISK_GB)
        })
        && flag("autoJudge")
        && flag("compactSquad")
        && flag("autoApproveNext")
        && ["engineLeader", "engineJudge", "engineWorker"]
            .iter()
            .all(|key| is_engine(field(key)))
        && is_model(field("claudeModelLeader"))
        && is_model(field("claudeModelJudge"))
        && integer_in(field("maxClaudeRuns"), MAX_CLAUDE_RUNS)
        && integer_in(field("maxAgyRuns"), MAX_AGY_RUNS)
        && integer_in(field("claudeMaxTurns"), CLAUDE_MAX_TURNS)
        && number_in(field("claudeMaxBudgetUsd"), CLAUDE_MAX_BUDGET_USD)
        && matches!(
            field("claudePermission").as_str(),
            Some("auto" | "acceptEdits")
        )
        && is_allowed_tools(field("claudeAllowedTools"))
        && is_worker_mcp(field("claudeWorkerMcp"))
}
