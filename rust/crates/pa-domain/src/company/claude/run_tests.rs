use super::run::{Run, RunState};

const RESULT_MAX: usize = 4000;

fn line(value: &serde_json::Value) -> String {
    value.to_string()
}

fn result_line(is_error: bool, text: &str) -> String {
    line(&serde_json::json!({"type": "result", "is_error": is_error, "result": text}))
}

fn progress_line(text: &str) -> String {
    line(
        &serde_json::json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}}),
    )
}

#[test]
fn a_new_run_should_be_running_and_not_started() {
    let run = Run::new("sess");
    assert_eq!(run.state(), RunState::Running);
    let view = run.view("run-1");
    assert_eq!(view["runId"], "run-1");
    assert_eq!(view["state"], "running");
    assert_eq!(view["sessionId"], "sess");
    assert_eq!(view["started"], false);
    assert!(view.get("pid").is_none());
}

#[test]
fn the_first_non_blank_line_should_mark_the_run_started_and_blank_lines_should_not() {
    let mut run = Run::new("s");
    assert!(!run.on_line("   "));
    assert!(run.on_line("not json"));
    assert_eq!(run.view("r")["started"], true);
    assert!(!run.on_line("still not json"));
}

#[test]
fn a_changed_progress_should_notify_and_an_unchanged_one_should_not() {
    let mut run = Run::new("s");
    assert!(run.on_line(&progress_line("Đang đọc")));
    assert_eq!(run.view("r")["progress"], "Đang đọc");
    assert!(!run.on_line(&progress_line("Đang đọc")));
    assert!(run.on_line(&progress_line("Đang sửa")));
}

#[test]
fn a_success_result_with_exit_zero_should_finish_with_the_clipped_result() {
    let mut run = Run::new("s");
    run.on_line(&result_line(false, "xong"));
    assert!(run.on_close(Some(0), "", RESULT_MAX));
    let view = run.view("r");
    assert_eq!(view["state"], "finished");
    assert_eq!(view["result"], "xong");
    assert!(view.get("error").is_none());
}

#[test]
fn a_long_result_should_be_clipped_to_the_limit() {
    let mut run = Run::new("s");
    run.on_line(&result_line(false, &"x".repeat(5000)));
    run.on_close(Some(0), "", 10);
    assert_eq!(run.view("r")["result"], "x".repeat(10));
}

#[test]
fn an_error_result_should_fail_the_run_with_its_text_or_the_fixed_message() {
    let mut run = Run::new("s");
    run.on_line(&result_line(true, "Hết hạn mức"));
    run.on_close(Some(0), "", RESULT_MAX);
    assert_eq!(run.view("r")["state"], "failed");
    assert_eq!(run.view("r")["error"], "Hết hạn mức");

    let mut blank = Run::new("s");
    blank.on_line(&result_line(true, "  "));
    blank.on_close(Some(1), "", RESULT_MAX);
    assert_eq!(blank.view("r")["error"], "Claude Code gặp lỗi.");
}

#[test]
fn a_nonzero_exit_without_an_error_result_should_fail_with_the_code_and_the_stderr_tail() {
    let mut run = Run::new("s");
    run.on_close(Some(2), "boom\n", RESULT_MAX);
    assert_eq!(run.view("r")["error"], "Claude Code thoát với mã 2: boom");

    let mut silent = Run::new("s");
    silent.on_close(Some(3), "  ", RESULT_MAX);
    assert_eq!(silent.view("r")["error"], "Claude Code thoát với mã 3.");

    let mut killed = Run::new("s");
    killed.on_close(None, "", RESULT_MAX);
    assert_eq!(
        killed.view("r")["error"],
        "Claude Code thoát với mã không rõ."
    );
}

#[test]
fn exit_zero_without_any_result_should_fail_as_no_result() {
    let mut run = Run::new("s");
    run.on_close(Some(0), "", RESULT_MAX);
    assert_eq!(
        run.view("r")["error"],
        "Claude Code kết thúc nhưng không trả về kết quả."
    );
}

#[test]
fn a_timeout_should_end_the_run_once_with_the_timeout_message() {
    let mut run = Run::new("s");
    assert!(run.on_timeout());
    assert_eq!(run.view("r")["state"], "timeout");
    assert_eq!(
        run.view("r")["error"],
        "Claude Code chạy quá lâu và đã bị dừng."
    );
    assert!(!run.on_timeout());
    assert!(!run.on_close(Some(0), "", RESULT_MAX));
    assert_eq!(run.view("r")["state"], "timeout");
}

#[test]
fn a_kill_should_end_a_running_run_and_leave_an_ended_one_alone() {
    let mut run = Run::new("s");
    assert!(run.on_kill());
    assert_eq!(run.view("r")["state"], "killed");
    assert!(!run.on_kill());

    let mut done = Run::new("s");
    done.on_line(&result_line(false, "ok"));
    done.on_close(Some(0), "", RESULT_MAX);
    assert!(!done.on_kill());
    assert_eq!(done.view("r")["state"], "finished");
}

#[test]
fn a_spawn_failure_should_name_a_missing_program_or_carry_the_clipped_detail() {
    let mut missing = Run::new("s");
    assert!(missing.on_spawn_error(true, ""));
    assert_eq!(
        missing.view("r")["error"],
        "Không tìm thấy lệnh claude. Cài Claude Code rồi chạy lại."
    );

    let mut other = Run::new("s");
    other.on_spawn_error(false, &"d".repeat(400));
    assert_eq!(
        other.view("r")["error"],
        format!("Claude Code không chạy được: {}", "d".repeat(300))
    );
}

#[test]
fn a_config_file_failure_should_fail_the_run_with_its_message() {
    let mut run = Run::new("s");
    assert!(run.on_config_file_error());
    assert_eq!(run.view("r")["state"], "failed");
    assert_eq!(
        run.view("r")["error"],
        "Không ghi được tệp cấu hình MCP tạm cho lượt chạy này."
    );
}

#[test]
fn the_pid_should_appear_in_the_view_once_known() {
    let mut run = Run::new("s");
    run.set_pid(Some(4242));
    assert_eq!(run.view("r")["pid"], 4242);
}
