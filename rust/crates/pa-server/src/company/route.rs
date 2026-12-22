//! `routePrompt` (`contextRouter.ts`). A chat prompt: a named session is honoured or refused,
//! with none named it opens a new chat session, and a refused target is never swapped for a new
//! one. A company prompt: a named session, a named Contract, else a new workstream at the
//! Director. Pure: it reads the records it is handed and never the prompt body.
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
    /// The role that handles the prompt next.
    pub role: String,
    /// The workstream it belongs to; `None` while the Director still picks one.
    pub workstream_id: Option<String>,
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
            role: session.map_or("chat", |s| text(s, "role")).to_owned(),
            workstream_id: session.map(|s| text(s, "workstreamId").to_owned()),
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
        role: "chat".to_owned(),
        workstream_id: None,
    })
}

/// `refuseContract`.
fn refuse_contract(contract: Option<&Value>, id: &str) -> Option<String> {
    let Some(contract) = contract else {
        return Some(format!(
            "Hợp đồng {id} không tồn tại, nên prompt không được gắn vào đó."
        ));
    };
    (text(contract, "status") == "cancelled").then(|| {
        format!(
            "Hợp đồng {} đã bị hủy và không thể nhận công việc mới.",
            text(contract, "code")
        )
    })
}

/// `workstreamForContract` with no accepted relation: the one workstream its tasks name.
fn workstream_of_contract(contract: &Value) -> Option<String> {
    let streams: std::collections::BTreeSet<&str> = contract["tasks"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|task| text(task, "workstreamId"))
        .collect();
    let mut streams = streams.into_iter();
    match (streams.next(), streams.next()) {
        (Some(only), None) => Some(only.to_owned()),
        _ => None,
    }
}

/// `mostRecentDirector`: the newest routable Director of the workstream.
fn most_recent_director<'a>(sessions: &'a [Value], workstream: Option<&str>) -> Option<&'a Value> {
    let workstream = workstream?;
    sessions
        .iter()
        .filter(|s| text(s, "role") == "director" && text(s, "workstreamId") == workstream)
        .filter(|s| ROUTABLE.contains(&text(s, "status")))
        .min_by(|l, r| {
            text(r, "lastUsedAt")
                .cmp(text(l, "lastUsedAt"))
                .then_with(|| text(l, "code").cmp(text(r, "code")))
        })
}

/// `withRejections`.
fn with_rejections(reason: String, rejected: &[String]) -> String {
    if rejected.is_empty() {
        return reason;
    }
    format!("{reason} Refused: {}", rejected.join(" "))
}

/// The named session of a company prompt, when it takes it (`resolveTarget` step 1).
fn named_session(
    state: &Value,
    contracts: &[Value],
    id: &str,
    rejected: &mut Vec<String>,
) -> Option<Route> {
    let session = state["sessions"].get(id);
    let contract = session.and_then(|s| contract_of_session(s, contracts));
    if let Some(refusal) = refuse_session(session, id, contract) {
        rejected.push(refusal);
        return None;
    }
    let session = session?;
    let (code, role, workstream) = (
        text(session, "code"),
        text(session, "role"),
        text(session, "workstreamId"),
    );
    let of_contract =
        contract.map_or_else(String::new, |c| format!(" of contract {}", text(c, "code")));
    Some(Route {
        target_session_id: Some(id.to_owned()),
        target_contract_id: contract.map(|c| text(c, "id").to_owned()),
        reason: format!(
            "Prompt goes to the session the user named, {code} ({role}), in workstream {workstream}{of_contract}."
        ),
        role: role.to_owned(),
        workstream_id: Some(workstream.to_owned()),
    })
}

/// The named Contract of a company prompt, at its newest Director (`resolveTarget` step 2).
fn named_contract(
    sessions: &[Value],
    contracts: &[Value],
    id: &str,
    rejected: &mut Vec<String>,
) -> Option<Route> {
    let contract = contracts.iter().find(|c| text(c, "id") == id);
    if let Some(refusal) = refuse_contract(contract, id) {
        rejected.push(refusal);
        return None;
    }
    let contract = contract?;
    let workstream = workstream_of_contract(contract);
    let director = most_recent_director(sessions, workstream.as_deref());
    let (code, status) = (text(contract, "code"), describe(text(contract, "status")));
    let reason = match &workstream {
        Some(ws) => format!("Prompt joins contract {code} ({status}) in workstream {ws}."),
        None => {
            format!("Prompt joins contract {code} ({status}); the Director picks the workstream.")
        }
    };
    Some(Route {
        target_session_id: director.map(|d| text(d, "id").to_owned()),
        target_contract_id: Some(id.to_owned()),
        reason,
        role: "director".to_owned(),
        workstream_id: workstream,
    })
}

/// `routePrompt` for a company prompt (`acceptedRelation` is always null at submit, so the
/// ladder is the named session, the named Contract, then a new workstream at the Director).
///
/// # Errors
/// The undeliverable reason (`prompt_undeliverable`'s message).
pub fn route_company(
    state: &Value,
    delivery: &str,
    target_session: Option<&str>,
    target_contract: Option<&str>,
) -> Result<Route, String> {
    let values = |key: &str| -> Vec<Value> {
        state[key]
            .as_object()
            .map_or_else(Vec::new, |m| m.values().cloned().collect())
    };
    let (contracts, sessions) = (values("contracts"), values("sessions"));
    let mut rejected = Vec::new();
    let candidate = target_session
        .and_then(|id| named_session(state, &contracts, id, &mut rejected))
        .or_else(|| {
            target_contract.and_then(|id| named_contract(&sessions, &contracts, id, &mut rejected))
        });
    // Steering and follow-ups address a run that exists: with no session resolved they are
    // refused rather than turned into a new workstream.
    if delivery != "prompt"
        && candidate
            .as_ref()
            .is_none_or(|c| c.target_session_id.is_none())
    {
        return Err(with_rejections(
            format!(
                "Prompt {} cần một phiên đang hoạt động để gửi tới, và không có phiên nào được chỉ định hay tìm thấy.",
                delivery_label(delivery)
            ),
            &rejected,
        ));
    }
    if let Some(candidate) = candidate {
        return Ok(candidate);
    }
    Ok(Route {
        target_session_id: None,
        target_contract_id: None,
        reason: with_rejections(
            "Không có hợp đồng hay workstream đã duyệt nào khớp với prompt này, nên Director mở một workstream mới.".to_owned(),
            &rejected,
        ),
        role: "director".to_owned(),
        workstream_id: None,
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
    // TC-ROUTE-02: a company prompt follows Node's ladder: a named session, a named Contract (at
    // its Director, or a new one in its workstream), else a new workstream at the Director; a
    // steer with nowhere to go is refused with every refusal named.
    #[test]
    fn a_company_prompt_follows_the_contract_ladder() {
        let state = json!({
            "contracts": {
                "c1": { "id": "c1", "code": "C1", "status": "running",
                        "tasks": [ { "id": "t1", "workstreamId": "ws-a" } ] },
                "c2": { "id": "c2", "code": "C2", "status": "cancelled", "tasks": [] },
            },
            "sessions": {
                "d1": { "id": "d1", "code": "S1", "role": "director", "status": "idle",
                        "workstreamId": "ws-a", "lastUsedAt": "2026-01-01T00:00:00.000Z" },
                "d2": { "id": "d2", "code": "S2", "role": "director", "status": "idle",
                        "workstreamId": "ws-a", "lastUsedAt": "2026-01-02T00:00:00.000Z" },
                "w1": { "id": "w1", "code": "S3", "role": "worker", "status": "idle",
                        "workstreamId": "ws-b", "lastUsedAt": "2026-01-01T00:00:00.000Z" },
            },
        });
        let fresh = route_company(&state, "prompt", None, None).expect("new workstream");
        assert_eq!(fresh.role, "director");
        assert_eq!((fresh.target_session_id, fresh.workstream_id), (None, None));
        assert_eq!(
            fresh.reason,
            "Không có hợp đồng hay workstream đã duyệt nào khớp với prompt này, nên Director mở một workstream mới."
        );
        let joined = route_company(&state, "prompt", None, Some("c1")).expect("contract");
        assert_eq!(
            joined.target_session_id.as_deref(),
            Some("d2"),
            "the newest Director"
        );
        assert_eq!(joined.workstream_id.as_deref(), Some("ws-a"));
        assert_eq!(joined.target_contract_id.as_deref(), Some("c1"));
        assert_eq!(
            joined.reason,
            "Prompt joins contract C1 (đang chạy) in workstream ws-a."
        );
        let named = route_company(&state, "steer", Some("d1"), None).expect("named");
        assert_eq!(named.role, "director");
        assert_eq!(
            named.reason,
            "Prompt goes to the session the user named, S1 (director), in workstream ws-a of contract C1."
        );
        assert_eq!(
            route_company(&state, "prompt", Some("w1"), Some("c2"))
                .expect("refused both")
                .reason,
            "Không có hợp đồng hay workstream đã duyệt nào khớp với prompt này, nên Director mở một workstream mới. Refused: Phiên S3 không có hợp đồng đã duyệt nào đứng sau nó, nên không có công việc nào được chuyển tới. Hợp đồng C2 đã bị hủy và không thể nhận công việc mới."
        );
        assert_eq!(
            route_company(&state, "follow_up", None, Some("c2")).expect_err("nowhere"),
            "Prompt theo dõi cần một phiên đang hoạt động để gửi tới, và không có phiên nào được chỉ định hay tìm thấy. Refused: Hợp đồng C2 đã bị hủy và không thể nhận công việc mới."
        );
    }
}
