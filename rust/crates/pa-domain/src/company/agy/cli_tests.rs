use serde_json::json;

use super::cli::{
    COMMAND, DeniedAction, RUN_TIMEOUT_MS, ResultEvent, StreamEvent, parse_stream_line, worker_args,
};

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

#[test]
fn the_program_should_be_agy_with_a_thirty_minute_default_timeout() {
    assert_eq!(COMMAND, "agy");
    assert_eq!(RUN_TIMEOUT_MS, 30 * 60_000);
}

#[test]
fn worker_args_should_read_the_prompt_from_stdin_with_a_30m_print_timeout_by_default() {
    assert_eq!(
        worker_args(RUN_TIMEOUT_MS, None),
        s(&[
            "--output-format",
            "stream-json",
            "--input-format",
            "text",
            "--print-timeout",
            "30m"
        ])
    );
}

#[test]
fn worker_args_should_round_another_timeout_up_to_seconds() {
    assert_eq!(worker_args(1500, None)[5], "2s");
    assert_eq!(worker_args(4000, None)[5], "4s");
}

#[test]
fn worker_args_should_continue_a_conversation_when_one_is_given() {
    let args = worker_args(RUN_TIMEOUT_MS, Some("conv-1"));
    assert_eq!(args[args.len() - 2..], s(&["--conversation", "conv-1"]));
}

#[test]
fn parse_stream_line_should_read_the_conversation_beside_or_inside_init() {
    let beside = json!({"event": "init", "conversation_id": "c1"}).to_string();
    assert_eq!(
        parse_stream_line(&beside),
        Some(StreamEvent::Init {
            conversation_id: Some("c1".to_owned())
        })
    );
    let inside = json!({"event": "init", "init": {"conversation_id": "c2"}}).to_string();
    assert_eq!(
        parse_stream_line(&inside),
        Some(StreamEvent::Init {
            conversation_id: Some("c2".to_owned())
        })
    );
    let none = json!({"event": "init"}).to_string();
    assert_eq!(
        parse_stream_line(&none),
        Some(StreamEvent::Init {
            conversation_id: None
        })
    );
}

#[test]
fn parse_stream_line_should_join_the_step_type_and_text_delta_as_progress() {
    let both = json!({"event": "step_update", "step_update": {"step_type": " agent_response ", "text_delta": " Đang làm "}}).to_string();
    assert_eq!(
        parse_stream_line(&both),
        Some(StreamEvent::Progress {
            text: "agent_response: Đang làm".to_owned()
        })
    );
    let only_type =
        json!({"event": "step_update", "step_update": {"step_type": "tool"}}).to_string();
    assert_eq!(
        parse_stream_line(&only_type),
        Some(StreamEvent::Progress {
            text: "tool".to_owned()
        })
    );
    let only_text = json!({"event": "step_update", "step_update": {"text_delta": "x"}}).to_string();
    assert_eq!(
        parse_stream_line(&only_text),
        Some(StreamEvent::Progress {
            text: "x".to_owned()
        })
    );
    let empty = json!({"event": "step_update", "step_update": {}}).to_string();
    assert_eq!(parse_stream_line(&empty), None);
}

#[test]
fn parse_stream_line_should_clip_progress_to_300_characters() {
    let line =
        json!({"event": "step_update", "step_update": {"text_delta": "a".repeat(400)}}).to_string();
    let Some(StreamEvent::Progress { text }) = parse_stream_line(&line) else {
        panic!("progress expected")
    };
    assert_eq!(text.chars().count(), 300);
}

#[test]
fn parse_stream_line_should_read_the_result_with_its_denied_actions() {
    let line = json!({"event": "result", "result": {
        "status": "SUCCESS", "response": "xong", "error": "e",
        "denied_actions": [{"action": "write", "display_name": "Write file"}, {"action": "command"}, 3]}})
    .to_string();
    assert_eq!(
        parse_stream_line(&line),
        Some(StreamEvent::Result(ResultEvent {
            status: "SUCCESS".to_owned(),
            response: "xong".to_owned(),
            error: Some("e".to_owned()),
            denied_actions: vec![
                DeniedAction {
                    action: "write".to_owned(),
                    display_name: "Write file".to_owned()
                },
                DeniedAction {
                    action: "command".to_owned(),
                    display_name: "command".to_owned()
                },
            ],
        }))
    );
}

#[test]
fn parse_stream_line_should_read_unknown_and_malformed_lines_as_nothing() {
    for line in [
        "",
        "x",
        "[]",
        r#"{"event":"other"}"#,
        r#"{"event":"result"}"#,
        r#"{"event":"step_update"}"#,
    ] {
        assert_eq!(parse_stream_line(line), None, "{line}");
    }
}
