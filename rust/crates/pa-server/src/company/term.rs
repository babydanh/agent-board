//! `terminalInput` / `terminalResize` / `terminalDetach` of `clientCommands.ts` (1751-1830)
//! for an owned folder, with the refusals of `RunnerTerminalGateway`
//! (`companyTerminalGateway.ts` 141-230). This engine grants no viewer lease yet (an attach is
//! refused in [`crate::company::core`]), so a write or resize to a live run is refused as a
//! stale lease and a detach as not attached; a session without a live run is refused first.
//!
//! Scope: stateless; one call per command, on one open folder. The order of one socket's
//! terminal commands is kept by [`crate::company::per_socket`].

use serde_json::{Map, Value};

use crate::company::error::Failure;
use crate::company::fields::{number, text};
use crate::company::folder::Folder;

/// `COMPANY_TERMINAL_INPUT_MAX_BYTES`.
const INPUT_MAX_BYTES: usize = 8 * 1024;
const MAX_COLS: f64 = 1000.0;
const MAX_ROWS: f64 = 500.0;
/// `assertController`'s refusal.
const STALE_LEASE: &str = "Lease của bộ điều khiển terminal đã cũ hoặc không thuộc về kết nối này.";

/// The terminal commands this module answers.
pub const TYPES: [&str; 3] = ["terminalInput", "terminalResize", "terminalDetach"];

/// JS `String(number)` for an epoch.
fn js_number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{n:.0}")
    } else {
        n.to_string()
    }
}

fn size(msg: &Map<String, Value>, key: &str, max: f64) -> Option<f64> {
    msg.get(key)
        .and_then(Value::as_f64)
        .filter(|n| n.fract() == 0.0 && (1.0..=max).contains(n))
}

/// `assertLive`.
fn assert_live(folder: &Folder, session: &str, epoch: f64) -> Result<(), Failure> {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "an integral epoch; a fraction never matches"
    )]
    let live = epoch.fract() == 0.0 && folder.runs.live(session, epoch as i64).is_some();
    if live {
        return Ok(());
    }
    Err(Failure::new(
        "terminal_session_not_live",
        format!(
            "Session {session} has no live run at epoch {}; its terminal is not available.",
            js_number(epoch)
        ),
    ))
}

/// Runs one terminal command (every outcome under this engine is a refusal).
///
/// # Errors
/// Node's validation refusals and the gateway's.
pub fn run(kind: &str, msg: &Map<String, Value>, folder: &Folder) -> Result<Vec<Value>, Failure> {
    let session = text(msg, "sessionId").filter(|s| !s.is_empty());
    let epoch = number(msg, "runEpoch");
    let lease = text(msg, "leaseId").filter(|l| !l.is_empty());
    match kind {
        "terminalInput" => {
            let (Some(session), Some(epoch), Some(data), Some(_)) =
                (session, epoch, text(msg, "data"), lease)
            else {
                return Err(Failure::new(
                    "invalid_terminal_input",
                    "Cần có sessionId, runEpoch, data và leaseId.",
                ));
            };
            if data.len() > INPUT_MAX_BYTES {
                return Err(Failure::new(
                    "terminal_input_too_large",
                    format!("Chunk input vượt quá {INPUT_MAX_BYTES} byte."),
                ));
            }
            assert_live(folder, session, epoch)?;
        }
        "terminalResize" => {
            let (cols, rows) = (size(msg, "cols", MAX_COLS), size(msg, "rows", MAX_ROWS));
            let (Some(session), Some(epoch), Some(_), Some(_), Some(_)) =
                (session, epoch, cols, rows, lease)
            else {
                return Err(Failure::new(
                    "invalid_terminal_resize",
                    "Cần có sessionId, runEpoch, leaseId và cols, rows là số nguyên từ 1 đến 1000 và 500.",
                ));
            };
            assert_live(folder, session, epoch)?;
        }
        _ => {
            let (Some(session), Some(_), Some(_)) = (session, epoch, lease) else {
                return Err(Failure::new(
                    "invalid_terminal_detach",
                    "Cần có sessionId, runEpoch và leaseId.",
                ));
            };
            // `detach` checks the lease table only: no viewer holds a lease under this engine.
            return Err(Failure::new(
                "terminal_not_attached",
                format!("No terminal is attached for {session}."),
            ));
        }
    }
    // A live run, but no viewer lease was ever granted (`assertController`).
    Err(Failure::new("invalid_terminal_lease", STALE_LEASE))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const SESSION: &str = "0b9c7a52-5b35-4b52-9d1c-2f6a4c3a8e11";

    fn folder() -> Folder {
        let root = std::env::temp_dir().join(format!("pa-term-cmds-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let workspace = root.join("work");
        std::fs::create_dir_all(&workspace).expect("workspace");
        Folder::open(&root.join("home"), &workspace.to_string_lossy()).expect("open")
    }

    fn refused(kind: &str, msg: &serde_json::Value, folder: &Folder) -> Failure {
        run(kind, msg.as_object().expect("object"), folder).expect_err("refused")
    }

    /// TC-TERM-CMD-01: Node's checks, then the gateway's refusals for a session with no live run.
    #[test]
    fn terminal_commands_refuse_like_node() {
        let folder = folder();
        let cases = [
            (
                "terminalInput",
                json!({ "sessionId": SESSION, "runEpoch": 1, "data": "x" }),
                "invalid_terminal_input",
            ),
            (
                "terminalInput",
                json!({ "sessionId": SESSION, "runEpoch": 1, "data": "x".repeat(8193), "leaseId": "l" }),
                "terminal_input_too_large",
            ),
            (
                "terminalResize",
                json!({ "sessionId": SESSION, "runEpoch": 1, "cols": 0, "rows": 10, "leaseId": "l" }),
                "invalid_terminal_resize",
            ),
            (
                "terminalResize",
                json!({ "sessionId": SESSION, "runEpoch": 1, "cols": 80, "rows": 501, "leaseId": "l" }),
                "invalid_terminal_resize",
            ),
            (
                "terminalDetach",
                json!({ "sessionId": SESSION, "runEpoch": 1 }),
                "invalid_terminal_detach",
            ),
            (
                "terminalDetach",
                json!({ "sessionId": SESSION, "runEpoch": 1, "leaseId": "l" }),
                "terminal_not_attached",
            ),
        ];
        for (kind, msg, code) in cases {
            assert_eq!(refused(kind, &msg, &folder).code, code, "{kind} {msg}");
        }
        let input = json!({ "sessionId": SESSION, "runEpoch": 2, "data": "x", "leaseId": "l" });
        let not_live = refused("terminalInput", &input, &folder);
        assert_eq!(not_live.code, "terminal_session_not_live");
        assert_eq!(
            not_live.message.as_deref(),
            Some(
                format!(
                    "Session {SESSION} has no live run at epoch 2; its terminal is not available."
                )
                .as_str()
            )
        );
        let resize =
            json!({ "sessionId": SESSION, "runEpoch": 2, "cols": 80, "rows": 24, "leaseId": "l" });
        assert_eq!(
            refused("terminalResize", &resize, &folder).code,
            "terminal_session_not_live"
        );
        let detach = refused(
            "terminalDetach",
            &json!({ "sessionId": SESSION, "runEpoch": 2, "leaseId": "l" }),
            &folder,
        );
        assert_eq!(
            detach.message.as_deref(),
            Some(format!("No terminal is attached for {SESSION}.").as_str())
        );
    }
}
