//! The P2 commands of the dispatcher that a ported service answers: usage,
//! herdr panes, the folder picker and the browser reaper's status
//! (`usageCommand`, `herdrCommand`, `pickFolderCommand` of
//! `clientCommands.ts`, `rustBrowserReaper.snapshot` of `rust/services.ts`).
//!
//! Scope: stateless functions; the services and mirrors are the board's.

use std::path::Path;
use std::time::{Duration, SystemTime};

use pa_rpc::RpcError;
use serde_json::{Map, Value, json};

use crate::company::error::{Failure, ok};
use crate::company::fields::{number, text};
use crate::company::services::{Mirror, Services, member};

const INVALID_USAGE: &str = "Yêu cầu đọc sử dụng token không hợp lệ.";
const INVALID_HERDR: &str = "Yêu cầu herdr không hợp lệ.";
const HERDR_FAILED: &str = "Không thực hiện được lệnh herdr.";
const HERDR_NOT_LINKED: &str = "Máy chủ này chưa kết nối herdr.";
const HERDR_DEFAULT_READ_LINES: f64 = 200.0;
/// `HERDR_KEY_SET` of `herdrLink.ts`.
const HERDR_KEYS: [&str; 14] = [
    "up",
    "down",
    "left",
    "right",
    "enter",
    "esc",
    "tab",
    "shift+tab",
    "ctrl+c",
    "1",
    "2",
    "3",
    "y",
    "n",
];

/// Which usage reads there are and their deadlines (`USAGE_MEMBERS`).
pub const USAGE_TYPES: [&str; 4] = [
    "usageLimitsRequest",
    "usageHistoryRequest",
    "usageStatsRequest",
    "usageClaudeRequest",
];
/// `HERDR_COMMAND_TYPES`.
pub const HERDR_TYPES: [&str; 9] = [
    "herdrRead",
    "herdrPrompt",
    "herdrKeys",
    "herdrFocus",
    "herdrRename",
    "herdrClose",
    "herdrInfoRequest",
    "herdrWake",
    "herdrWatch",
];

/// A JS number on the wire: an integer stays an integer (JSON.stringify writes `50`, not `50.0`).
#[allow(
    clippy::cast_possible_truncation,
    reason = "only integral values in i64 range are converted"
)]
fn js_number(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9.0e15 {
        json!(n as i64)
    } else {
        json!(n)
    }
}

/// A service error as Node's stub rebuilds it: its code and message.
#[must_use]
pub fn from_rpc(error: RpcError, fallback: &str) -> Failure {
    match error {
        RpcError::Service { code, message, .. } => {
            Failure::new(code.as_deref().unwrap_or(fallback), message)
        }
        other => Failure::new(fallback, other.to_string()),
    }
}

fn invalid_usage() -> Failure {
    Failure::new("invalid_request", INVALID_USAGE)
}

/// The usage read a message asks for: method, args, deadline and reply type.
fn usage_call(
    kind: &str,
    msg: &Map<String, Value>,
    force: bool,
) -> Result<(&'static str, Value, u64, &'static str), Failure> {
    let days = number(msg, "days");
    match kind {
        "usageLimitsRequest" => Ok(("usage.limits", json!([force]), 30, "usageLimits")),
        "usageHistoryRequest" => {
            let days = days
                .filter(|d| [1.0, 7.0, 30.0].contains(d))
                .ok_or_else(invalid_usage)?;
            Ok((
                "usage.history",
                json!([js_number(days), force]),
                40,
                "usageHistory",
            ))
        }
        "usageStatsRequest" => {
            let range = text(msg, "range")
                .filter(|r| ["7d", "30d", "all"].contains(r))
                .ok_or_else(invalid_usage)?;
            Ok(("usage.stats", json!([range, force]), 30, "usageStats"))
        }
        _ => {
            let days = days
                .filter(|d| [7.0, 30.0].contains(d))
                .ok_or_else(invalid_usage)?;
            Ok((
                "usage.claude",
                json!([js_number(days), force]),
                300,
                "usageClaude",
            ))
        }
    }
}

/// `usageCommand`.
///
/// # Errors
/// `invalid_request` for a malformed read, the service's code otherwise.
pub async fn usage(
    services: &Services,
    kind: &str,
    msg: &Map<String, Value>,
    request_id: Option<&str>,
) -> Result<Value, Failure> {
    let request_id = request_id.ok_or_else(invalid_usage)?;
    let force = match msg.get("force") {
        None => false,
        Some(Value::Bool(force)) => *force,
        Some(_) => return Err(invalid_usage()),
    };
    let (method, args, deadline, reply) = usage_call(kind, msg, force)?;
    let body = services
        .call(method, args, Duration::from_secs(deadline))
        .await
        .map_err(|e| from_rpc(e, "company_command_failed"))?;
    let mut out = json!({ "type": reply, "requestId": request_id });
    if let (Some(target), Some(fields)) = (out.as_object_mut(), body.as_object()) {
        target.extend(fields.clone());
    }
    Ok(out)
}

/// `herdr.snapshot()`, or Node's not-linked roster before the first state.
#[must_use]
pub fn herdr_roster(mirror: &Mirror) -> Value {
    let snapshot = member(mirror, "snapshot");
    if snapshot.is_object() {
        return snapshot;
    }
    json!({ "type": "herdrAgents", "available": false, "reason": HERDR_NOT_LINKED, "agents": [], "sleeping": [] })
}

fn invalid_herdr() -> Failure {
    Failure::new("invalid_request", INVALID_HERDR)
}

/// The herdr call a pane command makes: method, args and deadline in seconds.
fn herdr_call(
    kind: &str,
    msg: &Map<String, Value>,
    pane: &str,
) -> Result<(&'static str, Value, u64), Failure> {
    let field = |key: &str| text(msg, key).ok_or_else(invalid_herdr);
    Ok(match kind {
        "herdrRead" => {
            let lines = if msg.contains_key("lines") {
                number(msg, "lines").ok_or_else(invalid_herdr)?
            } else {
                HERDR_DEFAULT_READ_LINES
            };
            ("herdr.read", json!([pane, js_number(lines)]), 20)
        }
        "herdrPrompt" => ("herdr.prompt", json!([pane, field("text")?]), 105),
        "herdrKeys" => {
            let keys = msg.get("keys").and_then(Value::as_array).filter(|k| {
                k.iter()
                    .all(|k| k.as_str().is_some_and(|k| HERDR_KEYS.contains(&k)))
            });
            (
                "herdr.keys",
                json!([pane, keys.ok_or_else(invalid_herdr)?]),
                10,
            )
        }
        "herdrFocus" => ("herdr.focus", json!([pane]), 10),
        "herdrClose" => ("herdr.close", json!([pane]), 15),
        "herdrRename" => ("herdr.rename", json!([pane, field("name")?]), 10),
        "herdrInfoRequest" => ("herdr.info", json!([pane]), 20),
        "herdrWake" => match msg.get("prompt") {
            None => ("herdr.wake", json!([pane]), 35),
            Some(Value::String(prompt)) => ("herdr.wake", json!([pane, prompt]), 35),
            Some(_) => return Err(invalid_herdr()),
        },
        _ => {
            let watching = msg
                .get("watching")
                .and_then(Value::as_bool)
                .ok_or_else(invalid_herdr)?;
            ("herdr.watch", json!([pane, watching]), 10)
        }
    })
}

/// `herdrCommand`: the reply of one pane command.
///
/// # Errors
/// `invalid_request`, herdr's own code, or `herdr_failed`.
pub async fn herdr(
    services: &Services,
    kind: &str,
    msg: &Map<String, Value>,
    request_id: Option<&str>,
) -> Result<Value, Failure> {
    let request_id = request_id.ok_or_else(invalid_herdr)?;
    let pane = text(msg, "paneId").ok_or_else(invalid_herdr)?;
    let (method, args, deadline) = herdr_call(kind, msg, pane)?;
    let result = services
        .call(method, args, Duration::from_secs(deadline))
        .await
        .map_err(|error| match error {
            RpcError::Service {
                class,
                code,
                message,
            } if class == "HerdrError" => {
                Failure::new(code.as_deref().unwrap_or("herdr_rejected"), message)
            }
            _ => Failure::new("herdr_failed", HERDR_FAILED),
        })?;
    Ok(match kind {
        "herdrRead" => {
            let mut screen = result;
            screen["requestId"] = json!(request_id);
            screen
        }
        "herdrInfoRequest" => {
            json!({ "type": "herdrInfo", "requestId": request_id, "paneId": pane, "info": result })
        }
        "herdrWake" => {
            json!({ "type": "companyCommandResult", "requestId": request_id, "ok": true, "paneId": result })
        }
        _ => ok(Some(request_id)),
    })
}

/// The reaper's `snapshot()`: the replica with `uptimeMs` computed now.
#[must_use]
pub fn reaper_status(mirror: &Mirror, enabled: bool) -> Value {
    let status = member(mirror, "status");
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
        .floor();
    let browsers: Vec<Value> = status["browsers"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|b| {
            let started = b["startedAtMs"].as_f64().unwrap_or(now);
            json!({ "projectDir": b["projectDir"], "pages": b["pages"], "idleSince": b["idleSince"], "uptimeMs": (now - started).max(0.0) })
        })
        .collect();
    json!({
        "type": "browserReaperStatus",
        "enabled": enabled,
        "browsers": browsers,
        "reapedCount": status.get("reapedCount").cloned().unwrap_or(json!(0)),
        "freedMb": status.get("freedMb").cloned().unwrap_or(json!(0)),
    })
}

fn folder_refusal(code: &str) -> Failure {
    let message = match code {
        "folder_path_invalid" => "Đường dẫn không hợp lệ.",
        "folder_not_found" => "Thư mục không tồn tại.",
        _ => "Đây không phải thư mục.",
    };
    Failure::new(code, message)
}

/// `resolveFolderPath`: an absolute, existing directory, canonical.
///
/// # Errors
/// `folder_path_invalid`, `folder_not_found` or `not_a_folder`.
pub fn resolve_folder_path(input: &str) -> Result<String, Failure> {
    use pa_domain::company::store::FileStore as _;
    let path = Path::new(input);
    let climbs = input.split(['\\', '/']).any(|part| part == "..");
    if input.contains('\0') || !path.is_absolute() || climbs {
        return Err(folder_refusal("folder_path_invalid"));
    }
    let canonical = crate::company::os_fs::OsFs
        .canonicalize(path)
        .map_err(|_| folder_refusal("folder_not_found"))?;
    let meta = std::fs::metadata(&canonical).map_err(|_| folder_refusal("folder_not_found"))?;
    if !meta.is_dir() {
        return Err(folder_refusal("not_a_folder"));
    }
    Ok(canonical.to_string_lossy().into_owned())
}

/// `pickFolderCommand`: the picked folder (none on cancel).
///
/// # Errors
/// The picker's code, or a refusal of the picked path.
pub async fn pick_folder(services: &Services, request_id: Option<&str>) -> Result<Value, Failure> {
    // No deadline in Node: the dialog waits for the user.
    let raw = services
        .call(
            "folderPicker.pickFolder",
            json!([]),
            Duration::from_hours(24),
        )
        .await
        .map_err(|e| from_rpc(e, "folder_pick_failed"))?;
    let mut reply = ok(request_id);
    match raw.as_str() {
        Some("") | None => {}
        Some(raw) => reply["workspacePath"] = json!(resolve_folder_path(raw)?),
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relative_or_climbing_path_is_invalid() {
        for input in ["relative", "C:/a/../b", "/a/../b"] {
            assert_eq!(
                resolve_folder_path(input).expect_err(input).code,
                "folder_path_invalid",
                "{input}"
            );
        }
        let missing = std::env::temp_dir().join("pa-p2-no-such-folder-x");
        assert_eq!(
            resolve_folder_path(&missing.to_string_lossy())
                .expect_err("missing")
                .code,
            "folder_not_found"
        );
    }

    #[test]
    fn a_malformed_usage_read_is_refused_before_any_call() {
        let msg = json!({ "range": "forever" });
        let error = usage_call("usageStatsRequest", msg.as_object().expect("object"), false)
            .expect_err("range");
        assert_eq!(error, invalid_usage());
    }
}
