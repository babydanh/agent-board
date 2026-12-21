//! `sessionInsight.ts`: the insight a run's bridge pushes (todo phases, plan mode, subagent rows),
//! checked field by field and bounded to the `CompanySessionInsight` schema before it reaches
//! state. The bridge is trusted only as far as its frame shape.
//!
//! Text is clipped to whole characters within the limit in UTF-16 units (Node slices code units
//! and can split a surrogate pair; Rust strings cannot hold half of one).
//!
//! Scope: per call, no state.

use serde_json::{Map, Value, json};

const TODO_STATUSES: [&str; 5] = [
    "pending",
    "in_progress",
    "completed",
    "abandoned",
    "blocked",
];
const SUBAGENT_STATUSES: [&str; 5] = ["pending", "running", "completed", "failed", "aborted"];
const MAX_PHASES: usize = 50;
const MAX_TASKS: usize = 200;
const MAX_SUBAGENTS: usize = 40;
const MAX_PHASE_NAME: usize = 200;
const MAX_TASK_TEXT: usize = 400;
const MAX_SUBAGENT_ID: usize = 200;
const MAX_AGENT: usize = 80;
const MAX_TOOL: usize = 80;
const MAX_PLAN_MODE: usize = 64;

/// `readText`: a string field clipped to `max` UTF-16 units.
fn read_text(source: &Map<String, Value>, key: &str, max: usize) -> Option<String> {
    let text = source.get(key)?.as_str()?;
    let mut units = 0;
    let end = text
        .char_indices()
        .find(|(_, c)| {
            units += c.len_utf16();
            units > max
        })
        .map_or(text.len(), |(at, _)| at);
    Some(text[..end].to_owned())
}

/// `readCount`: a finite, non-negative number within `max`.
fn read_count(source: &Map<String, Value>, key: &str, max: f64) -> Option<Value> {
    let value = source.get(key)?;
    let number = value.as_f64()?;
    (number.is_finite() && (0.0..=max).contains(&number)).then(|| value.clone())
}

fn one_of(values: &[&str], value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?;
    values.contains(&text).then(|| text.to_owned())
}

fn read_tasks(value: Option<&Value>) -> Option<Vec<Value>> {
    let rows = value?.as_array()?;
    let tasks = rows
        .iter()
        .take(MAX_TASKS)
        .filter_map(Value::as_object)
        .filter_map(|raw| {
            let content = read_text(raw, "content", MAX_TASK_TEXT)?;
            let status = one_of(&TODO_STATUSES, raw.get("status"))?;
            let mut task = json!({ "content": content, "status": status });
            if let Some(blocker) = read_text(raw, "blocker", MAX_TASK_TEXT) {
                task["blocker"] = json!(blocker);
            }
            Some(task)
        })
        .collect();
    Some(tasks)
}

/// `readTodo`: a todo list in the omp shape (`{ phases: [{ name, tasks }] }`).
fn read_todo(source: &Map<String, Value>) -> Option<Value> {
    let phases: Vec<Value> = source
        .get("phases")?
        .as_array()?
        .iter()
        .take(MAX_PHASES)
        .filter_map(Value::as_object)
        .filter_map(|raw| {
            let name = read_text(raw, "name", MAX_PHASE_NAME)?;
            let tasks = read_tasks(raw.get("tasks"))?;
            Some(json!({ "name": name, "tasks": tasks }))
        })
        .collect();
    Some(json!({ "phases": phases }))
}

fn read_subagent(raw: &Map<String, Value>) -> Option<Value> {
    let mut row = json!({
        "id": read_text(raw, "id", MAX_SUBAGENT_ID)?,
        "agent": read_text(raw, "agent", MAX_AGENT)?,
        "status": one_of(&SUBAGENT_STATUSES, raw.get("status"))?,
        "tokens": read_count(raw, "tokens", f64::INFINITY)?,
        "durationMs": read_count(raw, "durationMs", f64::INFINITY)?,
    });
    let texts = [("task", MAX_TASK_TEXT), ("currentTool", MAX_TOOL)];
    for (key, max) in texts {
        if let Some(text) = read_text(raw, key, max) {
            row[key] = json!(text);
        }
    }
    let counts = [
        ("contextTokens", f64::INFINITY),
        ("contextWindow", f64::INFINITY),
        ("costUsd", f64::INFINITY),
        ("completionPercent", 100.0),
    ];
    for (key, max) in counts {
        if let Some(count) = read_count(raw, key, max) {
            row[key] = count;
        }
    }
    Some(row)
}

/// `parseSessionInsight`: the session's `insight` value, or `None` when the frame has no plan
/// mode. Malformed phases, tasks and subagent rows are dropped, never fatal.
#[must_use]
pub fn parse_session_insight(event: &Value, observed_at: &str) -> Option<Value> {
    let event = event.as_object()?;
    let plan_mode = read_text(event, "planMode", MAX_PLAN_MODE)?;
    let mut insight = json!({ "observedAt": observed_at });
    if let Some(todo) = event
        .get("todo")
        .and_then(Value::as_object)
        .and_then(read_todo)
    {
        insight["todo"] = todo;
    }
    insight["planMode"] = json!(plan_mode);
    let subagents: Vec<Value> = event
        .get("subagents")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(MAX_SUBAGENTS)
        .filter_map(Value::as_object)
        .filter_map(read_subagent)
        .collect();
    insight["subagents"] = json!(subagents);
    Some(insight)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::parse_session_insight;

    const AT: &str = "2026-12-20T00:00:00.000Z";

    // TC-INSIGHT-01 (sessionInsight.ts:134): no plan mode is no insight.
    #[test]
    fn a_frame_without_a_plan_mode_is_no_insight() {
        assert_eq!(parse_session_insight(&json!({ "k": "insight" }), AT), None);
        assert_eq!(parse_session_insight(&json!({ "planMode": 3 }), AT), None);
    }

    // TC-INSIGHT-02: bad phases, tasks and rows are dropped, the rest kept and clipped.
    #[test]
    fn malformed_rows_are_dropped_and_text_is_clipped() {
        let long = "x".repeat(500);
        let event = json!({
            "planMode": "plan",
            "todo": { "phases": [
                { "name": "A", "tasks": [
                    { "content": long, "status": "in_progress", "blocker": "b" },
                    { "content": "bad", "status": "nope" },
                    "not a task"
                ] },
                { "name": 7, "tasks": [] },
                { "name": "B" }
            ] },
            "subagents": [
                { "id": "s1", "agent": "explore", "status": "running", "tokens": 12, "durationMs": 300,
                  "task": "t", "currentTool": "read", "contextTokens": 5, "completionPercent": 50, "extra": 1 },
                { "id": "s2", "agent": "explore", "status": "running", "tokens": -1, "durationMs": 1 },
                { "id": "s3", "agent": "explore", "status": "running", "tokens": 1, "durationMs": 1, "completionPercent": 101 }
            ]
        });
        let insight = parse_session_insight(&event, AT).expect("insight");
        assert_eq!(
            insight,
            json!({
                "observedAt": AT,
                "todo": { "phases": [
                    { "name": "A", "tasks": [ { "content": "x".repeat(400), "status": "in_progress", "blocker": "b" } ] }
                ] },
                "planMode": "plan",
                "subagents": [
                    { "id": "s1", "agent": "explore", "status": "running", "tokens": 12, "durationMs": 300,
                      "task": "t", "currentTool": "read", "contextTokens": 5, "completionPercent": 50 },
                    { "id": "s3", "agent": "explore", "status": "running", "tokens": 1, "durationMs": 1 }
                ]
            })
        );
    }

    // TC-INSIGHT-03: a todo that is not an object is left out; subagents default to none.
    #[test]
    fn a_missing_todo_and_subagents_read_as_none() {
        let insight = parse_session_insight(&json!({ "planMode": "off", "todo": [1] }), AT);
        assert_eq!(
            insight,
            Some(json!({ "observedAt": AT, "planMode": "off", "subagents": [] }))
        );
    }
}
