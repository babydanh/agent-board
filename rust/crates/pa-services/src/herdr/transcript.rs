//! What an omp session transcript says about its agent, from a bounded read
//! (port of `herdr/ompTranscript.ts`).

use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use pa_protocol::messages::{AgentSkillInfo, AgentToolInfo, AgentToolInfoSource, AgentToolUsage};
use serde_json::Value;

use super::json::{field, non_empty, str_field};

/// Bytes read from the start of a transcript: the session header and early settings.
const OMP_HEAD_BYTES: u64 = 64 * 1024;
/// Bytes read from the end of a transcript: the recent part that usage counts cover.
pub(crate) const OMP_TAIL_BYTES: u64 = 4 * 1024 * 1024;
const OMP_TOOL_USAGE_LIMIT: usize = 50;
const MCP_PREFIX: &str = "mcp__";
const SKILL_PREFIX: &str = "skill://";

/// `OmpTranscriptSummary`.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct TranscriptSummary {
    pub(crate) session_file: String,
    pub(crate) model: Option<String>,
    pub(crate) thinking: Option<String>,
    pub(crate) declared_tools: Vec<String>,
    pub(crate) active_tools: Vec<String>,
    /// Most used first, at most 50.
    pub(crate) tool_usage: Vec<(String, i64)>,
    /// First use first.
    pub(crate) skills_read: Vec<String>,
    /// Longer than head + tail: usage covers only the tail.
    pub(crate) truncated: bool,
}

#[derive(Default)]
struct ScanState {
    session_cwd: Option<String>,
    model: Option<String>,
    thinking: Option<String>,
    controls: Option<(Vec<String>, Vec<String>)>,
    counts: HashMap<String, i64>,
    skills: Vec<String>,
}

/// Reads a transcript without loading all of it; files up to head + tail are read whole.
///
/// # Errors
/// A path that is not an absolute `.jsonl` file, or a failed read.
pub(crate) fn read_omp_transcript(session_file: &str) -> std::io::Result<TranscriptSummary> {
    let path = Path::new(session_file);
    let jsonl = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("jsonl"));
    if !path.has_root() || !jsonl {
        return Err(std::io::Error::other(
            "Đường dẫn transcript omp không hợp lệ.",
        ));
    }
    let mut file = File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(std::io::Error::other("Transcript omp không phải là tệp."));
    }
    let size = meta.len();
    let mut state = ScanState::default();
    if size <= OMP_HEAD_BYTES + OMP_TAIL_BYTES {
        scan_lines(&read_range(&mut file, 0, size)?, &mut state, true);
        return Ok(summarize(session_file, state, false));
    }
    let head = read_range(&mut file, 0, OMP_HEAD_BYTES)?;
    scan_lines(drop_partial_last_line(&head), &mut state, false);
    let tail = read_range(&mut file, size - OMP_TAIL_BYTES, OMP_TAIL_BYTES)?;
    scan_lines(drop_partial_first_line(&tail), &mut state, true);
    Ok(summarize(session_file, state, true))
}

fn read_range(file: &mut File, position: u64, length: u64) -> std::io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(position))?;
    let mut buffer = Vec::new();
    file.take(length).read_to_end(&mut buffer)?;
    Ok(buffer)
}

fn drop_partial_last_line(chunk: &[u8]) -> &[u8] {
    chunk
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(&[][..], |last| &chunk[..last])
}

fn drop_partial_first_line(chunk: &[u8]) -> &[u8] {
    chunk
        .iter()
        .position(|&b| b == b'\n')
        .map_or(&[][..], |first| &chunk[first + 1..])
}

fn scan_lines(chunk: &[u8], state: &mut ScanState, count_usage: bool) {
    for line in chunk.split(|&b| b == b'\n') {
        scan_line(&String::from_utf8_lossy(line), state, count_usage);
    }
}

fn scan_line(line: &str, state: &mut ScanState, count_usage: bool) {
    if line.trim().is_empty() {
        return;
    }
    let Ok(entry) = serde_json::from_str::<Value>(line) else {
        // A half-written line from a running omp; the next read will see it complete.
        return;
    };
    match str_field(&entry, "type") {
        Some("session") => {
            if state.session_cwd.is_none() {
                state.session_cwd = non_empty(field(&entry, "cwd")).map(str::to_owned);
            }
        }
        Some("model_change") => {
            if let Some(model) = non_empty(field(&entry, "model")) {
                state.model = Some(model.to_owned());
            }
        }
        Some("thinking_level_change") => {
            if let Some(thinking) = non_empty(field(&entry, "thinkingLevel")) {
                state.thinking = Some(thinking.to_owned());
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

fn scan_message(message: &Value, state: &mut ScanState, count_usage: bool) {
    if str_field(message, "role") != Some("assistant") {
        return;
    }
    if let Some(model) = non_empty(field(message, "model")) {
        state.model = Some(model_label(field(message, "provider"), model));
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
        if str_field(block, "type") != Some("toolCall") {
            continue;
        }
        let Some(name) = non_empty(field(block, "name")) else {
            continue;
        };
        *state.counts.entry(name.to_owned()).or_insert(0) += 1;
        if name == "read"
            && let Some(skill) = field(block, "arguments").and_then(skill_name_of)
            && !state.skills.contains(&skill)
        {
            state.skills.push(skill);
        }
    }
}

fn summarize(session_file: &str, state: ScanState, truncated: bool) -> TranscriptSummary {
    let mut tool_usage: Vec<(String, i64)> = state.counts.into_iter().collect();
    tool_usage.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    tool_usage.truncate(OMP_TOOL_USAGE_LIMIT);
    let (declared_tools, active_tools) = state.controls.unwrap_or_default();
    TranscriptSummary {
        session_file: session_file.to_owned(),
        model: state.model,
        thinking: state.thinking,
        declared_tools,
        active_tools,
        tool_usage,
        skills_read: state.skills,
        truncated,
    }
}

/// `provider/model`, as `model_change` entries spell it.
fn model_label(provider: Option<&Value>, model: &str) -> String {
    match non_empty(provider) {
        Some(provider) if !model.contains('/') => format!("{provider}/{model}"),
        _ => model.to_owned(),
    }
}

/// `read` of `skill://<name>` or `skill://<name>/<file>` names the skill.
fn skill_name_of(args: &Value) -> Option<String> {
    let target = str_field(args, "path")?.strip_prefix(SKILL_PREFIX)?;
    let name = target.split('/').next().unwrap_or_default();
    (!name.is_empty()).then(|| name.to_owned())
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    value.and_then(Value::as_array).map_or_default(|items| {
        items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    })
}

/// `mcp__<server>_<tool>`: the server name ends at the first underscore after the prefix.
fn parse_mcp_tool_name(name: &str) -> Option<(&str, &str)> {
    let rest = name.strip_prefix(MCP_PREFIX)?;
    let cut = rest.find('_').filter(|&cut| cut > 0)?;
    Some((&rest[..cut], &rest[cut + 1..]))
}

/// The board-facing fields a transcript supplies to an `AgentInfo` (`ompAgentFields`).
pub(crate) struct OmpAgentFields {
    pub(crate) model: Option<String>,
    pub(crate) thinking: Option<String>,
    pub(crate) session_file: String,
    pub(crate) tools: Vec<AgentToolInfo>,
    pub(crate) skills: Vec<AgentSkillInfo>,
    pub(crate) tool_usage: Vec<AgentToolUsage>,
}

pub(crate) fn omp_agent_fields(summary: &TranscriptSummary) -> OmpAgentFields {
    let names: BTreeSet<&str> = summary
        .declared_tools
        .iter()
        .chain(&summary.active_tools)
        .map(String::as_str)
        .chain(summary.tool_usage.iter().map(|(name, _)| name.as_str()))
        .collect();
    let tools = names
        .into_iter()
        .map(|name| {
            tool_info(
                name,
                summary.active_tools.iter().any(|active| active == name),
            )
        })
        .collect();
    OmpAgentFields {
        model: summary.model.clone(),
        thinking: summary.thinking.clone(),
        session_file: summary.session_file.clone(),
        tools,
        skills: summary
            .skills_read
            .iter()
            .map(|name| AgentSkillInfo {
                name: name.clone(),
                description: None,
                used: true,
            })
            .collect(),
        tool_usage: summary
            .tool_usage
            .iter()
            .map(|(name, count)| AgentToolUsage {
                name: name.clone(),
                count: *count,
            })
            .collect(),
    }
}

fn tool_info(name: &str, active: bool) -> AgentToolInfo {
    // The transcript marks MCP tools by name only, so every other tool is reported as built-in.
    let mcp = parse_mcp_tool_name(name);
    AgentToolInfo {
        name: name.to_owned(),
        source: if mcp.is_some() {
            AgentToolInfoSource::Mcp
        } else {
            AgentToolInfoSource::Builtin
        },
        mcp_server: mcp.map(|(server, _)| server.to_owned()),
        active,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_tool_names_should_split_at_the_first_underscore() {
        assert_eq!(
            parse_mcp_tool_name("mcp__openviking_write"),
            Some(("openviking", "write"))
        );
        assert_eq!(parse_mcp_tool_name("mcp___x"), None);
    }

    #[test]
    fn a_relative_transcript_path_should_be_refused() {
        assert!(read_omp_transcript("session.jsonl").is_err());
    }

    #[test]
    fn usage_should_be_counted_most_used_first_with_skills_read() {
        let mut state = ScanState::default();
        let line = r#"{"type":"message","message":{"role":"assistant","provider":"anthropic","model":"claude-opus-5-5","content":[{"type":"toolCall","name":"read","arguments":{"path":"skill://lavish/x.md"}},{"type":"toolCall","name":"bash"},{"type":"toolCall","name":"bash"}]}}"#;
        scan_lines(line.as_bytes(), &mut state, true);
        let summary = summarize("/s.jsonl", state, false);
        assert_eq!(summary.model.as_deref(), Some("anthropic/claude-opus-5-5"));
        assert_eq!(
            summary.tool_usage,
            vec![("bash".to_owned(), 2), ("read".to_owned(), 1)]
        );
        assert_eq!(summary.skills_read, vec!["lavish".to_owned()]);
    }
}
