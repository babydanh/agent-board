//! Ports of `server/__tests__/sessionProgress.test.ts`.

use std::fs::OpenOptions;
use std::io::Write;

use serde_json::{Value, json};

use super::progress::{
    SessionFacts, SessionProgress, TranscriptFacts, TranscriptLimits, TranscriptProgress,
    progress_of_todo, request_from_transcript_line, todo_from_transcript_line,
};
use super::test_support::TempDir;

fn omp_todo_line(tasks: &Value) -> String {
    json!({"type": "message", "message": {"role": "toolResult", "toolName": "todo",
        "content": [{"type": "text", "text": "…"}], "details": {"op": "done", "phases": [{"name": "Pha", "tasks": tasks}]}}})
    .to_string()
}

fn claude_todo_line(todos: &[(&str, &str)]) -> String {
    let todos: Vec<Value> = todos
        .iter()
        .map(|(content, status)| json!({"content": content, "status": status, "activeForm": content}))
        .collect();
    json!({"type": "assistant", "message": {"role": "assistant",
        "content": [{"type": "tool_use", "id": "t1", "name": "TodoWrite", "input": {"todos": todos}}]}})
    .to_string()
}

fn progress(done: i64, total: i64, current: Option<&str>) -> SessionProgress {
    SessionProgress {
        done,
        total,
        current: current.map(str::to_owned),
        blocked: None,
    }
}

fn append(file: &str, text: &str) {
    OpenOptions::new()
        .append(true)
        .open(file)
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
}

fn typed_omp(text: &str) -> String {
    format!(
        "{}\n",
        json!({"type": "message", "message": {"role": "user", "content": [{"type": "text", "text": text}], "attribution": "user"}})
    )
}

#[test]
fn reads_an_omp_todo_result_without_abandoned_tasks_with_the_blocked_one_and_its_reason() {
    let todo = todo_from_transcript_line(&omp_todo_line(&json!([
        {"content": "Sửa API", "status": "completed"},
        {"content": "Sửa Web", "status": "in_progress"},
        {"content": "Gộp main", "status": "blocked", "blocker": "chờ người dùng cho phép"},
        {"content": "Bỏ", "status": "abandoned"},
    ])))
    .unwrap();
    assert_eq!(
        progress_of_todo(&todo),
        Some(SessionProgress {
            done: 1,
            total: 3,
            current: Some("Sửa Web".to_owned()),
            blocked: Some("Gộp main: chờ người dùng cho phép".to_owned())
        })
    );
}

#[test]
fn reads_a_claude_todo_write_and_names_the_next_pending_task() {
    let todo = todo_from_transcript_line(&claude_todo_line(&[
        ("Viết test", "completed"),
        ("Chạy test", "pending"),
    ]))
    .unwrap();
    assert_eq!(
        progress_of_todo(&todo),
        Some(progress(1, 2, Some("Chạy test")))
    );
}

#[test]
fn ignores_other_lines_and_an_empty_list() {
    assert!(
        todo_from_transcript_line(
            r#"{"type":"message","message":{"role":"user","content":"todo"}}"#
        )
        .is_none()
    );
    let empty = todo_from_transcript_line(&omp_todo_line(&json!([]))).unwrap();
    assert_eq!(progress_of_todo(&empty), None);
}

#[test]
fn reads_what_the_user_typed_and_nothing_an_agent_a_tool_or_a_wrapper_wrote() {
    let omp = |attribution: &str, text: &str| {
        json!({"type": "message", "message": {"role": "user", "content": [{"type": "text", "text": text}], "attribution": attribution}}).to_string()
    };
    let claude = |content: Value, extra: Value| {
        let mut entry = json!({"type": "user", "message": {"role": "user", "content": content}});
        if let (Some(entry), Some(extra)) = (entry.as_object_mut(), extra.as_object()) {
            entry.extend(extra.clone());
        }
        entry.to_string()
    };
    assert_eq!(
        request_from_transcript_line(&omp("user", "  sửa  nút\n đăng nhập ")).as_deref(),
        Some("sửa nút đăng nhập")
    );
    assert_eq!(
        request_from_transcript_line(&omp("agent", "thông báo hệ thống")),
        None
    );
    assert_eq!(
        request_from_transcript_line(&claude(json!("thêm popup"), json!({}))).as_deref(),
        Some("thêm popup")
    );
    assert_eq!(
        request_from_transcript_line(&claude(
            json!([{"type": "tool_result", "content": "ok"}]),
            json!({})
        )),
        None
    );
    assert_eq!(
        request_from_transcript_line(&claude(
            json!("<command-name>/clear</command-name>"),
            json!({})
        )),
        None
    );
    assert_eq!(
        request_from_transcript_line(&claude(
            json!("<system-reminder>nhắc</system-reminder>"),
            json!({})
        )),
        None
    );
    assert_eq!(
        request_from_transcript_line(&claude(json!("<div> này lệch, sửa giúp"), json!({})))
            .as_deref(),
        Some("<div> này lệch, sửa giúp")
    );
    assert_eq!(
        request_from_transcript_line(&claude(
            json!("việc của subagent"),
            json!({"isSidechain": true})
        )),
        None
    );
    let long = request_from_transcript_line(&claude(json!("x".repeat(400)), json!({}))).unwrap();
    assert_eq!(long.encode_utf16().count(), 300);
    assert_eq!(
        request_from_transcript_line(&claude(json!("tóm tắt"), json!({"isCompactSummary": true}))),
        None
    );
    assert_eq!(
        request_from_transcript_line(&claude(json!("peer"), json!({"isMeta": true}))),
        None
    );
    assert_eq!(
        request_from_transcript_line(&claude(
            json!("<pasted_content id=\"f1d4\">\nKhảo sát luồng sửa VĐV\n</pasted_content> làm đi"),
            json!({"promptSource": "typed"})
        ))
        .as_deref(),
        Some("Khảo sát luồng sửa VĐV làm đi")
    );
    assert_eq!(
        request_from_transcript_line(&claude(
            json!("<task-notification>x</task-notification>"),
            json!({"promptSource": "system"})
        )),
        None
    );
    assert_eq!(
        request_from_transcript_line(&claude(
            json!("[Request interrupted by user for tool use]"),
            json!({})
        )),
        None
    );
    assert_eq!(
        request_from_transcript_line(&claude(
            json!("rồi lên staging"),
            json!({"promptSource": "queued"})
        ))
        .as_deref(),
        Some("rồi lên staging")
    );
}

#[tokio::test]
async fn keeps_the_newest_list_reads_only_what_was_appended_and_waits_for_a_half_written_line() {
    let dir = TempDir::new("progress-append");
    let file = dir.join(&["session.jsonl"]);
    let first = omp_todo_line(
        &json!([{"content": "A", "status": "in_progress"}, {"content": "B", "status": "pending"}]),
    );
    std::fs::write(&file, format!("{first}\n{{\"type\":\"x\"}}\n")).unwrap();
    let read = TranscriptProgress::new();
    let only = |p| TranscriptFacts {
        progress: Some(p),
        ..TranscriptFacts::default()
    };
    assert_eq!(read.read(&file).await, only(progress(0, 2, Some("A"))));

    let next = omp_todo_line(
        &json!([{"content": "A", "status": "completed"}, {"content": "B", "status": "in_progress"}]),
    );
    let cut = next.char_indices().nth(40).unwrap().0;
    append(&file, &next[..cut]);
    assert_eq!(read.read(&file).await, only(progress(0, 2, Some("A"))));
    append(&file, &format!("{}\n", &next[cut..]));
    assert_eq!(read.read(&file).await, only(progress(1, 2, Some("B"))));
    append(&file, &typed_omp("sửa popup"));
    assert_eq!(
        read.read(&file).await,
        TranscriptFacts {
            progress: Some(progress(1, 2, Some("B"))),
            request: Some("sửa popup".to_owned()),
            recent_requests: Some(vec!["sửa popup".to_owned()]),
            ..TranscriptFacts::default()
        }
    );
    append(&file, &typed_omp("làm tiếp"));
    assert_eq!(
        read.read(&file).await,
        TranscriptFacts {
            progress: Some(progress(1, 2, Some("B"))),
            request: Some("sửa popup".to_owned()),
            last_request: Some("làm tiếp".to_owned()),
            recent_requests: Some(vec!["làm tiếp".to_owned(), "sửa popup".to_owned()]),
            ..TranscriptFacts::default()
        }
    );
    for text in ["a", "b", "c", "d"] {
        append(&file, &typed_omp(text));
    }
    assert_eq!(
        read.read(&file).await.recent_requests.unwrap(),
        vec!["d", "c", "b", "a", "làm tiếp"]
    );
    assert_eq!(
        read.read(&dir.join(&["missing.jsonl"])).await,
        TranscriptFacts::default()
    );
}

#[tokio::test]
async fn reads_a_long_transcript_from_its_tail_and_skips_a_line_too_long_to_be_a_todo_list() {
    let dir = TempDir::new("progress-tail");
    let file = dir.join(&["session.jsonl"]);
    let old = omp_todo_line(&json!([{"content": "Cũ", "status": "in_progress"}]));
    let recent = omp_todo_line(&json!([{"content": "Mới", "status": "in_progress"}]));
    std::fs::write(&file, format!("{old}\n{}\n{recent}\n", "x".repeat(5000))).unwrap();
    let tail = u64::try_from(recent.encode_utf16().count()).unwrap() + 200;
    let read = TranscriptProgress::with_limits(TranscriptLimits {
        tail_bytes: tail,
        max_line_bytes: 1000,
    });
    assert_eq!(
        read.read(&file).await.progress,
        Some(progress(0, 1, Some("Mới")))
    );
    let done = omp_todo_line(&json!([{"content": "Mới", "status": "completed"}]));
    append(&file, &format!("{}\n{done}\n", "y".repeat(3000)));
    assert_eq!(
        read.read(&file).await,
        TranscriptFacts {
            progress: Some(progress(1, 1, None)),
            ..TranscriptFacts::default()
        }
    );
}

#[tokio::test]
async fn reports_a_turn_cut_off_by_an_error_until_the_agent_answers_again() {
    let dir = TempDir::new("progress-error");
    let file = dir.join(&["session.jsonl"]);
    let limit = "You've hit your session limit · resets 8:50pm (Asia/Bangkok)";
    let claude_error = json!({"type": "assistant", "isApiErrorMessage": true, "error": "rate_limit", "message": {"role": "assistant", "content": [{"type": "text", "text": limit}]}});
    let notice = json!({"type": "user", "promptSource": "system", "message": {"role": "user", "content": "<task-notification>xong</task-notification>"}});
    std::fs::write(
        &file,
        format!(
            "{}\n{claude_error}\n{notice}\n",
            claude_todo_line(&[("A", "in_progress")])
        ),
    )
    .unwrap();
    let read = TranscriptProgress::new();
    assert_eq!(
        read.read(&file).await,
        TranscriptFacts {
            progress: Some(progress(0, 1, Some("A"))),
            interrupted: Some(limit.to_owned()),
            ..TranscriptFacts::default()
        }
    );
    append(
        &file,
        &format!(
            "{}\n",
            json!({"type": "assistant", "message": {"role": "assistant", "content": [{"type": "text", "text": "Làm tiếp"}]}})
        ),
    );
    assert_eq!(
        read.read(&file).await,
        TranscriptFacts {
            progress: Some(progress(0, 1, Some("A"))),
            last_reply: Some("Làm tiếp".to_owned()),
            ..TranscriptFacts::default()
        }
    );
    let omp = |stop: &str, error: Option<&str>| {
        let mut message = json!({"role": "assistant", "content": [], "stopReason": stop});
        if let Some(error) = error {
            message["errorMessage"] = json!(error);
        }
        format!("{}\n", json!({"type": "message", "message": message}))
    };
    let usage = "Codex error event: The usage limit has been reached (code=usage_limit_reached)";
    append(&file, &omp("error", Some(usage)));
    assert_eq!(read.read(&file).await.interrupted.as_deref(), Some(usage));
    append(
        &file,
        &format!(
            "{}{}",
            omp("stop", None),
            omp("aborted", Some("Interrupted by user"))
        ),
    );
    assert_eq!(read.read(&file).await.interrupted, None);
}

#[tokio::test]
async fn finds_the_first_request_at_the_head_of_a_transcript_read_only_from_its_tail() {
    let dir = TempDir::new("progress-head");
    let file = dir.join(&["session.jsonl"]);
    let typed = |text: &str| {
        json!({"type": "user", "message": {"role": "user", "content": text}}).to_string()
    };
    std::fs::write(
        &file,
        format!(
            "{}\n{}\n{}\n",
            typed("việc ban đầu"),
            "x".repeat(5000),
            typed("câu gần đây")
        ),
    )
    .unwrap();
    let read = TranscriptProgress::with_limits(TranscriptLimits {
        tail_bytes: 200,
        max_line_bytes: 1000,
    });
    assert_eq!(
        read.read(&file).await,
        TranscriptFacts {
            request: Some("việc ban đầu".to_owned()),
            last_request: Some("câu gần đây".to_owned()),
            recent_requests: Some(vec!["câu gần đây".to_owned()]),
            ..TranscriptFacts::default()
        }
    );
}

#[tokio::test]
async fn keeps_the_newest_answer_with_text_never_a_tool_call_a_subagent_or_an_api_error() {
    let dir = TempDir::new("progress-reply");
    let file = dir.join(&["session.jsonl"]);
    let omp = |text: &str| {
        json!({"type": "message", "message": {"role": "assistant", "content": [{"type": "text", "text": text}]}}).to_string()
    };
    let sidechain = json!({"type": "assistant", "isSidechain": true, "message": {"role": "assistant", "content": [{"type": "text", "text": "subagent nói"}]}});
    let api_error = json!({"type": "assistant", "isApiErrorMessage": true, "message": {"role": "assistant", "content": [{"type": "text", "text": "rate limit"}]}});
    std::fs::write(
        &file,
        format!(
            "{}\n{}\n{sidechain}\n{api_error}\n",
            omp("Đã sửa xong popup, test 12/12 PASS."),
            claude_todo_line(&[("A", "completed")])
        ),
    )
    .unwrap();
    let read = TranscriptProgress::new();
    assert_eq!(
        read.read(&file).await.last_reply.as_deref(),
        Some("Đã sửa xong popup, test 12/12 PASS.")
    );
    append(&file, &format!("{}\n", omp(&"x".repeat(5000))));
    let long = read.read(&file).await.last_reply.unwrap();
    assert_eq!(long.encode_utf16().count(), 1200);
    assert!(long.ends_with('…'));
}

#[tokio::test]
async fn a_claude_session_id_should_find_its_transcript_under_the_projects_folder() {
    let dir = TempDir::new("progress-claude");
    let id = "3d6cdbd2-f152-406b-98d2-c936b1a582b8";
    std::fs::create_dir_all(dir.path().join("V--w")).unwrap();
    let file = dir.join(&["V--w", &format!("{id}.jsonl")]);
    std::fs::write(
        &file,
        format!(
            "{}\n",
            json!({"type": "user", "message": {"role": "user", "content": "làm việc"}})
        ),
    )
    .unwrap();
    let facts = SessionFacts::with_projects_dir(dir.path().to_path_buf());
    assert_eq!(
        facts.transcript_file(id).await.as_deref(),
        Some(file.as_str())
    );
    assert_eq!(facts.transcript_file("not-a-uuid").await, None);
    assert_eq!(facts.facts(id).await.request.as_deref(), Some("làm việc"));
}
