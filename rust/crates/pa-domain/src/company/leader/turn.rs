//! The Claude Code and agy print-mode turns of the squad leader and judge (ports of
//! `claudeTurnRunner.ts` and `agyTurnRunner.ts`): what a finished process means, and the engine order.

use serde_json::Value;

use super::omp::LeaderError;
use crate::company::claude::cli::{clip_text, parse_turn_output};

/// The `spawn_error` a missing program reads as.
pub const SPAWN_ENOENT: &str = "ENOENT";

/// Longest a Claude Code or agy turn may run before its process tree is stopped: four minutes.
pub const TURN_TIMEOUT_MS: u64 = 4 * 60_000;

const CLAUDE_MISSING_MESSAGE: &str =
    "Không tìm thấy Claude Code (lệnh claude). Cài Claude Code rồi thử lại.";
const CLAUDE_TIMEOUT_MESSAGE: &str = "Claude Code quá 4 phút chưa trả lời. Thử lại.";
const CLAUDE_FALLBACK_REASON: &str = "Claude Code kết thúc lỗi.";
const AGY_MISSING_MESSAGE: &str =
    "Không tìm thấy Antigravity CLI (lệnh agy). Cài Antigravity CLI rồi thử lại.";
const AGY_TIMEOUT_MESSAGE: &str = "Antigravity CLI quá 4 phút chưa trả lời. Thử lại.";
const AGY_PRINT_TIMEOUT: &str = "4m";
const DETAIL_MAX_CHARS: usize = 300;

/// What one print-mode process produced.
#[derive(Debug, Clone, Default)]
pub struct TurnOutcome {
    /// `None` when the process was stopped (timeout, abort, output cap) or never ran.
    pub exit_code: Option<i32>,
    /// Captured stdout.
    pub stdout: String,
    /// Captured stderr tail.
    pub stderr: String,
    /// The timeout stopped the process.
    pub timed_out: bool,
    /// `ENOENT` when the program is missing, otherwise the spawn error's message.
    pub spawn_error: Option<String>,
}

fn fail<T>(message: String) -> Result<T, LeaderError> {
    Err(LeaderError(message))
}

/// The answer of one finished Claude Code turn, or the Vietnamese error the user reads.
///
/// # Errors
/// The user-facing error of a turn that has no answer.
pub fn claude_turn_text(
    outcome: &TurnOutcome,
    label: &str,
    aborted: bool,
) -> Result<String, LeaderError> {
    if outcome.timed_out {
        return fail(CLAUDE_TIMEOUT_MESSAGE.to_owned());
    }
    if let Some(spawn_error) = &outcome.spawn_error {
        if spawn_error == SPAWN_ENOENT {
            return fail(CLAUDE_MISSING_MESSAGE.to_owned());
        }
        return fail(format!(
            "{label} không chạy được: {}",
            clip_text(spawn_error, DETAIL_MAX_CHARS)
        ));
    }
    let parsed = parse_turn_output(&outcome.stdout);
    if outcome.exit_code == Some(0)
        && let Ok(text) = &parsed
    {
        return Ok(text.clone());
    }
    if aborted {
        return fail(format!("{label} đã dừng."));
    }
    // Reached only on a failure: a non-zero exit, or exit 0 with no usable answer.
    let exit_failed = outcome.exit_code != Some(0);
    let stderr = clip_text(outcome.stderr.trim(), DETAIL_MAX_CHARS);
    let cause = match &parsed {
        _ if exit_failed && !stderr.is_empty() => stderr,
        Ok(_) => CLAUDE_FALLBACK_REASON.to_owned(),
        Err(reason) => reason.clone(),
    };
    let code_text = outcome
        .exit_code
        .map_or_else(|| "không rõ".to_owned(), |code| code.to_string());
    let head = if exit_failed {
        format!("{label} gặp lỗi (mã thoát {code_text})")
    } else {
        format!("{label} gặp lỗi")
    };
    let period = if cause.ends_with(['.', '!', '?']) {
        ""
    } else {
        "."
    };
    fail(format!("{head}: {cause}{period} Thử lại."))
}

/// The argv of an agy turn: JSON output checked against the schema, the prompt on stdin (no `-p`:
/// agy takes the argument after `-p` as the prompt).
#[must_use]
pub fn agy_turn_args(schema_json: &str) -> Vec<String> {
    [
        "--output-format",
        "json",
        "--json-schema",
        schema_json,
        "--input-format",
        "text",
        "--print-timeout",
        AGY_PRINT_TIMEOUT,
    ]
    .iter()
    .map(|item| (*item).to_owned())
    .collect()
}

/// The answer of one finished agy turn, or the Vietnamese error the user reads.
///
/// # Errors
/// The user-facing error of a turn that has no answer.
pub fn agy_turn_text(
    outcome: &TurnOutcome,
    label: &str,
    aborted: bool,
) -> Result<String, LeaderError> {
    if outcome.timed_out {
        return fail(AGY_TIMEOUT_MESSAGE.to_owned());
    }
    if let Some(spawn_error) = &outcome.spawn_error {
        if spawn_error == SPAWN_ENOENT {
            return fail(AGY_MISSING_MESSAGE.to_owned());
        }
        return fail(format!(
            "{label} không chạy được: {}",
            clip_text(spawn_error, DETAIL_MAX_CHARS)
        ));
    }
    if aborted {
        return fail(format!("{label} đã dừng."));
    }
    let Ok(result) = serde_json::from_str::<Value>(&outcome.stdout) else {
        return fail(format!(
            "{label} nhận kết quả không phải JSON từ Antigravity CLI. Thử lại."
        ));
    };
    if !result.is_object() {
        return fail(format!(
            "{label} nhận kết quả không phải JSON hợp lệ từ Antigravity CLI. Thử lại."
        ));
    }
    if outcome.exit_code == Some(0)
        && result.get("status").and_then(Value::as_str) == Some("SUCCESS")
    {
        return match result.get("response").and_then(Value::as_str) {
            Some(response) if !response.trim().is_empty() => Ok(response.to_owned()),
            _ => fail(format!("{label} không trả về câu trả lời. Thử lại.")),
        };
    }
    let error = result
        .get("error")
        .and_then(Value::as_str)
        .map_or("", str::trim);
    let status = result
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("không rõ");
    let detail = if error.is_empty() {
        format!("trạng thái {status}")
    } else {
        clip_text(error, DETAIL_MAX_CHARS)
    };
    fail(format!(
        "{label} chạy Antigravity CLI gặp lỗi: {detail}. Thử lại."
    ))
}

/// The engine a leader or judge turn runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    /// The omp print-mode process.
    Omp,
    /// Claude Code.
    Claude,
    /// Antigravity.
    Agy,
}

impl Engine {
    /// The engine a squad setting names.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "omp" => Some(Self::Omp),
            "claude" => Some(Self::Claude),
            "agy" => Some(Self::Agy),
            _ => None,
        }
    }
}

/// The engines a turn tries: the chosen one first, then the others in the fixed order omp,
/// Claude Code, agy, so one account out of quota does not stop the leader or the judge.
#[must_use]
pub fn engine_order(first: Engine) -> [Engine; 3] {
    let mut order = [first; 3];
    let mut next = 1;
    for engine in [Engine::Omp, Engine::Claude, Engine::Agy] {
        if engine != first {
            order[next] = engine;
            next += 1;
        }
    }
    order
}
