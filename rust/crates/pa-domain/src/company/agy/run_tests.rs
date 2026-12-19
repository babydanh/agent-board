use serde_json::json;

use super::cli::DeniedAction;
use super::run::{Run, denied_message};

const MAX: usize = 4000;

fn result(status: &str, response: &str) -> String {
    json!({"event": "result", "result": {"status": status, "response": response}}).to_string()
}

#[test]
fn a_new_run_should_be_running_with_the_conversation_it_continues() {
    let run = Run::new(Some("conv-0"));
    let view = run.view("r1");
    assert_eq!(view["state"], "running");
    assert_eq!(view["started"], false);
    assert_eq!(view["conversationId"], "conv-0");
    assert!(view.get("pid").is_none());
    assert!(Run::new(None).view("r")["conversationId"].is_null());
}

#[test]
fn progress_and_the_init_line_should_update_the_view() {
    let mut run = Run::new(None);
    assert!(run.on_line(&json!({"event": "init", "conversation_id": "c9"}).to_string()));
    assert_eq!(run.view("r")["conversationId"], "c9");
    let step =
        json!({"event": "step_update", "step_update": {"text_delta": "Đang làm"}}).to_string();
    assert!(run.on_line(&step));
    assert!(!run.on_line(&step));
    assert_eq!(run.view("r")["progress"], "Đang làm");
}

#[test]
fn a_success_with_exit_zero_should_finish_with_the_trimmed_clipped_response() {
    let mut run = Run::new(None);
    run.on_line(&result("SUCCESS", "  Đã xong  "));
    assert!(run.on_close(Some(0), MAX));
    assert_eq!(run.view("r")["state"], "finished");
    assert_eq!(run.view("r")["result"], "Đã xong");
}

#[test]
fn an_empty_success_should_fail_with_the_denied_permission_message() {
    let mut run = Run::new(None);
    run.on_line(&result("SUCCESS", "  "));
    run.on_close(Some(0), MAX);
    assert_eq!(run.view("r")["state"], "failed");
    let error = run.view("r")["error"].as_str().expect("error").to_owned();
    assert!(error.starts_with("Antigravity không trả lời gì"), "{error}");
}

#[test]
fn the_denied_message_should_name_what_agy_refused() {
    let denied = [
        DeniedAction {
            action: "write".to_owned(),
            display_name: "Write file".to_owned(),
        },
        DeniedAction {
            action: "write".to_owned(),
            display_name: "Write file".to_owned(),
        },
        DeniedAction {
            action: "command".to_owned(),
            display_name: "git push".to_owned(),
        },
    ];
    let message = denied_message(&denied);
    assert!(
        message
            .starts_with("Antigravity bị chặn quyền Write file, git push nên không làm được gì."),
        "{message}"
    );
    assert!(message.contains(r#""write(<lệnh>)" hoặc "write(regex:...)", "command(<lệnh>)" hoặc "command(regex:...)""#), "{message}");
}

#[test]
fn a_failed_result_or_a_missing_result_should_fail_with_the_reason() {
    let mut with_error = Run::new(None);
    with_error.on_line(
        &json!({"event": "result", "result": {"status": "ERROR", "error": "hết quota"}})
            .to_string(),
    );
    with_error.on_close(Some(1), MAX);
    assert_eq!(with_error.view("r")["error"], "hết quota");

    let mut with_status = Run::new(None);
    with_status.on_line(&result("CANCELLED", ""));
    with_status.on_close(Some(0), MAX);
    assert_eq!(
        with_status.view("r")["error"],
        "Antigravity gặp lỗi. CANCELLED"
    );

    let mut none = Run::new(None);
    none.on_close(Some(0), MAX);
    assert_eq!(
        none.view("r")["error"],
        "Antigravity kết thúc nhưng không trả về kết quả."
    );

    let mut bad_exit = Run::new(None);
    bad_exit.on_line(&result("SUCCESS", "ok"));
    bad_exit.on_close(Some(2), MAX);
    assert_eq!(bad_exit.view("r")["state"], "failed");
}

#[test]
fn a_long_error_should_be_clipped_to_300_characters() {
    let mut run = Run::new(None);
    run.on_line(
        &json!({"event": "result", "result": {"status": "ERROR", "error": "e".repeat(500)}})
            .to_string(),
    );
    run.on_close(Some(1), MAX);
    assert_eq!(
        run.view("r")["error"]
            .as_str()
            .expect("error")
            .chars()
            .count(),
        300
    );
}

#[test]
fn timeout_kill_and_output_overflow_should_end_a_run_once() {
    let mut timeout = Run::new(None);
    assert!(timeout.on_timeout());
    assert_eq!(
        timeout.view("r")["error"],
        "Antigravity chạy quá lâu và đã bị dừng."
    );
    assert!(!timeout.on_kill());

    let mut killed = Run::new(None);
    assert!(killed.on_kill());
    assert_eq!(killed.view("r")["state"], "killed");

    let mut overflow = Run::new(None);
    assert!(overflow.on_output_overflow());
    assert_eq!(overflow.view("r")["error"], "Antigravity gặp lỗi.");
    assert!(!overflow.on_close(Some(0), MAX));
}

#[test]
fn a_spawn_failure_should_name_a_missing_program_or_carry_the_clipped_detail() {
    let mut missing = Run::new(None);
    missing.on_spawn_error(true, "");
    assert_eq!(
        missing.view("r")["error"],
        "Không tìm thấy lệnh agy. Cài Antigravity CLI rồi chạy lại."
    );
    let mut other = Run::new(None);
    other.on_spawn_error(false, &"d".repeat(400));
    assert_eq!(other.view("r")["error"], "d".repeat(300));
}
