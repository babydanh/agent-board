use serde_json::json;

use super::omp::LeaderError;
use super::turn::{
    Engine, TurnOutcome, agy_turn_args, agy_turn_text, claude_turn_text, engine_order,
};

fn outcome(exit: Option<i32>, stdout: &str) -> TurnOutcome {
    TurnOutcome {
        exit_code: exit,
        stdout: stdout.to_owned(),
        stderr: String::new(),
        timed_out: false,
        spawn_error: None,
    }
}

fn err(message: &str) -> Result<String, LeaderError> {
    Err(LeaderError(message.to_owned()))
}

fn claude_result(is_error: bool, text: &str) -> String {
    json!({"type": "result", "is_error": is_error, "result": text}).to_string()
}

#[test]
fn a_claude_turn_with_exit_zero_and_a_result_should_return_its_text() {
    assert_eq!(
        claude_turn_text(
            &outcome(Some(0), &claude_result(false, "xong")),
            "Đội trưởng",
            false
        ),
        Ok("xong".to_owned())
    );
}

#[test]
fn a_claude_turn_should_name_a_timeout_and_a_missing_program() {
    let timed_out = TurnOutcome {
        timed_out: true,
        ..outcome(None, "")
    };
    assert_eq!(
        claude_turn_text(&timed_out, "Đội trưởng", false),
        err("Claude Code quá 4 phút chưa trả lời. Thử lại.")
    );
    let missing = TurnOutcome {
        spawn_error: Some("ENOENT".to_owned()),
        ..outcome(None, "")
    };
    assert_eq!(
        claude_turn_text(&missing, "Đội trưởng", false),
        err("Không tìm thấy Claude Code (lệnh claude). Cài Claude Code rồi thử lại.")
    );
    let other = TurnOutcome {
        spawn_error: Some("EACCES".to_owned()),
        ..outcome(None, "")
    };
    assert_eq!(
        claude_turn_text(&other, "Giám khảo", false),
        err("Giám khảo không chạy được: EACCES")
    );
}

#[test]
fn an_aborted_claude_turn_should_read_as_stopped() {
    assert_eq!(
        claude_turn_text(&outcome(None, ""), "Đội trưởng", true),
        err("Đội trưởng đã dừng.")
    );
}

#[test]
fn a_failed_claude_turn_should_carry_the_stderr_or_the_reason_and_a_retry_hint() {
    let with_stderr = TurnOutcome {
        stderr: " lỗi mạng ".to_owned(),
        ..outcome(Some(1), "")
    };
    assert_eq!(
        claude_turn_text(&with_stderr, "Đội trưởng", false),
        err("Đội trưởng gặp lỗi (mã thoát 1): lỗi mạng. Thử lại.")
    );
    let error_result = outcome(Some(0), &claude_result(true, "Hết hạn mức!"));
    assert_eq!(
        claude_turn_text(&error_result, "Đội trưởng", false),
        err("Đội trưởng gặp lỗi: Hết hạn mức! Thử lại.")
    );
    let killed = outcome(None, &claude_result(false, "ok"));
    assert_eq!(
        claude_turn_text(&killed, "Đội trưởng", false),
        err("Đội trưởng gặp lỗi (mã thoát không rõ): Claude Code kết thúc lỗi. Thử lại.")
    );
}

#[test]
fn agy_turn_args_should_ask_for_json_with_the_schema_and_a_4m_print_timeout() {
    assert_eq!(
        agy_turn_args("{}"),
        [
            "--output-format",
            "json",
            "--json-schema",
            "{}",
            "--input-format",
            "text",
            "--print-timeout",
            "4m"
        ]
    );
}

#[test]
fn an_agy_turn_with_success_should_return_the_response() {
    let stdout = json!({"status": "SUCCESS", "response": "Kế hoạch"}).to_string();
    assert_eq!(
        agy_turn_text(&outcome(Some(0), &stdout), "Đội trưởng", false),
        Ok("Kế hoạch".to_owned())
    );
}

#[test]
fn an_agy_turn_should_name_each_failure() {
    let label = "Đội trưởng";
    let timed_out = TurnOutcome {
        timed_out: true,
        ..outcome(None, "")
    };
    assert_eq!(
        agy_turn_text(&timed_out, label, false),
        err("Antigravity CLI quá 4 phút chưa trả lời. Thử lại.")
    );
    let missing = TurnOutcome {
        spawn_error: Some("ENOENT".to_owned()),
        ..outcome(None, "")
    };
    assert_eq!(
        agy_turn_text(&missing, label, false),
        err("Không tìm thấy Antigravity CLI (lệnh agy). Cài Antigravity CLI rồi thử lại.")
    );
    assert_eq!(
        agy_turn_text(&outcome(None, ""), label, true),
        err("Đội trưởng đã dừng.")
    );
    assert_eq!(
        agy_turn_text(&outcome(Some(0), "nope"), label, false),
        err("Đội trưởng nhận kết quả không phải JSON từ Antigravity CLI. Thử lại.")
    );
    assert_eq!(
        agy_turn_text(&outcome(Some(0), "[1]"), label, false),
        err("Đội trưởng nhận kết quả không phải JSON hợp lệ từ Antigravity CLI. Thử lại.")
    );
    let blank = json!({"status": "SUCCESS", "response": " "}).to_string();
    assert_eq!(
        agy_turn_text(&outcome(Some(0), &blank), label, false),
        err("Đội trưởng không trả về câu trả lời. Thử lại.")
    );
    let failed = json!({"status": "ERROR", "error": " hết quota "}).to_string();
    assert_eq!(
        agy_turn_text(&outcome(Some(1), &failed), label, false),
        err("Đội trưởng chạy Antigravity CLI gặp lỗi: hết quota. Thử lại.")
    );
    let no_error = json!({"status": "CANCELLED"}).to_string();
    assert_eq!(
        agy_turn_text(&outcome(Some(1), &no_error), label, false),
        err("Đội trưởng chạy Antigravity CLI gặp lỗi: trạng thái CANCELLED. Thử lại.")
    );
}

#[test]
fn the_engine_order_should_start_with_the_chosen_engine_then_the_others_in_fixed_order() {
    assert_eq!(
        engine_order(Engine::Omp),
        [Engine::Omp, Engine::Claude, Engine::Agy]
    );
    assert_eq!(
        engine_order(Engine::Claude),
        [Engine::Claude, Engine::Omp, Engine::Agy]
    );
    assert_eq!(
        engine_order(Engine::Agy),
        [Engine::Agy, Engine::Omp, Engine::Claude]
    );
}

#[test]
fn an_engine_should_parse_from_its_settings_name() {
    assert_eq!(Engine::parse("agy"), Some(Engine::Agy));
    assert_eq!(Engine::parse("gpt"), None);
}
