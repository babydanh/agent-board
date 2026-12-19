//! The scan of transcript lines: what each entry type contributes to the summary.

use pa_protocol::messages::AgentToolUsage;
use serde_json::Value;

use crate::company::session_files::js_trim;

const SKILL_PREFIX: &str = "skill://";

/// Working state while scanning entries; only the fields the summary needs are kept.
#[derive(Default)]
pub(super) struct ScanState {
    pub(super) session_cwd: Option<String>,
    pub(super) model: Option<String>,
    pub(super) thinking: Option<String>,
    /// Declared (declared + deferred) and active tool names of the latest request.
    pub(super) controls: Option<(Vec<String>, Vec<String>)>,
    /// Calls per tool name, in first-seen order.
    pub(super) counts: Vec<(String, i64)>,
    /// Skill names in first-use order, once each.
    pub(super) skills: Vec<String>,
}

/// `jsonField`: one property of a JSON object; anything else reads as absent.
fn field<'a>(parent: &'a Value, key: &str) -> Option<&'a Value> {
    parent.as_object()?.get(key)
}

fn non_empty_str(value: Option<&Value>) -> Option<&str> {
    value?.as_str().filter(|text| !text.is_empty())
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    let Some(items) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| item.as_str().map(str::to_owned))
        .collect()
}

/// Scans every line of `chunk` (a trailing fragment without a line feed counts as a line too).
pub(super) fn scan_lines(chunk: &[u8], state: &mut ScanState, count_usage: bool) {
    for line in chunk.split(|byte| *byte == b'\n') {
        scan_line(&String::from_utf8_lossy(line), state, count_usage);
    }
}

fn scan_line(line: &str, state: &mut ScanState, count_usage: bool) {
    if js_trim(line).is_empty() {
        return;
    }
    // A half-written line from a running omp is skipped; the next read sees it complete.
    let Ok(entry) = serde_json::from_str::<Value>(line) else {
        return;
    };
    match field(&entry, "type").and_then(Value::as_str) {
        Some("session") => {
            if state.session_cwd.is_none()
                && let Some(cwd) = non_empty_str(field(&entry, "cwd"))
            {
                state.session_cwd = Some(cwd.to_owned());
            }
        }
        Some("model_change") => {
            if let Some(model) = non_empty_str(field(&entry, "model")) {
                state.model = Some(model.to_owned());
            }
        }
        Some("thinking_level_change") => {
            if let Some(level) = non_empty_str(field(&entry, "thinkingLevel")) {
                state.thinking = Some(level.to_owned());
            }
        }
        Some("message") => {
            if let Some(message) = field(&entry, "message") {
                scan_message(message, state, count_usage);
            }
        }
        _ => {}
    }
}

/// Joins the provider and model the way `model_change` entries spell them: `provider/model`.
fn model_label(provider: Option<&str>, model: &str) -> String {
    match provider {
        Some(provider) if !model.contains('/') => format!("{provider}/{model}"),
        _ => model.to_owned(),
    }
}

fn scan_message(message: &Value, state: &mut ScanState, count_usage: bool) {
    if field(message, "role").and_then(Value::as_str) != Some("assistant") {
        return;
    }
    if let Some(model) = non_empty_str(field(message, "model")) {
        let provider = non_empty_str(field(message, "provider"));
        state.model = Some(model_label(provider, model));
    }
    let tools = field(message, "requestControls").and_then(|controls| field(controls, "tools"));
    if let Some(tools) = tools.filter(|tools| !tools.is_null()) {
        let mut declared = string_list(field(tools, "declared"));
        declared.extend(string_list(field(tools, "deferred")));
        state.controls = Some((declared, string_list(field(tools, "active"))));
    }
    let Some(content) = field(message, "content").and_then(Value::as_array) else {
        return;
    };
    if !count_usage {
        return;
    }
    for block in content {
        if field(block, "type").and_then(Value::as_str) != Some("toolCall") {
            continue;
        }
        let Some(name) = non_empty_str(field(block, "name")) else {
            continue;
        };
        count_call(&mut state.counts, name);
        if name == "read"
            && let Some(skill) = skill_name_of(field(block, "arguments"))
            && !state.skills.iter().any(|known| known == skill)
        {
            state.skills.push(skill.to_owned());
        }
    }
}

fn count_call(counts: &mut Vec<(String, i64)>, name: &str) {
    match counts.iter_mut().find(|(known, _)| known == name) {
        Some(slot) => slot.1 += 1,
        None => counts.push((name.to_owned(), 1)),
    }
}

/// `read` of `skill://<name>` or `skill://<name>/<file>` names the skill; anything else is not a skill.
fn skill_name_of(arguments: Option<&Value>) -> Option<&str> {
    let target = field(arguments?, "path")?.as_str()?;
    let name = target.strip_prefix(SKILL_PREFIX)?.split('/').next()?;
    (!name.is_empty()).then_some(name)
}

/// Most used first; equal counts by name in UTF-16 code unit order, as JS compares strings.
pub(super) fn ranked_usage(counts: Vec<(String, i64)>, limit: usize) -> Vec<AgentToolUsage> {
    let mut ranked = counts;
    ranked.sort_by(|(left, left_count), (right, right_count)| {
        right_count
            .cmp(left_count)
            .then_with(|| js_compare(left, right))
    });
    ranked
        .into_iter()
        .take(limit)
        .map(|(name, count)| AgentToolUsage { name, count })
        .collect()
}

/// JavaScript's default string order: by UTF-16 code unit.
pub(super) fn js_compare(left: &str, right: &str) -> std::cmp::Ordering {
    left.encode_utf16().cmp(right.encode_utf16())
}
