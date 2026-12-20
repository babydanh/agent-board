//! `buildSessionHandoff` + `renderHandoffText` (`handoff.ts`): the bounded packet a session
//! leaves behind when it goes idle, over the stored records as JSON. No transcript goes in: only
//! records the caller selected, evidence by artifact id.
//!
//! Scope: stateless.

use pa_domain::company::engine::build_preview;
use serde_json::{Map, Value, json};

use crate::company::error::Failure;

const TASKS: usize = 12;
const DECISIONS: usize = 12;
const EVIDENCE: usize = 8;
const FAILURES: usize = 6;
const TEXT: usize = 600;
/// `HANDOFF_MAX_BYTES`.
const MAX_BYTES: usize = 64 * 1024;

/// What one handoff is built from (`HandoffInput` with no refs and no native entry id, as the
/// runtime's idle path builds it).
pub struct HandoffInput<'a> {
    /// The session.
    pub session: &'a Value,
    /// The Contract behind it.
    pub contract: Option<&'a Value>,
    /// Its tasks.
    pub tasks: Vec<&'a Value>,
    /// Every evidence record.
    pub evidence: Vec<&'a Value>,
    /// Its attempts.
    pub attempts: Vec<&'a Value>,
    /// `nextAction`.
    pub next_action: &'a str,
    /// `generatedAt`.
    pub generated_at: &'a str,
}

/// `truncate`: `limit` graphemes, with an ellipsis only when something was dropped. Node checks
/// UTF-16 length first; a string within that is returned whole.
fn truncate(text: &str, limit: usize) -> String {
    if text.encode_utf16().count() <= limit {
        return text.to_owned();
    }
    let kept = build_preview(text, limit);
    if kept.len() < text.len() {
        format!("{kept}…")
    } else {
        kept
    }
}

fn s<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn insert(map: &mut Map<String, Value>, key: &str, value: Option<&Value>) {
    if let Some(value) = value.filter(|v| !v.is_null()) {
        map.insert(key.to_owned(), value.clone());
    }
}

fn evidence_entry(record: &Value) -> Value {
    let command = &record["command"];
    let mut parts = vec![s(command, "executable").to_owned()];
    parts.extend(
        command["argv"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|a| a.as_str().unwrap_or_default().to_owned()),
    );
    let mut entry = Map::new();
    entry.insert("id".to_owned(), json!(s(record, "id")));
    entry.insert("command".to_owned(), json!(parts.join(" ")));
    entry.insert("cwd".to_owned(), json!(s(command, "cwd")));
    insert(&mut entry, "exitCode", record.get("exitCode"));
    insert(&mut entry, "signal", record.get("signal"));
    let passed = record.get("exitCode") == Some(&json!(0))
        && record.get("signal").is_none_or(Value::is_null);
    entry.insert("passed".to_owned(), json!(passed));
    entry.insert(
        "criterionIds".to_owned(),
        record
            .get("criterionIds")
            .cloned()
            .unwrap_or_else(|| json!([])),
    );
    insert(
        &mut entry,
        "stdoutArtifactId",
        record.get("stdoutArtifactId"),
    );
    insert(
        &mut entry,
        "stderrArtifactId",
        record.get("stderrArtifactId"),
    );
    entry.insert("endedAt".to_owned(), json!(s(record, "endedAt")));
    Value::Object(entry)
}

fn failure_entry(attempt: &Value, tasks: &[&Value]) -> Option<Value> {
    let status = s(attempt, "status");
    if status == "passed" || status == "running" {
        return None;
    }
    let task_id = s(attempt, "taskId");
    let code = tasks
        .iter()
        .find(|t| s(t, "id") == task_id)
        .map_or(task_id, |t| s(t, "code"));
    let error = attempt
        .get("error")
        .and_then(Value::as_str)
        .unwrap_or(status);
    let ended = attempt
        .get("endedAt")
        .and_then(Value::as_str)
        .unwrap_or_else(|| s(attempt, "startedAt"));
    Some(json!({
        "attemptId": s(attempt, "id"),
        "taskCode": code,
        "error": truncate(error, TEXT),
        "evidenceIds": attempt.get("evidenceIds").cloned().unwrap_or_else(|| json!([])),
        "endedAt": ended,
    }))
}

fn capped<T>(items: Vec<T>, limit: usize) -> (Vec<T>, usize) {
    let dropped = items.len().saturating_sub(limit);
    (items.into_iter().take(limit).collect(), dropped)
}

/// `buildSessionHandoff`.
///
/// # Errors
/// `company_handoff_too_large` over 64 KiB.
pub fn build(input: &HandoffInput<'_>) -> Result<Value, Failure> {
    let session = input.session;
    let mut evidence = input.evidence.clone();
    evidence.sort_by(|l, r| {
        s(r, "endedAt")
            .cmp(s(l, "endedAt"))
            .then_with(|| s(l, "id").cmp(s(r, "id")))
    });
    let failures: Vec<Value> = input
        .attempts
        .iter()
        .filter_map(|a| failure_entry(a, &input.tasks))
        .collect();
    let decisions: Vec<String> = input
        .contract
        .and_then(|c| c["decisions"].as_array())
        .into_iter()
        .flatten()
        .map(|d| d.as_str().unwrap_or_default().to_owned())
        .collect();
    let (tasks, tasks_dropped) = capped(input.tasks.clone(), TASKS);
    let (decisions, decisions_dropped) = capped(decisions, DECISIONS);
    let (evidence, evidence_dropped) = capped(evidence, EVIDENCE);
    let (failures, failures_dropped) = capped(failures, FAILURES);
    let mut source = Map::new();
    source.insert("sessionId".to_owned(), json!(s(session, "id")));
    source.insert("sessionCode".to_owned(), json!(s(session, "code")));
    source.insert("role".to_owned(), json!(s(session, "role")));
    source.insert("workstreamId".to_owned(), json!(s(session, "workstreamId")));
    source.insert("runEpoch".to_owned(), session["runEpoch"].clone());
    insert(
        &mut source,
        "nativeSessionId",
        session.get("nativeSessionId"),
    );
    insert(
        &mut source,
        "nativeSessionPath",
        session.get("nativeSessionPath"),
    );
    source.insert("lastUsedAt".to_owned(), json!(s(session, "lastUsedAt")));
    let handoff = json!({
        "version": 1,
        "source": source,
        "contract": input.contract.map(|c| json!({ "id": s(c, "id"), "code": s(c, "code"), "revision": c["revision"] })),
        "requirements": [],
        "tasks": tasks.iter().map(|t| json!({
            "id": s(t, "id"),
            "code": s(t, "code"),
            "title": truncate(s(t, "title"), TEXT),
            "status": s(t, "status"),
            "requirementIds": t.get("requirementIds").cloned().unwrap_or_else(|| json!([])),
            "writeScopes": t.get("writeScopes").cloned().unwrap_or_else(|| json!([])),
        })).collect::<Vec<_>>(),
        "refs": [],
        "decisions": decisions.iter().map(|d| truncate(d, TEXT)).collect::<Vec<_>>(),
        "evidence": evidence.iter().map(|e| evidence_entry(e)).collect::<Vec<_>>(),
        "failures": failures,
        "nextAction": truncate(input.next_action, TEXT),
        "truncated": {
            "requirements": 0, "tasks": tasks_dropped, "refs": 0,
            "decisions": decisions_dropped, "evidence": evidence_dropped, "failures": failures_dropped,
        },
        "generatedAt": input.generated_at,
    });
    let bytes = handoff.to_string().len();
    if bytes > MAX_BYTES {
        return Err(Failure::new(
            "company_handoff_too_large",
            format!(
                "Handoff for {} serializes to {bytes} bytes, over the {MAX_BYTES} byte limit.",
                s(session, "code")
            ),
        ));
    }
    Ok(handoff)
}

/// `renderHandoffText`.
#[must_use]
pub fn render(handoff: &Value) -> String {
    let source = &handoff["source"];
    let mut lines = vec![format!(
        "Handoff from {} ({})",
        s(source, "sessionCode"),
        s(source, "role")
    )];
    if !s(source, "nativeSessionId").is_empty() {
        lines.push(format!("Native session: {}", s(source, "nativeSessionId")));
    }
    if let Some(contract) = handoff["contract"].as_object() {
        let revision = contract.get("revision").cloned().unwrap_or(Value::Null);
        lines.push(format!(
            "Contract {} revision {revision}",
            contract
                .get("code")
                .and_then(Value::as_str)
                .unwrap_or_default()
        ));
    }
    let list = |key: &str| handoff[key].as_array().cloned().unwrap_or_default();
    let tasks = list("tasks");
    if !tasks.is_empty() {
        lines.push("Tasks:".to_owned());
        for task in &tasks {
            lines.push(format!(
                "- {} ({}) {}",
                s(task, "code"),
                s(task, "status"),
                s(task, "title")
            ));
        }
    }
    let decisions = list("decisions");
    if !decisions.is_empty() {
        lines.push("Decisions already taken:".to_owned());
        for decision in &decisions {
            lines.push(format!("- {}", decision.as_str().unwrap_or_default()));
        }
    }
    let evidence = list("evidence");
    if !evidence.is_empty() {
        lines.push("Latest verification:".to_owned());
        for record in &evidence {
            let verdict = if record["passed"] == json!(true) {
                "passed".to_owned()
            } else {
                let cause = record.get("signal").or_else(|| record.get("exitCode"));
                format!(
                    "failed ({})",
                    cause.map_or_else(
                        || "undefined".to_owned(),
                        |c| c.as_str().map_or_else(|| c.to_string(), str::to_owned)
                    )
                )
            };
            lines.push(format!("- {} [{verdict}]", s(record, "command")));
        }
    }
    let failures = list("failures");
    if !failures.is_empty() {
        lines.push("Outstanding failures:".to_owned());
        for failure in &failures {
            lines.push(format!(
                "- {}: {}",
                s(failure, "taskCode"),
                s(failure, "error")
            ));
        }
    }
    let order = [
        "requirements",
        "tasks",
        "refs",
        "decisions",
        "evidence",
        "failures",
    ];
    let dropped: Vec<String> = order
        .iter()
        .filter_map(|field| {
            let count = handoff["truncated"][*field].as_u64().unwrap_or(0);
            (count > 0).then(|| format!("{count} {field}"))
        })
        .collect();
    if !dropped.is_empty() {
        lines.push(format!(
            "Omitted for length: {}. The full records remain in the company store.",
            dropped.join(", ")
        ));
    }
    lines.push(format!("Next action: {}", s(handoff, "nextAction")));
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_idle_chat_session_hands_over_its_next_action_only() {
        let session = json!({ "id": "s1", "code": "S1", "role": "chat", "workstreamId": "chat-1", "runEpoch": 0, "nativeSessionId": "n1", "lastUsedAt": "t" });
        let handoff = build(&HandoffInput {
            session: &session,
            contract: None,
            tasks: vec![],
            evidence: vec![],
            attempts: vec![],
            next_action: "Await the next instruction.",
            generated_at: "t",
        })
        .expect("bounded");
        assert_eq!(
            render(&handoff),
            "Handoff from S1 (chat)\nNative session: n1\nNext action: Await the next instruction."
        );
        assert_eq!(
            truncate(&"é".repeat(601), 600),
            format!("{}…", "é".repeat(600))
        );
    }
}
