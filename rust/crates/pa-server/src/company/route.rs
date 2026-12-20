//! `routePrompt` for chat prompts (`contextRouter.ts`): a named session is honoured or refused,
//! with none named a prompt opens a new chat session, and a refused target is never swapped for a
//! new one. Pure: it reads the records it is handed and never the prompt body.
//!
//! Scope: stateless.

use serde_json::Value;

/// Where a deliverable chat prompt goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    /// The session the user named, when one was.
    pub target_session_id: Option<String>,
    /// The Contract behind that session.
    pub target_contract_id: Option<String>,
    /// `routingReason`.
    pub reason: String,
}

/// `ROUTABLE_SESSION_STATUSES`.
const ROUTABLE: [&str; 5] = ["parked", "starting", "idle", "busy", "waiting_input"];
/// `EXECUTION_ROLES`.
const EXECUTION_ROLES: [&str; 3] = ["worker", "qa", "judge"];

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn active(contract: &Value) -> bool {
    matches!(text(contract, "status"), "approved" | "running")
}

/// `CONTRACT_STATUS_LABELS`.
fn describe(status: &str) -> &str {
    match status {
        "draft" => "bản nháp",
        "clarifying" => "đang làm rõ",
        "architecture_review" => "đang đánh giá kiến trúc",
        "awaiting_approval" => "đang chờ duyệt",
        "approved" => "đã duyệt",
        "running" => "đang chạy",
        "completed" => "đã hoàn tất",
        "blocked" => "bị chặn",
        "cancelled" => "đã hủy",
        other => other,
    }
}

/// `SESSION_STATUS_LABELS`.
fn session_status(status: &str) -> &str {
    match status {
        "starting" => "đang khởi động",
        "idle" => "rảnh",
        "busy" => "đang bận",
        "waiting_input" => "đang chờ phản hồi",
        "pausing" => "đang tạm dừng",
        "paused" => "đã tạm dừng",
        "parked" => "đang đậu",
        "stopping" => "đang dừng",
        "stopped" => "đã dừng",
        "crashed" => "đã sập",
        "archived" => "đã lưu trữ",
        other => other,
    }
}

/// `contractOfSession`: the Contract a task of the session, or of its workstream, belongs to; the
/// active one first, then by code.
#[must_use]
pub fn contract_of_session<'a>(session: &Value, contracts: &'a [Value]) -> Option<&'a Value> {
    let (id, workstream) = (text(session, "id"), text(session, "workstreamId"));
    let mut ranked: Vec<&Value> = contracts
        .iter()
        .filter(|contract| {
            contract["tasks"].as_array().is_some_and(|tasks| {
                tasks.iter().any(|task| {
                    task.get("sessionId").and_then(Value::as_str) == Some(id)
                        || text(task, "workstreamId") == workstream
                })
            })
        })
        .collect();
    ranked.sort_by(|left, right| {
        active(right)
            .cmp(&active(left))
            .then_with(|| text(left, "code").cmp(text(right, "code")))
    });
    ranked.first().copied()
}

/// `refuseSession`.
fn refuse_session(session: Option<&Value>, id: &str, contract: Option<&Value>) -> Option<String> {
    let Some(session) = session else {
        return Some(format!(
            "Phiên {id} không tồn tại, nên prompt không được chuyển tới đó."
        ));
    };
    let (code, status) = (text(session, "code"), text(session, "status"));
    if !ROUTABLE.contains(&status) {
        return Some(format!(
            "Phiên {code} đang {}; hãy tiếp tục hoặc khởi động lại trước khi gửi prompt.",
            session_status(status)
        ));
    }
    if contract.is_some_and(|c| text(c, "status") == "cancelled") {
        let contract_code = contract.map_or("", |c| text(c, "code"));
        return Some(format!(
            "Phiên {code} thuộc về hợp đồng {contract_code} đã bị hủy."
        ));
    }
    if !EXECUTION_ROLES.contains(&text(session, "role")) {
        return None;
    }
    match contract {
        None => Some(format!(
            "Phiên {code} không có hợp đồng đã duyệt nào đứng sau nó, nên không có công việc nào được chuyển tới."
        )),
        Some(contract) if !active(contract) => Some(format!(
            "Hợp đồng {} đang {}, nên {code} không nhận được gì.",
            text(contract, "code"),
            describe(text(contract, "status"))
        )),
        Some(_) => None,
    }
}

/// `PROMPT_DELIVERY_LABELS`.
fn delivery_label(delivery: &str) -> &str {
    match delivery {
        "prompt" => "thường",
        "steer" => "điều hướng",
        "follow_up" => "theo dõi",
        other => other,
    }
}

/// `routeChatPrompt` over the state as JSON (`sessions` and `contracts` maps).
///
/// # Errors
/// The undeliverable reason (`prompt_undeliverable`'s message).
pub fn route_chat(state: &Value, delivery: &str, target: Option<&str>) -> Result<Route, String> {
    let contracts: Vec<Value> = state["contracts"]
        .as_object()
        .map_or_else(Vec::new, |m| m.values().cloned().collect());
    if let Some(id) = target {
        let session = state["sessions"].get(id);
        let contract = session.and_then(|s| contract_of_session(s, &contracts));
        // A refused target is never replaced: the user named it on purpose.
        if let Some(refusal) = refuse_session(session, id, contract) {
            return Err(format!(
                "Prompt không được gửi vì phiên bạn chọn không nhận được nó. Refused: {refusal}"
            ));
        }
        let code = session.map_or("", |s| text(s, "code"));
        return Ok(Route {
            target_session_id: Some(id.to_owned()),
            target_contract_id: contract.map(|c| text(c, "id").to_owned()),
            reason: format!("Prompt gửi tới phiên {code} mà bạn đã chọn."),
        });
    }
    if delivery != "prompt" {
        return Err(format!(
            "Prompt {} cần một phiên đang hoạt động để gửi tới, và chưa chọn phiên nào.",
            delivery_label(delivery)
        ));
    }
    Ok(Route {
        target_session_id: None,
        target_contract_id: None,
        reason: "Mở một phiên omp trò chuyện mới trong thư mục này.".to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_chat_prompt_opens_a_new_chat_or_goes_where_it_was_sent() {
        let state = json!({
            "contracts": {},
            "sessions": {
                "s1": { "id": "s1", "code": "S1", "role": "chat", "status": "idle", "workstreamId": "chat-1" },
                "s2": { "id": "s2", "code": "S2", "role": "chat", "status": "archived", "workstreamId": "chat-2" },
            },
        });
        let fresh = route_chat(&state, "prompt", None).expect("new chat");
        assert_eq!(fresh.target_session_id, None);
        assert_eq!(
            fresh.reason,
            "Mở một phiên omp trò chuyện mới trong thư mục này."
        );
        let named = route_chat(&state, "steer", Some("s1")).expect("named");
        assert_eq!(named.target_session_id.as_deref(), Some("s1"));
        assert_eq!(named.reason, "Prompt gửi tới phiên S1 mà bạn đã chọn.");
        assert_eq!(
            route_chat(&state, "prompt", Some("s2")).expect_err("archived"),
            "Prompt không được gửi vì phiên bạn chọn không nhận được nó. Refused: Phiên S2 đang đã lưu trữ; hãy tiếp tục hoặc khởi động lại trước khi gửi prompt."
        );
        assert_eq!(
            route_chat(&state, "follow_up", None).expect_err("no target"),
            "Prompt theo dõi cần một phiên đang hoạt động để gửi tới, và chưa chọn phiên nào."
        );
    }
}
