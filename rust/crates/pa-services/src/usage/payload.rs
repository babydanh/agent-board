//! The payloads of `usagePage.ts`: history, per-client burn and the limits
//! reply body. Each is parsed strictly: a missing required field fails the
//! whole payload with `usage_payload_invalid`, never a partial list.

use serde_json::{Map, Value, json};

use super::clock::iso_from_epoch_ms;
use super::error::{Code, UsageError, invalid_payload, read_failed, usage_failure};
use super::fields::{field, json_from_omp_output, num, number_field, string_field};
use super::quota::{Kind, Refresh};
use super::redact::{LABEL_MAX_LEN, redact_quota_text};

/// Per-client metrics the page shows, each summed over that client's providers.
const CLIENT_METRIC_KEYS: [&str; 6] = [
    "requests",
    "inputTokens",
    "outputTokens",
    "cacheReadTokens",
    "cacheWriteTokens",
    "costUsd",
];

/// `usageHistoryArgv`.
pub(crate) fn history_argv(days: i64) -> Vec<String> {
    [
        "usage",
        "--history",
        "--days",
        &days.to_string(),
        "--json",
        "--redact",
    ]
    .map(str::to_owned)
    .to_vec()
}

/// `usageClientsArgv`.
pub(crate) fn clients_argv(days: i64) -> Vec<String> {
    [
        "usage",
        "clients",
        "--days",
        &days.to_string(),
        "--json",
        "--redact",
    ]
    .map(str::to_owned)
    .to_vec()
}

/// The JSON object of an OMP command's output; not JSON is a payload failure.
fn payload_of(stdout: &str, label: &str) -> Result<Value, UsageError> {
    json_from_omp_output(stdout)
        .map_err(|error| invalid_payload(label, &format!("không phải JSON ({error})")))
}

fn field_number(source: &Value, key: &str, place: &str) -> Result<f64, UsageError> {
    number_field(source, key).ok_or_else(|| {
        invalid_payload(
            &format!("{place}.{key}"),
            "thiếu hoặc không phải số hữu hạn",
        )
    })
}

/// An optional number: absent or null is omitted; any other value must be a finite number.
fn optional_field_number(
    source: &Value,
    key: &str,
    place: &str,
) -> Result<Option<f64>, UsageError> {
    if field(source, key).is_null() {
        return Ok(None);
    }
    field_number(source, key, place).map(Some)
}

fn field_string<'a>(source: &'a Value, key: &str, place: &str) -> Result<&'a str, UsageError> {
    field(source, key)
        .as_str()
        .ok_or_else(|| invalid_payload(&format!("{place}.{key}"), "thiếu hoặc không phải chuỗi"))
}

fn field_array<'a>(source: &'a Value, key: &str, place: &str) -> Result<&'a [Value], UsageError> {
    field(source, key)
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| {
            invalid_payload(&format!("{place}.{key}"), "thiếu hoặc không phải danh sách")
        })
}

fn field_time(source: &Value, key: &str, place: &str) -> Result<String, UsageError> {
    iso_from_epoch_ms(number_field(source, key)).ok_or_else(|| {
        invalid_payload(
            &format!("{place}.{key}"),
            "thiếu hoặc không phải mốc thời gian (ms)",
        )
    })
}

/// Optional text. An empty string counts as absent.
fn optional_text<'a>(source: &'a Value, key: &str) -> Option<&'a str> {
    Some(string_field(source, key)).filter(|text| !text.is_empty())
}

/// Optional account text, masked the same way limit labels are.
fn optional_account_text(source: &Value, key: &str) -> Option<String> {
    optional_text(source, key).map(|text| redact_quota_text(text, LABEL_MAX_LEN))
}

/// `parseOmpHistoryPayload`: `(sinceAt, entries)`, times as ISO.
///
/// # Errors
/// `usage_payload_invalid`.
pub(crate) fn parse_history_payload(stdout: &str) -> Result<(String, Vec<Value>), UsageError> {
    const PLACE: &str = "usage history";
    let payload = payload_of(stdout, PLACE)?;
    let since_at = field_time(&payload, "sinceMs", PLACE)?;
    let entries = field_array(&payload, "entries", PLACE)?
        .iter()
        .enumerate()
        .map(|(index, entry)| history_entry(entry, &format!("{PLACE}.entries[{index}]")))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((since_at, entries))
}

fn history_entry(entry: &Value, place: &str) -> Result<Value, UsageError> {
    // Read in the order Node reads them, so the first bad field is the one reported.
    let used_fraction = optional_field_number(entry, "usedFraction", place)?;
    let mut out = Map::new();
    out.insert(
        "recordedAt".to_owned(),
        field_time(entry, "recordedAt", place)?.into(),
    );
    out.insert(
        "provider".to_owned(),
        field_string(entry, "provider", place)?.into(),
    );
    out.insert(
        "accountKey".to_owned(),
        field_string(entry, "accountKey", place)?.into(),
    );
    insert_some(
        &mut out,
        "email",
        optional_account_text(entry, "email").map(Value::from),
    );
    insert_some(
        &mut out,
        "accountId",
        optional_account_text(entry, "accountId").map(Value::from),
    );
    out.insert(
        "limitId".to_owned(),
        field_string(entry, "limitId", place)?.into(),
    );
    out.insert(
        "label".to_owned(),
        field_string(entry, "label", place)?.into(),
    );
    insert_some(
        &mut out,
        "windowLabel",
        optional_text(entry, "windowLabel").map(Value::from),
    );
    insert_some(&mut out, "usedFraction", used_fraction.map(num));
    insert_some(
        &mut out,
        "status",
        optional_text(entry, "status").map(Value::from),
    );
    insert_some(
        &mut out,
        "resetAt",
        iso_from_epoch_ms(number_field(entry, "resetsAt")).map(Value::from),
    );
    Ok(Value::Object(out))
}

fn insert_some(map: &mut Map<String, Value>, key: &str, value: Option<Value>) {
    if let Some(value) = value {
        map.insert(key.to_owned(), value);
    }
}

/// `parseOmpClientsPayload`: a client is named by its hostname, else its install id.
///
/// # Errors
/// `usage_payload_invalid`.
pub(crate) fn parse_clients_payload(stdout: &str) -> Result<Vec<Value>, UsageError> {
    const PLACE: &str = "usage clients";
    let payload = payload_of(stdout, PLACE)?;
    field_array(&payload, "clients", PLACE)?
        .iter()
        .enumerate()
        .map(|(index, client)| client_burn(client, &format!("{PLACE}.clients[{index}]")))
        .collect()
}

fn client_burn(client: &Value, place: &str) -> Result<Value, UsageError> {
    let hostname = optional_text(client, "hostname");
    let mut totals = [0.0_f64; CLIENT_METRIC_KEYS.len()];
    for (index, provider) in field_array(client, "providers", place)?.iter().enumerate() {
        let at = format!("{place}.providers[{index}]");
        for (total, key) in totals.iter_mut().zip(CLIENT_METRIC_KEYS) {
            *total += field_number(provider, key, &at)?;
        }
    }
    let name = match hostname {
        Some(name) => name,
        None => field_string(client, "installId", place)?,
    };
    let metrics: Vec<Value> = CLIENT_METRIC_KEYS
        .iter()
        .zip(totals)
        .map(|(key, value)| json!({"key": key, "value": num(value)}))
        .collect();
    Ok(json!({"name": redact_quota_text(name, LABEL_MAX_LEN), "metrics": metrics}))
}

/// `limitsBody`: one limits refresh as the reply (without `cached`). A read that produced
/// nothing usable fails and is never cached.
///
/// # Errors
/// `usage_read_failed` or `usage_payload_invalid`.
pub(crate) fn limits_body(
    result: &Refresh,
    generated_at: &str,
) -> Result<Map<String, Value>, UsageError> {
    let Some(status) = result.status else {
        return Err(read_failed("chưa có kết quả đọc hạn mức."));
    };
    let message = result.message.as_deref();
    if status == Kind::Invalid {
        return Err(usage_failure(
            Code::PayloadInvalid,
            &format!(
                "Dữ liệu hạn mức không đúng định dạng: {}",
                message.unwrap_or("")
            ),
        ));
    }
    if status == Kind::Error && result.snapshots.is_empty() {
        return Err(read_failed(message.unwrap_or("lỗi không xác định.")));
    }
    let mut body = Map::new();
    body.insert("generatedAt".to_owned(), generated_at.into());
    body.insert("status".to_owned(), status.as_str().into());
    if status != Kind::Available {
        insert_some(&mut body, "message", message.map(Value::from));
    }
    body.insert(
        "snapshots".to_owned(),
        Value::Array(result.snapshots.clone()),
    );
    body.insert("capacity".to_owned(), Value::Array(result.capacity.clone()));
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::super::clock::iso_from_ms;
    use super::*;

    const T0: f64 = 1_790_914_741_315.0;

    fn history_payload() -> Value {
        json!({
            "generatedAt": T0,
            "sinceMs": T0 - 7.0 * 86_400_000.0,
            "entries": [{
                "recordedAt": T0 - 3_600_000.0,
                "provider": "openai-codex",
                "accountKey": "openai-codex:ke*",
                "accountId": "ke*",
                "limitId": "openai-codex:primary",
                "label": "7 days",
                "windowLabel": "7d",
                "usedFraction": 0.27,
                "status": "ok",
                "resetsAt": T0 + 440_235_685.0
            }]
        })
    }

    fn history(payload: &Value) -> Result<(String, Vec<Value>), UsageError> {
        parse_history_payload(&payload.to_string())
    }

    fn clients(value: &Value) -> Result<Vec<Value>, UsageError> {
        parse_clients_payload(&json!({"clients": value}).to_string())
    }

    fn refresh(status: Option<Kind>, message: Option<&str>, snapshots: usize) -> Refresh {
        Refresh {
            status,
            message: message.map(str::to_owned),
            snapshots: vec![json!({"provider": "p"}); snapshots],
            capacity: vec![],
        }
    }

    #[test]
    fn argv_should_be_the_literal_history_command() {
        assert_eq!(
            history_argv(7).join(" "),
            "usage --history --days 7 --json --redact"
        );
    }

    #[test]
    fn argv_should_be_the_literal_clients_command() {
        assert_eq!(
            clients_argv(30).join(" "),
            "usage clients --days 30 --json --redact"
        );
    }

    #[test]
    fn history_should_convert_times_to_iso_and_keep_the_optional_fields() {
        let (since, entries) = history(&history_payload()).unwrap();
        assert_eq!(since, iso_from_ms(1_790_914_741_315 - 7 * 86_400_000));
        assert_eq!(
            entries,
            [json!({
                "recordedAt": iso_from_ms(1_790_914_741_315 - 3_600_000),
                "provider": "openai-codex",
                "accountKey": "openai-codex:ke*",
                "accountId": "ke*",
                "limitId": "openai-codex:primary",
                "label": "7 days",
                "windowLabel": "7d",
                "usedFraction": 0.27,
                "status": "ok",
                "resetAt": iso_from_ms(1_790_914_741_315 + 440_235_685)
            })]
        );
    }

    #[test]
    fn history_should_skip_progress_lines() {
        let text = format!("Syncing...\n{}", history_payload());
        assert!(parse_history_payload(&text).is_ok());
    }

    #[test]
    fn history_should_reject_an_entry_missing_a_required_field() {
        let mut payload = history_payload();
        payload["entries"][0]
            .as_object_mut()
            .map(|entry| entry.remove("provider"));
        let error = history(&payload).unwrap_err();
        assert_eq!(error.code, Code::PayloadInvalid);
        assert_eq!(
            error.message,
            "Dữ liệu sử dụng token không đúng định dạng tại usage history.entries[0].provider: thiếu hoặc không phải chuỗi"
        );
    }

    #[test]
    fn history_should_leave_out_the_usage_fraction_of_a_balance_only_row() {
        let mut payload = history_payload();
        payload["entries"][0]["usedFraction"] = Value::Null;
        let (_, entries) = history(&payload).unwrap();
        assert!(entries[0].get("usedFraction").is_none());
    }

    #[test]
    fn history_should_reject_a_usage_fraction_that_is_not_a_number() {
        let mut payload = history_payload();
        payload["entries"][0]["usedFraction"] = json!("x");
        assert!(
            history(&payload)
                .unwrap_err()
                .message
                .ends_with("entries[0].usedFraction: thiếu hoặc không phải số hữu hạn")
        );
    }

    #[test]
    fn history_should_report_output_that_is_not_json() {
        let error = parse_history_payload("not json").unwrap_err();
        assert_eq!(
            error.message,
            "Dữ liệu sử dụng token không đúng định dạng tại usage history: không phải JSON (no JSON object line in output)"
        );
    }

    #[test]
    fn clients_should_name_a_client_by_hostname_and_sum_its_providers() {
        let provider = |requests: u32| json!({"requests": requests, "inputTokens": 40, "outputTokens": 20, "cacheReadTokens": 0, "cacheWriteTokens": 0, "costUsd": 0.25});
        let out = clients(&json!([{"installId": "i", "hostname": "fake-host", "providers": [provider(2), provider(3)]}])).unwrap();
        assert_eq!(
            out,
            [json!({"name": "fake-host", "metrics": [
                {"key": "requests", "value": 5},
                {"key": "inputTokens", "value": 80},
                {"key": "outputTokens", "value": 40},
                {"key": "cacheReadTokens", "value": 0},
                {"key": "cacheWriteTokens", "value": 0},
                {"key": "costUsd", "value": 0.5},
            ]})]
        );
    }

    #[test]
    fn clients_should_fall_back_to_the_install_id() {
        let out = clients(&json!([{"installId": "abc", "providers": []}])).unwrap();
        assert_eq!(out[0]["name"], "abc");
    }

    #[test]
    fn clients_should_reject_a_provider_missing_a_metric() {
        let error =
            clients(&json!([{"hostname": "h", "providers": [{"requests": 1}]}])).unwrap_err();
        assert!(
            error.message.ends_with("usage clients.clients[0].providers[0].inputTokens: thiếu hoặc không phải số hữu hạn"),
            "{}",
            error.message
        );
    }

    #[test]
    fn limits_should_fail_when_no_read_has_run() {
        let error = limits_body(&refresh(None, None, 0), "t").unwrap_err();
        assert_eq!(
            error.message,
            "Không đọc được dữ liệu sử dụng token: chưa có kết quả đọc hạn mức."
        );
    }

    #[test]
    fn limits_should_fail_as_invalid_for_a_payload_of_the_wrong_shape() {
        let error = limits_body(&refresh(Some(Kind::Invalid), Some("bad"), 1), "t").unwrap_err();
        assert_eq!(error.code, Code::PayloadInvalid);
        assert_eq!(error.message, "Dữ liệu hạn mức không đúng định dạng: bad");
    }

    #[test]
    fn limits_should_fail_as_a_read_failure_for_an_error_with_nothing_to_show() {
        let error = limits_body(&refresh(Some(Kind::Error), Some("boom"), 0), "t").unwrap_err();
        assert_eq!(error.code, Code::ReadFailed);
        assert!(error.message.ends_with(": boom"));
    }

    #[test]
    fn limits_should_return_stale_snapshots_with_the_error_message() {
        let body = limits_body(&refresh(Some(Kind::Error), Some("boom"), 1), "t").unwrap();
        assert_eq!(body["message"], "boom");
    }

    #[test]
    fn limits_should_leave_out_the_message_of_an_available_read() {
        let body = limits_body(&refresh(Some(Kind::Available), Some("Reported"), 1), "t").unwrap();
        assert!(body.get("message").is_none());
    }

    #[test]
    fn limits_should_carry_the_read_time_and_status() {
        let body = limits_body(
            &refresh(Some(Kind::Available), None, 1),
            "2026-01-01T00:00:00.000Z",
        )
        .unwrap();
        assert_eq!(
            (body["generatedAt"].clone(), body["status"].clone()),
            (json!("2026-01-01T00:00:00.000Z"), json!("available"))
        );
    }
}
