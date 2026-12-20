//! The replies of the project family as `handler.ts` shapes them: `commandResult`, the one
//! failure a request gets (`projectRequestFailure`) and the reasons it falls back on.

use serde_json::{Map, Value, json};

/// `FALLBACK_REQUEST_ID`: what a request without its own id is answered under.
pub(crate) const FALLBACK_REQUEST_ID: &str = "00000000-0000-4000-8000-000000000000";

/// `PROJECT_REQUEST_TYPES`.
const REQUEST_TYPES: [&str; 17] = [
    "projectTreeRequest",
    "projectNodeCreate",
    "projectNodeUpdate",
    "projectNodeDelete",
    "projectNodeMove",
    "projectDiffRequest",
    "projectComment",
    "projectSettingsRequest",
    "projectSettingsSet",
    "projectSettingsClear",
    "projectSessionStart",
    "projectSessionStop",
    "projectSessionWake",
    "projectStoppedRequest",
    "projectImageSave",
    "projectMergePreviewRequest",
    "projectBranchCompareRequest",
];

/// Whether `kind` is one of the 17 project messages.
pub(crate) fn is_project_request(kind: &str) -> bool {
    REQUEST_TYPES.contains(&kind)
}

/// A string field of a message, or `None` (JavaScript's `typeof x === 'string'`).
pub(crate) fn text<'a>(msg: &'a Value, key: &str) -> Option<&'a str> {
    msg.get(key).and_then(Value::as_str)
}

/// The request's id, or the fallback one.
pub(crate) fn request_id(msg: &Value) -> String {
    text(msg, "requestId")
        .unwrap_or(FALLBACK_REQUEST_ID)
        .to_owned()
}

/// `commandFor`.
pub(crate) fn command_for(kind: &str) -> &'static str {
    match kind {
        "projectNodeCreate" => "create",
        "projectNodeUpdate" => "update",
        "projectNodeDelete" => "delete",
        "projectNodeMove" => "move",
        "projectComment" => "comment",
        "projectSettingsClear" => "settingsClear",
        "projectSessionStop" => "stop",
        "projectSessionWake" => "wake",
        "projectImageSave" => "imageSave",
        _ => "settingsSet",
    }
}

/// `commandResult`: `nodeId` when given, `reason` when not empty.
pub(crate) fn command_result(
    request_id: &str,
    command: &str,
    ok: bool,
    reason: &str,
    node_id: Option<&str>,
) -> Value {
    let mut reply = Map::new();
    reply.insert("type".to_owned(), json!("projectCommandResult"));
    reply.insert("requestId".to_owned(), json!(request_id));
    reply.insert("command".to_owned(), json!(command));
    reply.insert("ok".to_owned(), json!(ok));
    if let Some(node_id) = node_id {
        reply.insert("nodeId".to_owned(), json!(node_id));
    }
    if !reason.is_empty() {
        reply.insert("reason".to_owned(), json!(reason));
    }
    Value::Object(reply)
}

/// `safeReason`.
fn safe_reason(kind: &str) -> &'static str {
    match kind {
        "projectNodeCreate" => "Không thể tạo nút Project.",
        "projectNodeUpdate" => "Không thể cập nhật nút Project.",
        "projectNodeDelete" => "Không thể xóa nút Project.",
        "projectNodeMove" => "Không thể di chuyển nút Project.",
        "projectComment" => "Không thể gửi bình luận.",
        "projectSettingsSet" | "projectSettingsClear" => "Không thể cập nhật cài đặt Project.",
        "projectSessionStop" => "Không thể tắt phiên.",
        "projectSessionWake" => "Không mở lại được phiên.",
        "projectStoppedRequest" => "Không tải được danh sách phiên đã tắt.",
        "projectImageSave" => "Không lưu được ảnh.",
        _ => "Không thể thực hiện yêu cầu Project.",
    }
}

/// `projectRequestFailure`: the one reply a failed request gets, `user_reason` (a user
/// refusal's own text) or the type's generic reason.
pub(crate) fn request_failure(msg: &Value, request_id: &str, user_reason: Option<&str>) -> Value {
    let kind = text(msg, "type").unwrap_or_default();
    let reason = user_reason.unwrap_or_else(|| safe_reason(kind));
    match kind {
        "projectMergePreviewRequest" => merge_preview_failure(msg, request_id, reason),
        "projectBranchCompareRequest" => branch_compare_failure(msg, request_id, reason),
        "projectTreeRequest" => command_result(request_id, "create", false, reason, None),
        "projectSessionStart" => json!({
            "type": "projectSessionStartResult", "requestId": request_id, "ok": false, "reason": reason,
        }),
        "projectStoppedRequest" => json!({
            "type": "projectStoppedPage", "requestId": request_id, "ok": false, "reason": reason,
            "items": [], "total": 0,
        }),
        "projectSettingsRequest" => settings_failure(msg, request_id),
        "projectDiffRequest" => diff_failure(msg, request_id, reason),
        _ => command_result(
            request_id,
            command_for(kind),
            false,
            reason,
            text(msg, "nodeId"),
        ),
    }
}

fn settings_failure(msg: &Value, request_id: &str) -> Value {
    let mut reply = Map::new();
    reply.insert("type".to_owned(), json!("projectSettings"));
    reply.insert("requestId".to_owned(), json!(request_id));
    if let Some(node_id) = text(msg, "nodeId") {
        reply.insert("nodeId".to_owned(), json!(node_id));
    }
    reply.insert("values".to_owned(), json!({}));
    reply.insert("sources".to_owned(), json!({}));
    Value::Object(reply)
}

fn diff_failure(msg: &Value, request_id: &str, reason: &str) -> Value {
    let scope = text(msg, "scope")
        .filter(|scope| ["uncommitted", "branch", "commit", "compare"].contains(scope))
        .unwrap_or("uncommitted");
    json!({
        "type": "projectDiff",
        "requestId": request_id,
        "checkout": text(msg, "checkout").unwrap_or_default(),
        "scope": scope,
        "sha": "",
        "files": [],
        "truncated": false,
        "reason": reason,
    })
}

fn merge_preview_failure(msg: &Value, request_id: &str, reason: &str) -> Value {
    json!({
        "type": "projectMergePreviewResult",
        "requestId": request_id,
        "repo": text(msg, "repo").unwrap_or_default(),
        "branchA": text(msg, "branchA").unwrap_or_default(),
        "branchB": text(msg, "branchB").unwrap_or_default(),
        "clean": false,
        "conflicts": [],
        "reason": reason,
    })
}

fn branch_compare_failure(msg: &Value, request_id: &str, reason: &str) -> Value {
    let branch_a = text(msg, "branchA").unwrap_or_default();
    let branch_b = text(msg, "branchB").unwrap_or_default();
    let side = |branch: &str| {
        json!({
            "branch": branch, "head": "", "lastCommitAt": null, "lastCommitSubject": null,
            "dirtyFiles": [],
        })
    };
    json!({
        "type": "projectBranchCompare",
        "requestId": request_id,
        "repo": text(msg, "repo").unwrap_or_default(),
        "branchA": branch_a,
        "branchB": branch_b,
        "a": side(branch_a),
        "b": side(branch_b),
        "mergeBase": null,
        "onlyA": [],
        "onlyB": [],
        "commitsTruncated": false,
        "files": [],
        "mergeClean": false,
        "conflicts": [],
        "reason": reason,
    })
}

/// `{ ...result, requestId }`: a module's answer sent under the request's id.
pub(crate) fn with_request_id(mut reply: Value, request_id: &str) -> Value {
    if let Some(object) = reply.as_object_mut() {
        object.insert("requestId".to_owned(), json!(request_id));
    }
    reply
}
