//! Ports `server/__tests__/squadSettings.test.ts`.

use pa_protocol::messages::{
    SquadSettingsClaudePermission, SquadSettingsEngineJudge, SquadSettingsEngineLeader,
    SquadSettingsEngineWorker,
};
use serde_json::{Value, json};

use super::settings::{is_squad_settings, parse_squad_settings, squad_settings_default};

fn valid() -> Value {
    json!({
        "maxParallel": 12, "maxSquadSessions": 12, "maxPerRepo": 4, "minFreeRamGb": 2,
        "minFreeDiskGb": 10, "autoJudge": true, "autoApproveNext": false, "compactSquad": true,
        "engineLeader": "omp", "engineJudge": "omp", "engineWorker": "omp",
        "claudeModelLeader": "opus", "claudeModelJudge": "sonnet", "maxClaudeRuns": 2,
        "maxAgyRuns": 2, "claudeMaxTurns": 40, "claudeMaxBudgetUsd": 3, "claudePermission": "auto",
        "claudeAllowedTools": ["Bash(git status*)", "Bash(npm run *)"], "claudeWorkerMcp": ["github"]
    })
}

/// `{ ...VALID, key: value }`; `Value::Null` here stands for `undefined` and removes the key.
fn with(key: &str, value: Value) -> Value {
    let mut out = valid();
    let map = out.as_object_mut().unwrap();
    if value.is_null() {
        map.remove(key);
    } else {
        map.insert(key.to_owned(), value);
    }
    out
}

fn parse(value: &Value) -> pa_protocol::messages::SquadSettings {
    parse_squad_settings(Some(value))
}

// squadSettings.test.ts > parseSquadSettings > returns the defaults for a missing or non-object value
#[test]
fn parse_returns_defaults_for_a_missing_or_non_object_value() {
    assert_eq!(parse_squad_settings(None), squad_settings_default());
    assert_eq!(parse(&json!("bad")), squad_settings_default());
}

// squadSettings.test.ts > parseSquadSettings > defaults new settings on when an older settings file does not have them
#[test]
fn parse_defaults_new_settings_for_an_older_file() {
    assert!(parse(&json!({ "autoJudge": false })).compact_squad);
    assert_eq!(
        parse(&json!({ "maxParallel": 4, "maxSquadSessions": 3 })).max_per_repo,
        Some(4)
    );
}

// squadSettings.test.ts > parseSquadSettings > keeps each valid field and defaults each invalid one
#[test]
fn parse_keeps_valid_fields_and_defaults_invalid_ones() {
    let parsed = parse(&json!({
        "maxParallel": 25, "maxSquadSessions": 2, "minFreeRamGb": 1.5, "autoJudge": "yes",
        "autoApproveNext": true, "engineLeader": "claude", "claudeModelLeader": "haiku",
        "maxClaudeRuns": 9, "claudeMaxBudgetUsd": 0.05
    }));
    let mut expected = squad_settings_default();
    expected.max_squad_sessions = 2;
    expected.min_free_ram_gb = 1.5;
    expected.auto_approve_next = true;
    expected.engine_leader = SquadSettingsEngineLeader::Claude;
    expected.claude_model_leader = "haiku".to_owned();
    assert_eq!(parsed, expected);
}

// squadSettings.test.ts > parseSquadSettings > defaults the optional disk threshold and keeps valid fractional values
#[test]
fn parse_defaults_the_disk_threshold_and_keeps_fractions() {
    assert_eq!(parse(&json!({})).min_free_disk_gb, Some(10.0));
    assert_eq!(
        parse(&json!({ "minFreeDiskGb": 20.5 })).min_free_disk_gb,
        Some(20.5)
    );
    assert_eq!(
        parse(&json!({ "minFreeDiskGb": 501 })).min_free_disk_gb,
        Some(10.0)
    );
}

// squadSettings.test.ts > parseSquadSettings > migrates legacy engines while preferring valid current fields
#[test]
fn parse_migrates_legacy_engines_and_prefers_current_fields() {
    let legacy = parse(&json!({ "brain": "claude", "preferClaude": true }));
    assert_eq!(legacy.engine_leader, SquadSettingsEngineLeader::Claude);
    assert_eq!(legacy.engine_judge, SquadSettingsEngineJudge::Claude);
    assert_eq!(legacy.engine_worker, SquadSettingsEngineWorker::Claude);
    let current = parse(&json!({
        "brain": "claude", "preferClaude": true, "engineLeader": "agy", "engineJudge": "omp",
        "engineWorker": "agy"
    }));
    assert_eq!(current.engine_leader, SquadSettingsEngineLeader::Agy);
    assert_eq!(current.engine_judge, SquadSettingsEngineJudge::Omp);
    assert_eq!(current.engine_worker, SquadSettingsEngineWorker::Agy);
}

// squadSettings.test.ts > parseSquadSettings > keeps each valid tool pattern in order and drops the invalid ones
#[test]
fn parse_keeps_valid_tool_patterns_in_order() {
    let parsed = parse(&json!({
        "claudePermission": "acceptEdits",
        "claudeAllowedTools": ["Bash(git status*)", "Bash(", "Edit", "Bash(a(b))", 42, ""]
    }));
    assert_eq!(
        parsed.claude_permission,
        SquadSettingsClaudePermission::AcceptEdits
    );
    assert_eq!(parsed.claude_allowed_tools, ["Bash(git status*)", "Edit"]);
}

// squadSettings.test.ts > parseSquadSettings > defaults an unknown permission mode and a stored value that is not a list
#[test]
fn parse_defaults_an_unknown_permission_and_a_non_list() {
    let parsed =
        parse(&json!({ "claudePermission": "bypassPermissions", "claudeAllowedTools": "Edit" }));
    let defaults = squad_settings_default();
    assert_eq!(parsed.claude_permission, defaults.claude_permission);
    assert_eq!(parsed.claude_allowed_tools, defaults.claude_allowed_tools);
}

// squadSettings.test.ts > parseSquadSettings > caps the allowlist at 32 patterns
#[test]
fn parse_caps_the_allowlist_at_32() {
    let many: Vec<String> = (0..40).map(|i| format!("Bash(cmd{i}*)")).collect();
    let kept = parse(&json!({ "claudeAllowedTools": many })).claude_allowed_tools;
    assert_eq!(kept.len(), 32);
    assert_eq!(kept[0], "Bash(cmd0*)");
}

// squadSettings.test.ts > parseSquadSettings > gives each caller its own copy of the default allowlist
#[test]
fn parse_gives_each_caller_its_own_default_allowlist() {
    let mut parsed = parse_squad_settings(None);
    parsed.claude_allowed_tools.push("Edit".to_owned());
    assert!(
        !squad_settings_default()
            .claude_allowed_tools
            .contains(&"Edit".to_owned())
    );
}

// squadSettings.test.ts > parseSquadSettings > keeps valid, unique MCP server names and drops the rest
#[test]
fn parse_keeps_valid_unique_mcp_names() {
    let parsed =
        parse(&json!({ "claudeWorkerMcp": ["github", "github", "", 42, "x".repeat(65), "docs"] }));
    assert_eq!(parsed.claude_worker_mcp, ["github", "docs"]);
}

// squadSettings.test.ts > parseSquadSettings > defaults the worker MCP list to none, and to none when the stored value is not a list
#[test]
fn parse_defaults_the_worker_mcp_list_to_none() {
    assert_eq!(parse_squad_settings(None).claude_worker_mcp.len(), 0);
    assert_eq!(
        parse(&json!({ "claudeWorkerMcp": "github" }))
            .claude_worker_mcp
            .len(),
        0
    );
}

// squadSettings.test.ts > parseSquadSettings > caps the worker MCP list at 32 names and gives each caller its own copy
#[test]
fn parse_caps_the_worker_mcp_list_at_32() {
    let many: Vec<String> = (0..40).map(|i| format!("server-{i}")).collect();
    let kept = parse(&json!({ "claudeWorkerMcp": many })).claude_worker_mcp;
    assert_eq!(kept.len(), 32);
    assert_eq!(kept[0], "server-0");
    let mut parsed = parse_squad_settings(None);
    parsed.claude_worker_mcp.push("github".to_owned());
    assert_eq!(squad_settings_default().claude_worker_mcp.len(), 0);
}

// squadSettings.test.ts > isSquadSettings > accepts a complete, in-range value
#[test]
fn is_squad_settings_accepts_a_complete_value() {
    assert!(is_squad_settings(&valid()));
}

// squadSettings.test.ts > isSquadSettings > accepts bounds and an older settings object without maxPerRepo
#[test]
fn is_squad_settings_accepts_bounds_and_no_max_per_repo() {
    let mut at_max = valid();
    at_max["maxParallel"] = json!(24);
    at_max["maxSquadSessions"] = json!(24);
    at_max["maxPerRepo"] = json!(8);
    assert!(is_squad_settings(&at_max));
    let mut at_min = valid();
    at_min["maxParallel"] = json!(1);
    at_min["maxSquadSessions"] = json!(0);
    assert!(is_squad_settings(&at_min));
    assert!(is_squad_settings(&with("minFreeDiskGb", Value::Null)));
}

// squadSettings.test.ts > isSquadSettings > refuses values outside bounds or a fraction for an integer setting
#[test]
fn is_squad_settings_refuses_out_of_bounds_values() {
    for (key, value) in [
        ("maxParallel", json!(0)),
        ("maxParallel", json!(2.5)),
        ("maxSquadSessions", json!(25)),
        ("maxPerRepo", json!(9)),
        ("minFreeRamGb", json!(-1)),
        ("minFreeDiskGb", json!(-1)),
        ("minFreeDiskGb", json!(501)),
        ("autoJudge", Value::Null),
        ("compactSquad", Value::Null),
        ("maxAgyRuns", json!(0)),
        ("maxAgyRuns", json!(5)),
    ] {
        assert!(
            !is_squad_settings(&with(key, value.clone())),
            "{key} = {value}"
        );
    }
    assert!(!is_squad_settings(&Value::Null));
}

// squadSettings.test.ts > isSquadSettings > refuses an unknown permission mode or a tool pattern that is not one
#[test]
fn is_squad_settings_refuses_an_unknown_permission_or_tool_pattern() {
    assert!(!is_squad_settings(&with("claudePermission", json!("plan"))));
    assert!(!is_squad_settings(&with(
        "claudeAllowedTools",
        json!(["Bash("])
    )));
    assert!(!is_squad_settings(&with(
        "claudeAllowedTools",
        json!(["--dangerously-skip-permissions"])
    )));
}

// squadSettings.test.ts > isSquadSettings > accepts an empty allowlist and refuses more than 32 patterns
#[test]
fn is_squad_settings_accepts_an_empty_allowlist_and_refuses_33() {
    assert!(is_squad_settings(&with("claudeAllowedTools", json!([]))));
    let many: Vec<String> = (0..33).map(|i| format!("Bash(cmd{i}*)")).collect();
    assert!(!is_squad_settings(&with("claudeAllowedTools", json!(many))));
}

// squadSettings.test.ts > isSquadSettings > accepts an empty MCP list and refuses names that are not strings, too long, or repeated
#[test]
fn is_squad_settings_checks_the_mcp_list() {
    assert!(is_squad_settings(&with("claudeWorkerMcp", json!([]))));
    assert!(!is_squad_settings(&with(
        "claudeWorkerMcp",
        json!(["github", "github"])
    )));
    assert!(!is_squad_settings(&with("claudeWorkerMcp", json!([""]))));
    assert!(!is_squad_settings(&with(
        "claudeWorkerMcp",
        json!(["x".repeat(65)])
    )));
    assert!(!is_squad_settings(&with("claudeWorkerMcp", json!([42]))));
    assert!(!is_squad_settings(&with("claudeWorkerMcp", Value::Null)));
}
