use serde_json::json;

use super::omp::{
    LeaderError, LiveReader, Phase, leader_args, leader_text_from_output, process_error,
};

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

fn agent_end(messages: &serde_json::Value) -> String {
    json!({"type": "agent_end", "messages": messages}).to_string()
}

#[test]
fn leader_args_should_run_omp_print_mode_without_tools_or_extensions() {
    assert_eq!(
        leader_args(&s(&["omp.js"]), "p/m", Some("high"), "C:/t/prompt.md"),
        s(&[
            "omp.js",
            "-p",
            "--no-session",
            "--no-tools",
            "--no-extensions",
            "--no-skills",
            "--no-rules",
            "--no-title",
            "--mode",
            "json",
            "--model",
            "p/m",
            "--thinking",
            "high",
            "@C:/t/prompt.md",
        ])
    );
    let args = leader_args(&[], "p/m", None, "x");
    assert!(!args.contains(&"--thinking".to_owned()));
}

#[test]
fn the_text_should_be_the_last_assistant_message_text_parts_joined_and_trimmed() {
    let stdout = format!(
        "noise\n{}\n{}\n",
        agent_end(&json!([{"role": "assistant", "content": [{"type": "text", "text": "cũ"}]}])),
        agent_end(&json!([
            {"role": "user", "content": []},
            {"role": "assistant", "content": [{"type": "text", "text": " Kế "}, {"type": "thinking", "text": "x"}, {"type": "text", "text": "hoạch "}]},
        ])),
    );
    assert_eq!(
        leader_text_from_output(&stdout, "Đội trưởng"),
        Ok("Kế hoạch".to_owned())
    );
}

#[test]
fn no_agent_end_or_no_assistant_message_should_read_as_no_answer() {
    let none = Err(LeaderError("Đội trưởng không trả lời. Thử lại.".to_owned()));
    assert_eq!(leader_text_from_output("", "Đội trưởng"), none);
    assert_eq!(
        leader_text_from_output(&agent_end(&json!([{"role": "user"}])), "Đội trưởng"),
        none
    );
}

#[test]
fn an_error_or_aborted_stop_should_carry_the_clipped_error_message() {
    let stdout =
        agent_end(&json!([{"role": "assistant", "stopReason": "error", "errorMessage": "quota"}]));
    assert_eq!(
        leader_text_from_output(&stdout, "Giám khảo"),
        Err(LeaderError("Giám khảo gặp lỗi: quota. Thử lại.".to_owned()))
    );
    let bare = agent_end(&json!([{"role": "assistant", "stopReason": "aborted"}]));
    assert_eq!(
        leader_text_from_output(&bare, "Giám khảo"),
        Err(LeaderError("Giám khảo gặp lỗi. Thử lại.".to_owned()))
    );
}

#[test]
fn an_empty_answer_should_read_as_empty() {
    let stdout =
        agent_end(&json!([{"role": "assistant", "content": [{"type": "text", "text": "  "}]}]));
    assert_eq!(
        leader_text_from_output(&stdout, "Đội trưởng"),
        Err(LeaderError("Đội trưởng trả về rỗng. Thử lại.".to_owned()))
    );
}

#[test]
fn process_error_should_name_an_abort_a_timeout_or_the_stderr() {
    assert_eq!(
        process_error(false, true, "", "m", "Đội trưởng"),
        LeaderError("Đội trưởng đã dừng.".to_owned())
    );
    assert_eq!(
        process_error(true, false, "", "m", "Đội trưởng"),
        LeaderError("Đội trưởng trả lời quá lâu (hơn 4 phút). Thử lại.".to_owned())
    );
    assert_eq!(
        process_error(false, false, " boom \n", "m", "Đội trưởng"),
        LeaderError("Đội trưởng không chạy được: boom".to_owned())
    );
    assert_eq!(
        process_error(false, false, "", "spawn omp ENOENT", "Đội trưởng"),
        LeaderError("Đội trưởng không chạy được: spawn omp ENOENT".to_owned())
    );
}

fn update(kind: &str, delta: &str) -> String {
    json!({"type": "message_update", "assistantMessageEvent": {"type": kind, "delta": delta}})
        .to_string()
        + "\n"
}

#[test]
fn the_live_reader_should_count_thinking_and_then_show_the_answer_tail() {
    let mut reader = LiveReader::new();
    let live = reader
        .on_chunk(&update("thinking_delta", "abcd"), 5_000)
        .expect("first update");
    assert_eq!(
        (live.phase, live.chars, live.text),
        (Phase::Thinking, 4, None)
    );
    let live = reader
        .on_chunk(&update("text_delta", "xyz"), 6_500)
        .expect("later update");
    assert_eq!(
        (live.phase, live.chars, live.text.as_deref()),
        (Phase::Writing, 3, Some("xyz"))
    );
}

#[test]
fn the_live_reader_should_space_updates_one_second_apart() {
    let mut reader = LiveReader::new();
    assert!(
        reader
            .on_chunk(&update("thinking_delta", "a"), 1_000)
            .is_some()
    );
    assert!(
        reader
            .on_chunk(&update("thinking_delta", "b"), 1_500)
            .is_none()
    );
    // The skipped update still counts.
    let live = reader
        .on_chunk(&update("thinking_delta", "c"), 2_000)
        .expect("a second later");
    assert_eq!(live.chars, 3);
}

#[test]
fn the_live_reader_should_wait_for_a_whole_line_and_ignore_other_events() {
    let mut reader = LiveReader::new();
    let line = update("text_delta", "hi");
    let (head, tail) = line.split_at(20);
    assert!(reader.on_chunk(head, 1_000).is_none());
    assert!(reader.on_chunk(tail, 2_000).is_some());
    assert!(reader.on_chunk("{\"type\":\"other\"}\n", 9_000).is_none());
    assert!(
        reader
            .on_chunk("message_update but not json\n", 9_000)
            .is_none()
    );
}

#[test]
fn the_live_reader_should_keep_only_the_last_1500_characters_of_the_answer() {
    let mut reader = LiveReader::new();
    let live = reader
        .on_chunk(&update("text_delta", &"a".repeat(2000)), 1_000)
        .expect("update");
    assert_eq!(live.chars, 2000);
    assert_eq!(live.text.expect("text").chars().count(), 1500);
}
