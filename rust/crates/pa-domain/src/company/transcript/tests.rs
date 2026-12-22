#![expect(
    clippy::disallowed_methods,
    reason = "tests write real transcript files through std::fs"
)]

use std::path::{Path, PathBuf};

use pa_protocol::messages::{AgentSkillInfo, AgentToolInfo, AgentToolInfoSource, AgentToolUsage};
use serde_json::{Value, json};

use super::*;
use crate::company::store::std_fs::StdFs;
use crate::company::store::tests::TempHome;

/// Writes entries as JSON lines, then `raw_tail` as is, which may be a half-written line.
fn write_transcript(home: &TempHome, name: &str, entries: &[Value], raw_tail: &str) -> PathBuf {
    let file = home.0.join(format!("{name}.jsonl"));
    let body: Vec<String> = entries.iter().map(Value::to_string).collect();
    std::fs::write(&file, format!("{}\n{raw_tail}", body.join("\n"))).unwrap();
    file
}

/// An assistant message making the given tool calls, the way omp records them.
fn assistant(calls: &[(&str, Value)], extra: &Value) -> Value {
    let mut message = json!({
        "role": "assistant",
        "content": calls
            .iter()
            .map(|(name, args)| json!({"type": "toolCall", "id": "c", "name": name, "arguments": args}))
            .collect::<Vec<_>>(),
    });
    if let (Some(target), Some(source)) = (message.as_object_mut(), extra.as_object()) {
        target.extend(source.clone());
    }
    json!({"type": "message", "message": message})
}

fn usage(name: &str, count: i64) -> AgentToolUsage {
    AgentToolUsage {
        name: name.to_owned(),
        count,
    }
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| (*v).to_owned()).collect()
}

fn read(file: &Path) -> OmpTranscriptSummary {
    read_omp_transcript(&StdFs, file).unwrap()
}

fn controls() -> Value {
    json!({
        "provider": "anthropic",
        "model": "claude-opus-5-5",
        "requestControls": {"tools": {
            "declared": ["read", "bash"],
            "deferred": ["mcp__openviking_find"],
            "active": ["read", "bash"],
        }},
    })
}

// Node: "reads the header, model, thinking, tool usage, and skills of a short transcript"
#[test]
fn reads_the_header_model_thinking_tool_usage_and_skills_of_a_short_transcript() {
    let home = TempHome::new("transcript");
    let file = write_transcript(
        &home,
        "short",
        &[
            json!({"type": "session", "version": 3, "id": "s1", "cwd": "D:\\"}),
            json!({"type": "model_change", "model": "anthropic/claude-haiku-5-5"}),
            json!({"type": "thinking_level_change", "thinkingLevel": "xhigh"}),
            assistant(
                &[
                    ("read", json!({"path": "skill://lavish"})),
                    ("bash", json!({})),
                ],
                &controls(),
            ),
            assistant(
                &[
                    ("read", json!({"path": "skill://lavish/SKILL.md"})),
                    ("read", json!({"path": "src/a.ts"})),
                ],
                &json!({}),
            ),
        ],
        "",
    );
    let summary = read(&file);
    assert_eq!(
        summary,
        OmpTranscriptSummary {
            session_file: file.to_string_lossy().into_owned(),
            session_cwd: Some("D:\\".to_owned()),
            model: Some("anthropic/claude-opus-5-5".to_owned()),
            thinking: Some("xhigh".to_owned()),
            declared_tools: strings(&["read", "bash", "mcp__openviking_find"]),
            active_tools: strings(&["read", "bash"]),
            tool_usage: vec![usage("read", 3), usage("bash", 1)],
            skills_read: strings(&["lavish"]),
            truncated: false,
        }
    );
}

// Node: "gives the board fields with MCP servers, active flags, and skills"
#[test]
fn gives_the_board_fields_with_mcp_servers_active_flags_and_skills() {
    let home = TempHome::new("transcript");
    let file = write_transcript(
        &home,
        "fields",
        &[
            json!({"type": "model_change", "model": "anthropic/claude-opus-5-5"}),
            json!({"type": "thinking_level_change", "thinkingLevel": "high"}),
            assistant(
                &[
                    ("read", json!({"path": "skill://lavish"})),
                    ("bash", json!({})),
                ],
                &controls(),
            ),
        ],
        "",
    );
    let fields = omp_agent_fields(&read(&file));
    let tool = |name: &str, source, server: Option<&str>, active| AgentToolInfo {
        name: name.to_owned(),
        source,
        mcp_server: server.map(str::to_owned),
        active,
    };
    assert_eq!(
        fields,
        OmpAgentFields {
            model: Some("anthropic/claude-opus-5-5".to_owned()),
            thinking: Some("high".to_owned()),
            session_file: file.to_string_lossy().into_owned(),
            tools: vec![
                tool("bash", AgentToolInfoSource::Builtin, None, true),
                tool(
                    "mcp__openviking_find",
                    AgentToolInfoSource::Mcp,
                    Some("openviking"),
                    false
                ),
                tool("read", AgentToolInfoSource::Builtin, None, true),
            ],
            skills: vec![AgentSkillInfo {
                name: "lavish".to_owned(),
                description: None,
                used: true,
            }],
            tool_usage: vec![usage("bash", 1), usage("read", 1)],
        }
    );
}

// Node: "skips a half-written last line and any line that is not JSON"
#[test]
fn skips_a_half_written_last_line_and_any_line_that_is_not_json() {
    let home = TempHome::new("transcript");
    let file = write_transcript(
        &home,
        "torn",
        &[json!({"type": "model_change", "model": "anthropic/claude-haiku-5-5"})],
        "not json\n{\"type\":\"model_change\",\"model\":\"anthropic/claude-opus-5-5\"",
    );
    assert_eq!(
        read(&file).model.as_deref(),
        Some("anthropic/claude-haiku-5-5")
    );
}

// Node: "refuses paths that are not absolute .jsonl files"
#[test]
fn refuses_paths_that_are_not_absolute_jsonl_files() {
    let home = TempHome::new("transcript");
    let notes = home.0.join("notes.txt");
    let folder = home.0.join("folder.jsonl");
    std::fs::write(&notes, "{}\n").unwrap();
    std::fs::create_dir(&folder).unwrap();
    let failure = |path: &Path| read_omp_transcript(&StdFs, path).unwrap_err();
    assert!(matches!(
        failure(Path::new("relative.jsonl")),
        TranscriptError::InvalidPath
    ));
    assert!(matches!(failure(&notes), TranscriptError::InvalidPath));
    assert!(matches!(failure(&folder), TranscriptError::NotAFile));
    let TranscriptError::Io(error) = failure(&home.0.join("missing.jsonl")) else {
        panic!("a missing file is an IO error")
    };
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    assert_eq!(
        failure(&notes).to_string(),
        "Đường dẫn transcript omp không hợp lệ."
    );
    assert_eq!(
        failure(&folder).to_string(),
        "Transcript omp không phải là tệp."
    );
}

// Node: "counts usage from the tail of a long transcript and reads the header from its head"
#[test]
fn counts_usage_from_the_tail_of_a_long_transcript_and_reads_the_header_from_its_head() {
    let home = TempHome::new("transcript");
    let filler = "x".repeat(OMP_HEAD_BYTES + OMP_TAIL_BYTES);
    let file = write_transcript(
        &home,
        "long",
        &[
            json!({"type": "session", "version": 3, "id": "s1", "cwd": "D:\\"}),
            assistant(&[("grep", json!({}))], &json!({})),
            json!({"type": "custom", "data": filler}),
            json!({"type": "model_change", "model": "anthropic/claude-opus-5-5"}),
            assistant(
                &[
                    ("bash", json!({})),
                    ("bash", json!({})),
                    ("read", json!({"path": "skill://lavish"})),
                ],
                &json!({}),
            ),
        ],
        "",
    );
    let summary = read(&file);
    assert_eq!(summary.session_cwd.as_deref(), Some("D:\\"));
    assert_eq!(summary.model.as_deref(), Some("anthropic/claude-opus-5-5"));
    assert_eq!(summary.tool_usage, vec![usage("bash", 2), usage("read", 1)]);
    assert_eq!(summary.skills_read, strings(&["lavish"]));
    assert!(summary.truncated);
}

// Node: "keeps the most used 50 tools, most used first"
#[test]
fn keeps_the_most_used_50_tools_most_used_first() {
    let home = TempHome::new("transcript");
    let tools = OMP_TOOL_USAGE_LIMIT + 10;
    let entries: Vec<Value> = (0..tools)
        .map(|index| {
            let name = format!("tool_{index}");
            let calls: Vec<(&str, Value)> =
                (0..=index).map(|_| (name.as_str(), json!({}))).collect();
            assistant(&calls, &json!({}))
        })
        .collect();
    let file = write_transcript(&home, "many", &entries, "");
    let usage_list = read(&file).tool_usage;
    assert_eq!(usage_list.len(), OMP_TOOL_USAGE_LIMIT);
    let count = |n: usize| i64::try_from(n).unwrap();
    assert_eq!(
        usage_list[0],
        usage(&format!("tool_{}", tools - 1), count(tools))
    );
    assert_eq!(
        usage_list[OMP_TOOL_USAGE_LIMIT - 1],
        usage(
            &format!("tool_{}", tools - OMP_TOOL_USAGE_LIMIT),
            count(tools - OMP_TOOL_USAGE_LIMIT + 1)
        )
    );
}

#[test]
fn equal_counts_are_ordered_by_name() {
    let home = TempHome::new("transcript");
    let file = write_transcript(
        &home,
        "ties",
        &[assistant(
            &[
                ("zeta", json!({})),
                ("alpha", json!({})),
                ("mid", json!({})),
            ],
            &json!({}),
        )],
        "",
    );
    let names: Vec<String> = read(&file).tool_usage.into_iter().map(|u| u.name).collect();
    assert_eq!(names, strings(&["alpha", "mid", "zeta"]));
}

// Node: "splits the server at the first underscore after the prefix, as omp does"
#[test]
fn splits_the_server_at_the_first_underscore_after_the_prefix_as_omp_does() {
    assert_eq!(
        parse_mcp_tool_name("mcp__openviking_write"),
        Some(McpToolName {
            server: "openviking",
            tool: "write"
        })
    );
    assert_eq!(
        parse_mcp_tool_name("mcp__my_server_tool"),
        Some(McpToolName {
            server: "my",
            tool: "server_tool"
        })
    );
}

// Node: "returns undefined for names that are not MCP tools"
#[test]
fn returns_none_for_names_that_are_not_mcp_tools() {
    assert_eq!(parse_mcp_tool_name("read"), None);
    assert_eq!(parse_mcp_tool_name("mcp__noseparator"), None);
    assert_eq!(parse_mcp_tool_name("mcp___tool"), None);
}

#[test]
fn the_model_label_the_cwd_and_the_controls_follow_the_latest_entry() {
    let home = TempHome::new("transcript");
    let file = write_transcript(
        &home,
        "latest",
        &[
            json!({"type": "session", "cwd": "/first"}),
            json!({"type": "session", "cwd": "/second"}),
            json!({"type": "session", "cwd": ""}),
            json!({"type": "model_change", "model": ""}),
            // A message model that already has a provider prefix is kept as it is.
            assistant(
                &[],
                &json!({"provider": "other", "model": "vendor/model-1"}),
            ),
            // No provider: the bare model name.
            assistant(&[], &json!({"model": "bare-model"})),
            // A later request replaces the controls, and a non-assistant message changes nothing.
            assistant(
                &[],
                &json!({"requestControls": {"tools": {"declared": ["a", 7], "active": "no"}}}),
            ),
            json!({"type": "message", "message": {"role": "user", "model": "ignored"}}),
            json!({"type": "unknown"}),
        ],
        "",
    );
    let summary = read(&file);
    assert_eq!(summary.session_cwd.as_deref(), Some("/first"));
    assert_eq!(summary.model.as_deref(), Some("bare-model"));
    assert_eq!(summary.declared_tools, strings(&["a"]));
    assert_eq!(summary.active_tools.len(), 0);
    assert_eq!(summary.thinking, None);
}

#[test]
fn a_last_line_without_a_line_feed_is_read_when_the_file_is_short() {
    let home = TempHome::new("transcript");
    let file = home.0.join("nolf.jsonl");
    std::fs::write(&file, "{\"type\":\"model_change\",\"model\":\"p/m\"}").unwrap();
    assert_eq!(read(&file).model.as_deref(), Some("p/m"));
}

#[test]
fn only_read_calls_of_a_skill_url_name_a_skill() {
    let home = TempHome::new("transcript");
    let file = write_transcript(
        &home,
        "skills",
        &[assistant(
            &[
                ("read", json!({"path": "skill://one/SKILL.md"})),
                ("read", json!({"path": "skill://"})),
                ("read", json!({"path": 5})),
                ("bash", json!({"path": "skill://two"})),
                ("read", json!({"path": "skill://two"})),
                ("read", json!({"path": "skill://one"})),
            ],
            &json!({}),
        )],
        "",
    );
    assert_eq!(read(&file).skills_read, strings(&["one", "two"]));
}
