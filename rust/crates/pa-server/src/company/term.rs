//! `terminalAttach` / `terminalInput` / `terminalResize` / `terminalDetach` of `clientCommands.ts`
//! (1700-1825) for an owned folder: Node's checks, then the folder's
//! [`crate::company::gateway::Gateway`] through the owner's own surface
//! (`ownerSurfaceTerminal`, `workspaceCompanyHost.ts` 360-385): an attach takes the session's
//! viewer claim from any follower, a detach gives it back.
//!
//! Scope: stateless; one call per command, on one open folder. The order of one socket's
//! terminal commands is kept by [`crate::company::per_socket`].

use serde_json::{Map, Value, json};

use crate::company::error::{Failure, ok};
use crate::company::fields::{number, text};
use crate::company::folder::Folder;
use crate::company::gateway::{DEFAULT_COLS, DEFAULT_ROWS};
use crate::ingress::FALLBACK_REQUEST_ID;

/// `COMPANY_TERMINAL_INPUT_MAX_BYTES`.
const INPUT_MAX_BYTES: usize = 8 * 1024;
const MAX_COLS: f64 = 1000.0;
const MAX_ROWS: f64 = 500.0;

/// The terminal commands this module answers besides the attach.
pub const TYPES: [&str; 3] = ["terminalInput", "terminalResize", "terminalDetach"];

/// `terminalSizeField`.
fn size(msg: &Map<String, Value>, key: &str, max: f64) -> Option<f64> {
    msg.get(key)
        .and_then(Value::as_f64)
        .filter(|n| n.fract() == 0.0 && (1.0..=max).contains(n))
}

/// Absent or null takes the default size (`clientCommands.ts` 1709-1716).
fn size_or(msg: &Map<String, Value>, key: &str, max: f64, default: f64) -> Option<f64> {
    match msg.get(key) {
        None | Some(Value::Null) => Some(default),
        Some(_) => size(msg, key, max),
    }
}

/// `terminalAttach`: the attach reply, then the screen in the same turn.
///
/// # Errors
/// Node's validation refusals and the gateway's.
pub async fn attach(
    msg: &Map<String, Value>,
    request_id: Option<&str>,
    folder: &Folder,
    on_grant: impl FnOnce(&str, &str) + Send,
) -> Result<Vec<Value>, Failure> {
    let (session, epoch) = (
        text(msg, "sessionId").filter(|s| !s.is_empty()),
        number(msg, "runEpoch"),
    );
    let (Some(session), Some(epoch)) = (session, epoch) else {
        return Err(Failure::new(
            "invalid_terminal_attach",
            "Cần có sessionId và runEpoch.",
        ));
    };
    let cols = size_or(msg, "cols", MAX_COLS, DEFAULT_COLS);
    let rows = size_or(msg, "rows", MAX_ROWS, DEFAULT_ROWS);
    let (Some(cols), Some(rows)) = (cols, rows) else {
        return Err(Failure::new(
            "invalid_terminal_attach",
            "cols và rows phải là số nguyên từ 1 đến 1000 và 500.",
        ));
    };
    // Claim first (`ownerSurfaceTerminal`): a follower viewing the session stops getting its frames.
    let claim = folder.host.claim_local(session, epoch);
    let granted = folder
        .terminal
        .attach(folder, session, epoch, (Some(cols), Some(rows)), |lease| {
            folder.host.bind_control_lease(session, epoch, claim, lease);
            // The socket's egress lease moves with the grant, not with the reply, so a frame
            // the run writes meanwhile is not withheld (`onTerminalAttached`).
            on_grant(session, lease);
        })
        .await;
    let granted = granted.inspect_err(|_| folder.host.abandon_claim(session, epoch, claim))?;
    Ok(vec![
        json!({
            "type": "terminalAttached", "requestId": request_id.unwrap_or(FALLBACK_REQUEST_ID),
            "sessionId": session, "runEpoch": epoch, "leaseId": granted.lease_id,
            "cols": granted.cols, "rows": granted.rows,
        }),
        json!({ "type": "terminalSnapshot", "sessionId": session, "runEpoch": epoch, "seq": granted.seq, "data": granted.data }),
    ])
}

/// Runs one of [`TYPES`].
///
/// # Errors
/// Node's validation refusals and the gateway's.
pub async fn run(
    kind: &str,
    msg: &Map<String, Value>,
    request_id: Option<&str>,
    folder: &Folder,
) -> Result<Vec<Value>, Failure> {
    let session = text(msg, "sessionId").filter(|s| !s.is_empty());
    let epoch = number(msg, "runEpoch");
    let lease = text(msg, "leaseId").filter(|l| !l.is_empty());
    let gateway = &folder.terminal;
    match kind {
        "terminalInput" => {
            let (Some(session), Some(epoch), Some(data), Some(lease)) =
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
            gateway.write(folder, session, epoch, data, lease).await?;
        }
        "terminalResize" => {
            let (cols, rows) = (size(msg, "cols", MAX_COLS), size(msg, "rows", MAX_ROWS));
            let (Some(session), Some(epoch), Some(cols), Some(rows), Some(lease)) =
                (session, epoch, cols, rows, lease)
            else {
                return Err(Failure::new(
                    "invalid_terminal_resize",
                    "Cần có sessionId, runEpoch, leaseId và cols, rows là số nguyên từ 1 đến 1000 và 500.",
                ));
            };
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "integers from 1 to 1000"
            )]
            let size = (cols as u16, rows as u16);
            gateway.resize(folder, session, epoch, size, lease).await?;
        }
        _ => {
            let (Some(session), Some(epoch), Some(lease)) = (session, epoch, lease) else {
                return Err(Failure::new(
                    "invalid_terminal_detach",
                    "Cần có sessionId, runEpoch và leaseId.",
                ));
            };
            gateway.detach(session, epoch, lease)?;
            folder.host.release(session, epoch, lease);
        }
    }
    Ok(vec![ok(request_id)])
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
        let msg = msg.as_object().expect("object");
        let ran = block_on(run(kind, msg, Some("r"), folder));
        ran.expect_err("refused")
    }

    fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime")
            .block_on(future)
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

    /// TC-TERM-CMD-02: the owner's own surface attaches to a live run: the attach reply, then
    /// the screen; its lease alone types; the session's viewer claim is the owner's; a detach
    /// releases it.
    #[tokio::test]
    async fn the_owner_attaches_types_and_detaches() {
        let (folder, control) = crate::company::gateway::tests::live_folder("term-local");
        let attach = json!({ "sessionId": SESSION, "runEpoch": 2, "cols": null });
        let replies = attach_replies(&folder, &attach).await;
        assert_eq!(replies[0]["type"], "terminalAttached");
        assert_eq!(replies[0]["requestId"], "r1");
        assert_eq!(
            (replies[0]["cols"].clone(), replies[0]["rows"].clone()),
            (json!(120.0), json!(32.0))
        );
        assert_eq!(replies[1]["type"], "terminalSnapshot");
        assert_eq!(replies[1]["seq"], 7);
        let lease = replies[0]["leaseId"].as_str().expect("lease").to_owned();
        assert!(folder.host.is_locally_viewed(SESSION, 2.0));
        let input = json!({ "sessionId": SESSION, "runEpoch": 2, "data": "ls", "leaseId": lease });
        let typed = run(
            "terminalInput",
            input.as_object().expect("object"),
            Some("r2"),
            &folder,
        )
        .await
        .expect("typed");
        assert_eq!(typed[0]["ok"], true);
        assert!(
            control
                .calls
                .lock()
                .expect("calls")
                .contains(&format!("write {SESSION}:2 ls"))
        );
        let detach = json!({ "sessionId": SESSION, "runEpoch": 2, "leaseId": lease });
        run(
            "terminalDetach",
            detach.as_object().expect("object"),
            Some("r3"),
            &folder,
        )
        .await
        .expect("detached");
        assert!(!folder.host.is_locally_viewed(SESSION, 2.0));
        let after = run(
            "terminalInput",
            input.as_object().expect("object"),
            Some("r4"),
            &folder,
        )
        .await
        .expect_err("released");
        assert_eq!(after.code, "invalid_terminal_lease");
    }

    /// TC-TERM-CMD-03: a failed attach gives the owner's claim back.
    #[tokio::test]
    async fn a_failed_attach_drops_the_claim() {
        let (folder, _) = crate::company::gateway::tests::live_folder("term-fail");
        let msg = json!({ "sessionId": SESSION, "runEpoch": 1 });
        let refused = attach(
            msg.as_object().expect("object"),
            Some("r1"),
            &folder,
            |_, _| {
                panic!("no grant");
            },
        )
        .await
        .expect_err("not live");
        assert_eq!(refused.code, "terminal_session_not_live");
        assert!(!folder.host.is_locally_viewed(SESSION, 1.0));
    }

    async fn attach_replies(folder: &Folder, msg: &serde_json::Value) -> Vec<serde_json::Value> {
        attach(
            msg.as_object().expect("object"),
            Some("r1"),
            folder,
            |_, _| {},
        )
        .await
        .expect("attach")
    }
}
