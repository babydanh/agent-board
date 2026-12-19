//! The tool-usage statistics `~/.omp/scripts/tool-usage.py` writes
//! (`toolUsage.ts`): calls and failures per skill, MCP tool and built-in tool,
//! and the estimated Claude token usage. Read loosely: a field of another type
//! counts as absent, and a missing or malformed file is a reason, never an error.

use std::io::Read;
use std::path::Path;

use serde_json::{Map, Value, json};

const GENERATE_HINT: &str = "Chạy: python ~/.omp/scripts/tool-usage.py";
const TOKEN_KINDS: [&str; 4] = ["main", "subagent", "skill", "plugin"];
/// Largest statistics file read; tool-usage.py writes far less.
const FILE_MAX_BYTES: u64 = 16 * 1024 * 1024;

/// `toolUsageFailure`: the message with no statistics and the reason.
pub(crate) fn failure(request_id: &str, reason: &str) -> Value {
    json!({
        "type": "ledgerToolUsage",
        "requestId": request_id,
        "ok": false,
        "running": false,
        "generatedAt": null,
        "days": null,
        "transcripts": {},
        "rows": [],
        "unusedSkills": {},
        "tokenUsage": { "totalUnits": 0, "rows": [] },
        "nameOnlyCandidates": [],
        "reason": reason,
    })
}

/// `readToolUsage`.
pub(crate) fn read(request_id: &str, file: &Path) -> Value {
    let text = match std::fs::File::open(file) {
        Ok(handle) => {
            let mut text = String::new();
            match handle.take(FILE_MAX_BYTES).read_to_string(&mut text) {
                Ok(_) => text,
                Err(error) => return unreadable(request_id, &error.to_string()),
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return failure(
                request_id,
                &format!("Không tìm thấy file tool-usage.json. {GENERATE_HINT}"),
            );
        }
        Err(error) => return unreadable(request_id, &error.to_string()),
    };
    let data: Value = match serde_json::from_str(&text) {
        Ok(data) => data,
        Err(error) => return unreadable(request_id, &error.to_string()),
    };
    let Some(record) = data.as_object() else {
        return unreadable(request_id, "Dữ liệu không phải JSON object.");
    };
    let (Some(generated_at), Some(days), Some(rows)) = (
        record.get("generated_at").and_then(Value::as_str),
        record.get("days").filter(|days| days.is_number()),
        record.get("rows").and_then(Value::as_array),
    ) else {
        return unreadable(request_id, "Thiếu trường generated_at, days hoặc rows.");
    };
    json!({
        "type": "ledgerToolUsage",
        "requestId": request_id,
        "ok": true,
        "running": false,
        "generatedAt": generated_at,
        "days": days,
        "transcripts": number_record(record.get("transcripts")),
        "rows": rows.iter().filter_map(usage_row).collect::<Vec<_>>(),
        "unusedSkills": string_list_record(record.get("unused_skills")),
        "tokenUsage": token_usage(record.get("token_usage")),
        "nameOnlyCandidates": string_list(record.get("name_only_candidates")),
        "reason": "",
    })
}

fn unreadable(request_id: &str, detail: &str) -> Value {
    failure(
        request_id,
        &format!("Không đọc được tool-usage.json: {detail} {GENERATE_HINT}"),
    )
}

fn number(value: Option<&Value>) -> Value {
    value
        .filter(|value| value.is_number())
        .cloned()
        .unwrap_or_else(|| json!(0))
}

fn string_list(value: Option<&Value>) -> Vec<Value> {
    value.and_then(Value::as_array).map_or_default(|items| {
        items
            .iter()
            .filter(|item| item.is_string())
            .cloned()
            .collect()
    })
}

fn usage_row(value: &Value) -> Option<Value> {
    let row = value.as_object()?;
    let (cli, kind, name) = (
        row.get("cli").filter(|v| v.is_string())?,
        row.get("kind").filter(|v| v.is_string())?,
        row.get("name").filter(|v| v.is_string())?,
    );
    let top_errors: Vec<Value> = row
        .get("top_errors")
        .and_then(Value::as_array)
        .map_or_default(|items| {
            items
                .iter()
                .filter(|item| {
                    item.as_array().is_some_and(|pair| {
                        pair.len() == 2 && pair[0].is_string() && pair[1].is_number()
                    })
                })
                .cloned()
                .collect()
        });
    Some(json!({
        "cli": cli,
        "kind": kind,
        "name": name,
        "calls": number(row.get("calls")),
        "ok": number(row.get("ok")),
        "err": number(row.get("err")),
        "sessions": number(row.get("sessions")),
        "last": row.get("last").filter(|v| v.is_string()).cloned().unwrap_or(Value::Null),
        "topErrors": top_errors,
    }))
}

/// Files written before token usage existed have no `token_usage`: an empty table.
fn token_usage(value: Option<&Value>) -> Value {
    let Some(record) = value.and_then(Value::as_object) else {
        return json!({ "totalUnits": 0, "rows": [] });
    };
    let rows: Vec<Value> = record
        .get("rows")
        .and_then(Value::as_array)
        .map_or_default(|rows| rows.iter().filter_map(token_row).collect());
    json!({ "totalUnits": number(record.get("total_units")), "rows": rows })
}

fn token_row(value: &Value) -> Option<Value> {
    let row = value.as_object()?;
    let kind = row
        .get("kind")
        .and_then(Value::as_str)
        .filter(|kind| TOKEN_KINDS.contains(kind))?;
    let name = row.get("name").filter(|v| v.is_string())?;
    Some(json!({
        "kind": kind,
        "name": name,
        "input": number(row.get("input")),
        "cacheWrite": number(row.get("cache_write")),
        "cacheRead": number(row.get("cache_read")),
        "output": number(row.get("output")),
        "messages": number(row.get("messages")),
        "units": number(row.get("units")),
        "share": number(row.get("share")),
        "models": string_list(row.get("models")),
    }))
}

fn plain_object(value: Option<&Value>) -> Option<&Map<String, Value>> {
    value.and_then(Value::as_object)
}

fn number_record(value: Option<&Value>) -> Value {
    let Some(record) = plain_object(value) else {
        return json!({});
    };
    Value::Object(
        record
            .iter()
            .filter(|(_, v)| v.is_number())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
    )
}

fn string_list_record(value: Option<&Value>) -> Value {
    let Some(record) = plain_object(value) else {
        return json!({});
    };
    Value::Object(
        record
            .iter()
            .map(|(key, entries)| (key.clone(), Value::Array(string_list(Some(entries)))))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_should_say_how_to_make_it() {
        let reply = read(
            "r",
            &std::env::temp_dir().join("pa-ledger-no-such-tool-usage.json"),
        );
        assert_eq!(
            reply["reason"],
            format!("Không tìm thấy file tool-usage.json. {GENERATE_HINT}")
        );
    }

    #[test]
    fn a_row_should_keep_its_error_pairs_only() {
        let row = usage_row(
            &json!({"cli": "c", "kind": "k", "name": "n", "top_errors": [["boom", 1], ["x"]]}),
        );
        assert_eq!(
            row.map(|r| r["topErrors"].clone()),
            Some(json!([["boom", 1]]))
        );
    }

    #[test]
    fn a_token_row_of_another_kind_should_be_dropped() {
        assert_eq!(token_row(&json!({"kind": "other", "name": "n"})), None);
    }
}
