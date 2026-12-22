//! The Claude MCP server names and the worker run's `--mcp-config` JSON that work items build from
//! the sanitized Claude config the runners slice keeps (port of `claudeMcpServerNames` and
//! `claudeMcpConfigJson`, `claudeMcp.ts`). Pure; nothing here logs an entry.
//!
//! Deviation: `serde_json` here keeps no key order, so the entries copied into a run's config have
//! their keys sorted (the same servers and values; Claude Code reads them by name).

use std::collections::BTreeSet;

use pa_domain::company::claude::mcp::is_shareable_entry;
use serde_json::{Map, Value, json};

/// Longest server name the squad keeps, in characters.
const NAME_MAX_CHARS: usize = 64;
/// Most names the squad lists for one folder (the stub's `slice(0, CLAUDE_MCP_NAMES_MAX)`).
pub(super) const NAMES_MAX: usize = 200;

fn servers_of(owner: &Value) -> Map<String, Value> {
    match owner.get("mcpServers") {
        Some(Value::Object(servers)) if owner.is_object() => servers.clone(),
        _ => Map::new(),
    }
}

/// A project path as the config keys it: forward slashes, no trailing slash, case folded on Windows.
fn project_key(path: &str) -> String {
    let slashed = path.replace('\\', "/");
    let trimmed = slashed.trim_end_matches('/').to_owned();
    if cfg!(windows) {
        trimmed.to_lowercase()
    } else {
        trimmed
    }
}

/// The top level's servers, each replaced by the project's own entry when it has one.
fn visible_servers(config: &Value, project_path: &str) -> Map<String, Value> {
    let mut visible = servers_of(config);
    let wanted = project_key(project_path);
    if let Some(Value::Object(projects)) = config.get("projects") {
        // The first project whose key folds to the same path wins, as Node's index keeps the first.
        if let Some((_, entry)) = projects
            .iter()
            .find(|(path, _)| project_key(path) == wanted)
        {
            visible.extend(servers_of(entry));
        }
    }
    visible
}

fn is_name(name: &str) -> bool {
    let length = name.encode_utf16().count();
    (1..=NAME_MAX_CHARS).contains(&length)
}

/// The shareable server names runs in these project paths can load, sorted and capped.
pub(super) fn server_names(config: &Value, project_paths: &[String]) -> Vec<String> {
    let views: Vec<Map<String, Value>> = if project_paths.is_empty() {
        vec![servers_of(config)]
    } else {
        project_paths
            .iter()
            .map(|path| visible_servers(config, path))
            .collect()
    };
    let mut names = BTreeSet::new();
    for view in &views {
        for (name, entry) in view {
            if is_shareable_entry(entry) && is_name(name) {
                names.insert(name.clone());
            }
        }
    }
    names.into_iter().take(NAMES_MAX).collect()
}

/// The `--mcp-config` JSON for a worker run in `project_path` with only these shareable servers.
pub(super) fn config_json(config: &Value, project_path: &str, names: &[String]) -> String {
    let visible = visible_servers(config, project_path);
    let mut chosen = Map::new();
    for name in names {
        if let Some(entry) = visible.get(name).filter(|entry| is_shareable_entry(entry)) {
            chosen.entry(name.clone()).or_insert_with(|| entry.clone());
        }
    }
    json!({ "mcpServers": chosen }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Value {
        json!({
            "mcpServers": { "github": { "command": "gh-mcp" }, "leaky": { "headers": { "a": "b" } } },
            "projects": { "C:\\Work\\App\\": { "mcpServers": { "db": { "command": "db-mcp" } } } }
        })
    }

    #[test]
    fn server_names_should_list_shareable_top_level_and_project_servers() {
        let names = server_names(
            &config(),
            &[if cfg!(windows) {
                "c:/work/app"
            } else {
                "C:/Work/App"
            }
            .to_owned()],
        );
        assert_eq!(names, ["db", "github"]);
    }

    #[test]
    fn config_json_should_carry_only_the_chosen_shareable_servers() {
        let text = config_json(
            &config(),
            "/elsewhere",
            &["github".to_owned(), "leaky".to_owned()],
        );
        assert_eq!(text, r#"{"mcpServers":{"github":{"command":"gh-mcp"}}}"#);
    }
}
