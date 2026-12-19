use serde_json::json;

use super::cli::{
    AUTH_ARGS, AuthState, COMMAND, DENIED_TOOLS, NO_MCP_CONFIG, RunArgs, StreamEvent, clip_text,
    parse_auth_status, parse_stream_line, parse_turn_output, run_args, status_label, turn_args,
};

const SESSION: &str = "6f1c2b1e-0000-4000-8000-000000000001";
const MCP_PATH: &str = "C:/Temp/pixel-agents-claude-mcp-run-1.json";

fn base(tools: &[String]) -> RunArgs<'_> {
    RunArgs {
        edit: true,
        permission: "acceptEdits",
        allowed_tools: tools,
        session_id: SESSION,
        resume: false,
        agent: None,
        max_turns: "40",
        max_budget_usd: "3",
        mcp_config_path: MCP_PATH,
    }
}

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

fn at(args: &[String], flag: &str) -> usize {
    args.iter()
        .position(|arg| arg == flag)
        .expect("flag present")
}

#[test]
fn run_args_should_open_an_edit_session_in_accept_edits_with_session_id() {
    let mut expected = s(&[
        "-p",
        "--output-format",
        "stream-json",
        "--verbose",
        "--permission-prompts",
        "none",
        "--permission-mode",
        "acceptEdits",
        "--max-turns",
        "40",
        "--max-budget-usd",
        "3",
        "--strict-mcp-config",
        "--mcp-config",
        MCP_PATH,
        "--disallowedTools",
    ]);
    expected.extend(DENIED_TOOLS.iter().map(|tool| (*tool).to_owned()));
    expected.extend(s(&["--session-id", SESSION]));
    assert_eq!(run_args(&base(&[])), expected);
}

#[test]
fn run_args_should_deny_the_work_losing_git_commands_in_the_node_order() {
    assert_eq!(
        DENIED_TOOLS,
        [
            "Bash(git push*)",
            "Bash(git reset --hard*)",
            "Bash(git stash*)",
            "Bash(git clean*)",
            "Bash(git checkout -- *)",
            "Bash(git restore*)",
            "Bash(git branch -D*)",
            "Bash(git worktree remove*)",
        ]
    );
}

#[test]
fn run_args_should_pass_each_allowed_tool_as_its_own_element_after_the_flag() {
    let tools = s(&["Bash(git status*)", "Bash(npm run *)"]);
    let args = run_args(&RunArgs {
        permission: "auto",
        ..base(&tools)
    });
    let flag = at(&args, "--allowedTools");
    assert_eq!(
        args[flag..flag + 3],
        s(&["--allowedTools", "Bash(git status*)", "Bash(npm run *)"])
    );
    assert_eq!(args[args.len() - 2..], s(&["--session-id", SESSION]));
}

#[test]
fn run_args_should_pass_no_allowed_tools_for_an_empty_list() {
    assert!(!run_args(&base(&[])).contains(&"--allowedTools".to_owned()));
}

#[test]
fn run_args_should_run_a_read_in_plan_mode_without_an_allowlist() {
    let tools = s(&["Bash(npm run *)"]);
    let args = run_args(&RunArgs {
        edit: false,
        permission: "auto",
        ..base(&tools)
    });
    assert_eq!(args[at(&args, "--permission-mode") + 1], "plan");
    assert!(!args.contains(&"--allowedTools".to_owned()));
    assert!(!args.contains(&"Bash(npm run *)".to_owned()));
}

#[test]
fn run_args_should_resume_instead_of_opening_a_session() {
    let args = run_args(&RunArgs {
        resume: true,
        ..base(&[])
    });
    assert_eq!(args[args.len() - 2..], s(&["--resume", SESSION]));
    assert!(!args.contains(&"--session-id".to_owned()));
}

#[test]
fn run_args_should_put_the_agent_after_the_allowlist_and_before_the_session_flag() {
    let tools = s(&["Edit"]);
    let args = run_args(&RunArgs {
        agent: Some("reviewer"),
        ..base(&tools)
    });
    assert_eq!(
        args[args.len() - 6..],
        s(&[
            "--allowedTools",
            "Edit",
            "--agent",
            "reviewer",
            "--session-id",
            SESSION
        ])
    );
}

#[test]
fn run_args_should_pass_the_config_path_never_its_json() {
    let args = run_args(&base(&[]));
    let flag = at(&args, "--strict-mcp-config");
    assert_eq!(
        args[flag..flag + 4],
        s(&[
            "--strict-mcp-config",
            "--mcp-config",
            MCP_PATH,
            "--disallowedTools"
        ])
    );
    assert!(!args.join(" ").contains("mcpServers"));
}

#[test]
fn turn_args_should_run_print_mode_with_no_tools_no_mcp_and_two_turns() {
    assert_eq!(
        turn_args("opus", "{\"type\":\"object\"}"),
        s(&[
            "-p",
            "--tools",
            "",
            "--strict-mcp-config",
            "--mcp-config",
            NO_MCP_CONFIG,
            "--disallowedTools",
            "mcp__*",
            "--no-session-persistence",
            "--disable-slash-commands",
            "--output-format",
            "json",
            "--json-schema",
            "{\"type\":\"object\"}",
            "--model",
            "opus",
            "--max-turns",
            "2",
        ])
    );
}

#[test]
fn the_program_and_auth_argv_should_be_the_claude_cli_ones() {
    assert_eq!(COMMAND, "claude");
    assert_eq!(AUTH_ARGS, ["auth", "status"]);
}

#[test]
fn parse_auth_status_should_read_a_signed_in_account() {
    assert_eq!(
        parse_auth_status(Some(0), r#"{"loggedIn":true,"authMethod":"claude.ai"}"#),
        AuthState::SignedIn
    );
}

#[test]
fn parse_auth_status_should_let_the_json_decide_over_the_exit_code() {
    assert_eq!(
        parse_auth_status(Some(1), r#"{"loggedIn":true,"authMethod":"claude.ai"}"#),
        AuthState::SignedIn
    );
    assert_eq!(
        parse_auth_status(Some(1), r#"{"loggedIn":false,"authMethod":"none"}"#),
        AuthState::SignedOut
    );
}

#[test]
fn parse_auth_status_should_read_a_method_none_or_missing_as_signed_out() {
    assert_eq!(
        parse_auth_status(Some(0), r#"{"loggedIn":true,"authMethod":"none"}"#),
        AuthState::SignedOut
    );
    assert_eq!(
        parse_auth_status(Some(0), r#"{"loggedIn":true}"#),
        AuthState::SignedOut
    );
    assert_eq!(
        parse_auth_status(Some(0), r#"{"authMethod":"claude.ai"}"#),
        AuthState::SignedOut
    );
    assert_eq!(
        parse_auth_status(Some(0), r#"{"loggedIn":"true","authMethod":"claude.ai"}"#),
        AuthState::SignedOut
    );
}

#[test]
fn parse_auth_status_should_read_non_object_output_and_a_killed_probe_as_unknown() {
    assert_eq!(parse_auth_status(Some(0), "not json"), AuthState::Unknown);
    assert_eq!(parse_auth_status(Some(0), "[1,2]"), AuthState::Unknown);
    assert_eq!(
        parse_auth_status(Some(1), "Error: not logged in"),
        AuthState::Unknown
    );
    assert_eq!(
        parse_auth_status(None, r#"{"loggedIn":true,"authMethod":"claude.ai"}"#),
        AuthState::Unknown
    );
}

#[test]
fn status_label_should_be_the_vietnamese_line_of_each_state() {
    assert_eq!(status_label(AuthState::Missing), "Claude Code: chưa cài");
    assert_eq!(
        status_label(AuthState::SignedOut),
        "Claude Code: chưa đăng nhập — chạy `claude` để đăng nhập"
    );
    assert_eq!(
        status_label(AuthState::SignedIn),
        "Claude Code: đã đăng nhập (gói Claude)"
    );
    assert_eq!(
        status_label(AuthState::Unknown),
        "Claude Code: chưa kiểm tra"
    );
    assert_eq!(AuthState::SignedOut.as_str(), "signed_out");
}

#[test]
fn parse_stream_line_should_read_the_init_event() {
    let line = json!({"type": "system", "subtype": "init", "session_id": SESSION}).to_string();
    assert_eq!(
        parse_stream_line(&line),
        Some(StreamEvent::Init {
            session_id: Some(SESSION.to_owned())
        })
    );
}

#[test]
fn parse_stream_line_should_read_the_latest_text_block_as_progress() {
    let line = json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "Đang đọc tệp"}]}}).to_string();
    assert_eq!(
        parse_stream_line(&line),
        Some(StreamEvent::Progress {
            text: "Đang đọc tệp".to_owned()
        })
    );
}

#[test]
fn parse_stream_line_should_read_a_tool_use_block_as_the_tool_it_runs() {
    let line = json!({"type": "assistant", "message": {"content": [
        {"type": "text", "text": "Sửa tệp"}, {"type": "tool_use", "name": "Edit"}]}})
    .to_string();
    assert_eq!(
        parse_stream_line(&line),
        Some(StreamEvent::Progress {
            text: "Dùng công cụ: Edit".to_owned()
        })
    );
}

#[test]
fn parse_stream_line_should_clip_progress_to_300_characters() {
    let line = json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "a".repeat(400)}]}}).to_string();
    let Some(StreamEvent::Progress { text }) = parse_stream_line(&line) else {
        panic!("progress expected");
    };
    assert_eq!(text.chars().count(), 300);
}

#[test]
fn parse_stream_line_should_read_the_result_event() {
    let line = json!({"type": "result", "subtype": "success", "is_error": false, "result": "xong",
        "session_id": SESSION, "permission_denials": [{}]})
    .to_string();
    assert_eq!(
        parse_stream_line(&line),
        Some(StreamEvent::Result {
            is_error: false,
            subtype: "success".to_owned(),
            result_text: "xong".to_owned(),
            session_id: Some(SESSION.to_owned()),
            permission_denials: 1,
        })
    );
}

#[test]
fn parse_stream_line_should_read_unknown_malformed_and_empty_lines_as_nothing() {
    for line in [
        "",
        "not json",
        "[1,2]",
        r#"{"type":"user"}"#,
        r#"{"type":"assistant"}"#,
    ] {
        assert_eq!(parse_stream_line(line), None, "{line}");
    }
}

#[test]
fn parse_turn_output_should_return_the_structured_output_as_compact_json_in_its_order() {
    let stdout = r#"{"type":"result","is_error":false,"result":"","structured_output":{ "zeta": 1, "alpha": [1, 2] }}"#;
    assert_eq!(
        parse_turn_output(stdout),
        Ok(r#"{"zeta":1,"alpha":[1,2]}"#.to_owned())
    );
}

#[test]
fn parse_turn_output_should_return_the_trimmed_result_text_without_structured_output() {
    let stdout = json!({"type": "result", "is_error": false, "result": "  Kế hoạch  "}).to_string();
    assert_eq!(parse_turn_output(&stdout), Ok("Kế hoạch".to_owned()));
}

#[test]
fn parse_turn_output_should_take_the_last_result_line() {
    let stdout = format!(
        "{}\n{}\n",
        json!({"type": "result", "is_error": false, "result": "cũ"}),
        json!({"type": "result", "is_error": false, "result": "mới"})
    );
    assert_eq!(parse_turn_output(&stdout), Ok("mới".to_owned()));
}

#[test]
fn parse_turn_output_should_return_the_error_text_of_an_error_result() {
    let stdout = json!({"type": "result", "is_error": true, "result": "Hết hạn mức"}).to_string();
    assert_eq!(parse_turn_output(&stdout), Err("Hết hạn mức".to_owned()));
    let empty = json!({"type": "result", "is_error": true, "result": ""}).to_string();
    assert_eq!(
        parse_turn_output(&empty),
        Err("Claude Code gặp lỗi.".to_owned())
    );
}

#[test]
fn parse_turn_output_should_report_no_result_and_an_empty_answer() {
    assert_eq!(
        parse_turn_output(""),
        Err("Claude Code không trả về kết quả.".to_owned())
    );
    assert_eq!(
        parse_turn_output("garbage\nmore garbage"),
        Err("Claude Code không trả về kết quả.".to_owned())
    );
    let blank = json!({"type": "result", "is_error": false, "result": "   "}).to_string();
    assert_eq!(
        parse_turn_output(&blank),
        Err("Claude Code trả về rỗng.".to_owned())
    );
}

#[test]
fn parse_turn_output_should_read_one_multi_line_document() {
    let stdout =
        serde_json::to_string_pretty(&json!({"type": "result", "is_error": false, "result": "ok"}))
            .unwrap();
    assert_eq!(parse_turn_output(&stdout), Ok("ok".to_owned()));
}

#[test]
fn clip_text_should_keep_short_text_and_clip_long_text_by_code_points() {
    assert_eq!(clip_text("abc", 3), "abc");
    assert_eq!(clip_text("abcdef", 4), "abcd");
    assert_eq!(clip_text("abcdef", 0), "");
    assert_eq!(clip_text("a😀b", 2), "a😀");
    assert_eq!(clip_text("😀😀", 1), "😀");
}
