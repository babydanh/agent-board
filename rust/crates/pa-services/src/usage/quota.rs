//! `omp usage --json --redact`: the payload parser and the quota state of
//! `quotaService.ts` (`OmpQuotaService`). Quota is read on demand and never
//! guessed at: a failed read keeps the last good snapshots marked `stale`.
//! The process itself is run by the reader, so no lock is held while it runs.

use std::sync::LazyLock;

use regex::Regex;
use serde::de::{Deserialize, Deserializer, IgnoredAny, MapAccess, Visitor};
use serde_json::{Map, Value};

use super::clock::{iso_from_epoch_ms, iso_from_ms, now_ms};
use super::fields::{array_field, field, json_from_omp_output, num, number_field, string_field};
use super::redact::{LABEL_MAX_LEN, MESSAGE_MAX_LEN, redact_quota_text};
use super::runner::RunResult;

/// The literal argv of a limits read.
pub(crate) const USAGE_ARGV: [&str; 3] = ["usage", "--json", "--redact"];
/// Minimum ms between two real refreshes (`COMPANY_USAGE_LIMITS_MIN_INTERVAL_MS`).
pub(crate) const MIN_REFRESH_MS: i64 = 60_000;
/// Per-attempt deadline (`COMPANY_QUOTA_TIMEOUT_MS`).
pub(crate) const TIMEOUT_MS: u64 = 20_000;

const NOTE_NO_USAGE_ENDPOINT: &str = "Nhà cung cấp này không công bố điểm đo hạn mức.";
const NOTE_DISABLED_CREDENTIAL: &str = "Thông tin đăng nhập đã bị tắt.";

/// `QuotaOutcomeKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Available,
    Unsupported,
    Unauthenticated,
    /// The command failed or printed nothing usable.
    Error,
    /// The payload was not the documented shape.
    Invalid,
}

impl Kind {
    /// The wire name.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::Unsupported => "unsupported",
            Self::Unauthenticated => "unauthenticated",
            Self::Error => "error",
            Self::Invalid => "invalid",
        }
    }
}

/// What one limits payload said, already parsed.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Outcome {
    pub(crate) kind: Kind,
    pub(crate) snapshots: Vec<Value>,
    pub(crate) capacity: Vec<Value>,
    /// Redacted diagnostic, safe to log and to show.
    pub(crate) message: String,
}

/// The state a caller renders: how the attempt in force ended, and what is known.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Refresh {
    pub(crate) status: Option<Kind>,
    pub(crate) message: Option<String>,
    pub(crate) snapshots: Vec<Value>,
    pub(crate) capacity: Vec<Value>,
}

/// `/no credentials|not (?:logged in|authenticated)|unauthorized/i`.
#[expect(
    clippy::expect_used,
    reason = "the pattern is a literal checked by the tests"
)]
static UNAUTHENTICATED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i-u:no credentials|not (?:logged in|authenticated)|unauthorized)")
        .expect("unauthenticated pattern is valid")
});

/// `/without a usage endpoint|no usage data/i`.
#[expect(
    clippy::expect_used,
    reason = "the pattern is a literal checked by the tests"
)]
static UNSUPPORTED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i-u:without a usage endpoint|no usage data)")
        .expect("unsupported pattern is valid")
});

fn redact(text: &str) -> String {
    redact_quota_text(text, MESSAGE_MAX_LEN)
}

fn bare(kind: Kind, message: String) -> Outcome {
    Outcome {
        kind,
        snapshots: Vec::new(),
        capacity: Vec::new(),
        message,
    }
}

/// `parseOmpUsagePayload`: one attempt as an outcome. Exit 0 with a payload of the wrong shape is
/// `Invalid`; a failed command with no JSON is `Error`. The payload's own
/// `accountsWithoutUsage` and `disabledCredentials` lists become typed snapshots, never dropped.
pub(crate) fn parse_omp_usage_payload(
    stdout: &str,
    stderr: &str,
    exit_code: Option<i64>,
) -> Outcome {
    if stdout.trim().is_empty() {
        return from_empty_output(stderr, exit_code);
    }
    match json_from_omp_output(stdout) {
        Ok(payload) => from_payload(&payload, stdout),
        Err(_) if exit_code != Some(0) => bare(
            Kind::Error,
            redact(&format!(
                "Quota command exited with code {} and printed no JSON: {}",
                exit_code.map_or_else(|| "null".to_owned(), |code| code.to_string()),
                stderr.trim()
            )),
        ),
        Err(error) => bare(
            Kind::Invalid,
            redact(&format!("Quota payload is not JSON: {error}")),
        ),
    }
}

fn from_empty_output(stderr: &str, exit_code: Option<i64>) -> Outcome {
    let message = stderr.trim();
    let failed = exit_code != Some(0);
    if failed && UNAUTHENTICATED.is_match(message) {
        return bare(Kind::Unauthenticated, redact(message));
    }
    if failed && UNSUPPORTED.is_match(message) {
        return bare(Kind::Unsupported, redact(message));
    }
    let shown = if message.is_empty() {
        "Quota command produced no output."
    } else {
        message
    };
    bare(Kind::Error, redact(shown))
}

fn from_payload(payload: &Value, stdout: &str) -> Outcome {
    if !field(payload, "reports").is_array() {
        return bare(
            Kind::Invalid,
            "Quota payload has no reports list.".to_owned(),
        );
    }
    let Some(capacity) = capacity_rows(payload, stdout) else {
        return bare(
            Kind::Invalid,
            "Quota payload capacity is not the documented shape.".to_owned(),
        );
    };
    let reports = array_field(payload, "reports");
    let without_usage = array_field(payload, "accountsWithoutUsage");
    let disabled = array_field(payload, "disabledCredentials");
    let fallback = iso_from_epoch_ms(number_field(payload, "generatedAt"))
        .unwrap_or_else(|| iso_from_ms(now_ms()));
    let typed = |entries: &[Value], status: Kind, note: &str| -> Vec<Value> {
        entries
            .iter()
            .map(|entry| typed_snapshot(entry, status, note, &fallback))
            .collect()
    };
    let mut snapshots: Vec<Value> = reports
        .iter()
        .map(|report| report_snapshot(report, &fallback))
        .collect();
    snapshots.extend(typed(
        without_usage,
        Kind::Unsupported,
        NOTE_NO_USAGE_ENDPOINT,
    ));
    snapshots.extend(typed(
        disabled,
        Kind::Unauthenticated,
        NOTE_DISABLED_CREDENTIAL,
    ));
    let (kind, message) = if !reports.is_empty() {
        (
            Kind::Available,
            format!("Reported quota for {} account report(s).", reports.len()),
        )
    } else if !without_usage.is_empty() {
        (
            Kind::Unsupported,
            "Stored credentials belong to providers without a usage endpoint.".to_owned(),
        )
    } else if !disabled.is_empty() {
        (
            Kind::Unauthenticated,
            "Every stored credential for a usage-reporting provider is disabled.".to_owned(),
        )
    } else {
        (
            Kind::Unauthenticated,
            "No credentials found for any usage-reporting provider.".to_owned(),
        )
    };
    Outcome {
        kind,
        snapshots,
        capacity,
        message,
    }
}

fn report_snapshot(report: &Value, fallback: &str) -> Value {
    let provider = Some(string_field(report, "provider")).filter(|name| !name.is_empty());
    let mut snapshot = account_fields(field(report, "metadata"));
    snapshot.insert("provider".to_owned(), provider.unwrap_or("unknown").into());
    snapshot.insert(
        "windows".to_owned(),
        Value::Array(
            array_field(report, "limits")
                .iter()
                .map(window_from_limit)
                .collect(),
        ),
    );
    let fetched_at = iso_from_epoch_ms(number_field(report, "fetchedAt"));
    snapshot.insert(
        "fetchedAt".to_owned(),
        fetched_at.unwrap_or_else(|| fallback.to_owned()).into(),
    );
    snapshot.insert("status".to_owned(), Kind::Available.as_str().into());
    Value::Object(snapshot)
}

/// A provider the payload names without quota windows: a typed state, never a window.
fn typed_snapshot(entry: &Value, status: Kind, note: &str, fallback: &str) -> Value {
    let provider = Some(string_field(entry, "provider")).filter(|name| !name.is_empty());
    let mut snapshot = account_fields(entry);
    snapshot.insert("provider".to_owned(), provider.unwrap_or("unknown").into());
    snapshot.insert("note".to_owned(), note.into());
    snapshot.insert("windows".to_owned(), Value::Array(Vec::new()));
    snapshot.insert("fetchedAt".to_owned(), fallback.into());
    snapshot.insert("status".to_owned(), status.as_str().into());
    Value::Object(snapshot)
}

/// Account identity from an OMP `metadata` or typed entry, already masked by `--redact`.
fn account_fields(source: &Value) -> Map<String, Value> {
    let account_id = string_field(source, "accountId");
    let email = string_field(source, "email");
    let label = if email.is_empty() { account_id } else { email };
    let mut out = Map::new();
    if !account_id.is_empty() {
        out.insert(
            "accountId".to_owned(),
            redact_quota_text(account_id, LABEL_MAX_LEN).into(),
        );
    }
    if !label.is_empty() {
        out.insert(
            "accountLabel".to_owned(),
            redact_quota_text(label, LABEL_MAX_LEN).into(),
        );
    }
    out
}

fn first_text(candidates: [&str; 3]) -> &str {
    candidates
        .into_iter()
        .find(|text| !text.is_empty())
        .unwrap_or("")
}

fn window_from_limit(limit: &Value) -> Value {
    let scope = field(limit, "scope");
    let window = field(limit, "window");
    let amount = field(limit, "amount");
    let id = first_text([
        string_field(limit, "id"),
        string_field(scope, "windowId"),
        "window",
    ]);
    let window_label = string_field(window, "label");
    let tier = string_field(scope, "tier");
    let status = string_field(limit, "status");
    let mut out = Map::new();
    out.insert("id".to_owned(), id.into());
    out.insert(
        "label".to_owned(),
        first_text([string_field(limit, "label"), window_label, id]).into(),
    );
    let mut put = |key: &str, value: Option<Value>| {
        if let Some(value) = value {
            out.insert(key.to_owned(), value);
        }
    };
    put(
        "windowLabel",
        Some(window_label)
            .filter(|text| !text.is_empty())
            .map(Value::from),
    );
    put("durationMs", number_field(window, "durationMs").map(num));
    put("shared", field(scope, "shared").as_bool().map(Value::from));
    put(
        "tier",
        Some(tier).filter(|text| !text.is_empty()).map(Value::from),
    );
    put("used", number_field(amount, "used").map(num));
    put("limit", number_field(amount, "limit").map(num));
    put("remaining", number_field(amount, "remaining").map(num));
    put(
        "usedFraction",
        number_field(amount, "usedFraction").map(num),
    );
    put(
        "resetAt",
        iso_from_epoch_ms(number_field(window, "resetsAt")).map(Value::from),
    );
    // The provider's own unit (credits, percent, tokens), never converted to one it did not report.
    let unit = first_text([string_field(amount, "unit"), "unknown", ""]);
    put("reportedUnit", Some(unit.into()));
    put(
        "status",
        Some(status)
            .filter(|text| !text.is_empty())
            .map(Value::from),
    );
    Value::Object(out)
}

/// Capacity rows across providers, in the order the provider keys were printed. An absent
/// `capacity` is an empty list; a present one that is not the documented shape is `None`, which
/// the caller reports as `Invalid`.
fn capacity_rows(payload: &Value, stdout: &str) -> Option<Vec<Value>> {
    let Some(capacity) = payload.get("capacity") else {
        return Some(Vec::new());
    };
    let table = capacity.as_object()?;
    let mut rows = Vec::new();
    for provider in capacity_key_order(stdout, table.len()) {
        let list = table.get(&provider)?.as_array()?;
        for row in list {
            rows.push(capacity_row(&provider, row)?);
        }
    }
    Some(rows)
}

fn capacity_row(provider: &str, row: &Value) -> Option<Value> {
    let window = string_field(row, "window");
    let counts =
        ["accounts", "usedAccounts", "remainingAccounts"].map(|key| number_field(row, key));
    let duration_ms = number_field(row, "durationMs");
    let (Some(duration_ms), [Some(accounts), Some(used), Some(remaining)]) = (duration_ms, counts)
    else {
        return None;
    };
    if window.is_empty() {
        return None;
    }
    let mut out = Map::new();
    out.insert("provider".to_owned(), provider.into());
    out.insert("window".to_owned(), window.into());
    out.insert("durationMs".to_owned(), num(duration_ms));
    if !string_field(row, "meter").is_empty() {
        out.insert("meter".to_owned(), string_field(row, "meter").into());
    }
    out.insert("accounts".to_owned(), num(accounts));
    out.insert("usedAccounts".to_owned(), num(used));
    out.insert("remainingAccounts".to_owned(), num(remaining));
    Some(Value::Object(out))
}

/// The keys of the `capacity` object in the order the text lists them, each once (`serde_json`'s
/// map is sorted; JS `Object.entries` keeps the insertion order). Falls back to nothing when the
/// text cannot be walked, which cannot happen for text that already parsed.
fn capacity_key_order(stdout: &str, expected: usize) -> Vec<String> {
    let Some(start) = stdout.find('{') else {
        return Vec::new();
    };
    let mut deserializer = serde_json::Deserializer::from_str(&stdout[start..]);
    match TopLevel::deserialize(&mut deserializer) {
        Ok(TopLevel(keys)) if keys.len() == expected => keys,
        _ => Vec::new(),
    }
}

/// The top-level object of the payload, reduced to the key order of its `capacity` object.
struct TopLevel(Vec<String>);

impl<'de> Deserialize<'de> for TopLevel {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Top;
        impl<'de> Visitor<'de> for Top {
            type Value = TopLevel;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a JSON object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<TopLevel, A::Error> {
                let mut keys = Vec::new();
                while let Some(key) = map.next_key::<String>()? {
                    if key == "capacity" {
                        keys = map.next_value::<KeyOrder>()?.0;
                    } else {
                        map.next_value::<IgnoredAny>()?;
                    }
                }
                Ok(TopLevel(keys))
            }
        }
        deserializer.deserialize_map(Top)
    }
}

/// An object's distinct keys in first-seen order; any other value has none.
struct KeyOrder(Vec<String>);

impl<'de> Deserialize<'de> for KeyOrder {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Keys;
        impl<'de> Visitor<'de> for Keys {
            type Value = KeyOrder;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("any JSON value")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<KeyOrder, A::Error> {
                let mut keys: Vec<String> = Vec::new();
                while let Some(key) = map.next_key::<String>()? {
                    map.next_value::<IgnoredAny>()?;
                    if !keys.contains(&key) {
                        keys.push(key);
                    }
                }
                Ok(KeyOrder(keys))
            }
        }
        deserializer.deserialize_any(Keys)
    }
}

/// The outcome of a finished run: a timeout is an error, anything else is parsed.
pub(crate) fn outcome_of_run(result: &RunResult, timeout_ms: u64) -> Outcome {
    if result.timed_out {
        return bare(
            Kind::Error,
            format!("Quota command timed out after {timeout_ms}ms."),
        );
    }
    parse_omp_usage_payload(&result.stdout, &result.stderr, result.exit_code)
}

/// `OmpQuotaService`'s memory between refreshes.
#[derive(Debug, Default)]
pub(crate) struct QuotaState {
    /// Latest snapshot per account, keyed so one account never overwrites another.
    snapshots: Vec<(String, Value)>,
    capacity: Vec<Value>,
    last_attempt_at: Option<i64>,
    /// How the attempt in force ended; `None` until one has run.
    last: Option<(Kind, String)>,
}

impl QuotaState {
    /// Whether a refresh may spawn a process at `now`.
    pub(crate) fn should_run(&self, now: i64) -> bool {
        self.last_attempt_at
            .is_none_or(|at| now >= at + MIN_REFRESH_MS)
    }

    /// Consumes the cooldown: a failed launch must not become one process per request.
    pub(crate) fn begin_attempt(&mut self, started_at: i64) {
        self.last_attempt_at = Some(started_at);
    }

    /// Stores what an attempt said.
    pub(crate) fn apply(&mut self, outcome: &Outcome) {
        self.last = Some((outcome.kind, outcome.message.clone()));
        if matches!(outcome.kind, Kind::Error | Kind::Invalid) {
            // Nothing new was learned: the previous numbers stay, relabelled stale.
            self.mark_all("stale");
            return;
        }
        if outcome.kind == Kind::Available {
            // A full report is authoritative for every account it names.
            self.snapshots.clear();
        }
        for (position, snapshot) in outcome.snapshots.iter().enumerate() {
            self.upsert(snapshot_key(snapshot, position), snapshot.clone());
        }
        if outcome.kind != Kind::Available && outcome.snapshots.is_empty() {
            self.mark_all(outcome.kind.as_str());
        }
        self.capacity.clone_from(&outcome.capacity);
    }

    fn upsert(&mut self, key: String, snapshot: Value) {
        match self.snapshots.iter_mut().find(|(known, _)| *known == key) {
            Some(slot) => slot.1 = snapshot,
            None => self.snapshots.push((key, snapshot)),
        }
    }

    fn mark_all(&mut self, status: &str) {
        for (_, snapshot) in &mut self.snapshots {
            if snapshot["status"] != status {
                snapshot["status"] = status.into();
            }
        }
    }

    /// The state to render.
    pub(crate) fn result(&self) -> Refresh {
        Refresh {
            status: self.last.as_ref().map(|(kind, _)| *kind),
            message: self.last.as_ref().map(|(_, message)| message.clone()),
            snapshots: self
                .snapshots
                .iter()
                .map(|(_, snapshot)| snapshot.clone())
                .collect(),
            capacity: self.capacity.clone(),
        }
    }
}

/// Keyed by account id. A snapshot with no account id keys by its position in the payload:
/// stable for one payload, not across payloads.
fn snapshot_key(snapshot: &Value, position: usize) -> String {
    let provider = string_field(snapshot, "provider");
    match field(snapshot, "accountId").as_str() {
        Some(account) => format!("{provider}\0{account}"),
        None => format!("{provider}\0#{position}"),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const T0: f64 = 1_790_914_741_315.0;

    fn usage_payload() -> Value {
        json!({
            "generatedAt": T0,
            "reports": [{
                "provider": "openai-codex",
                "fetchedAt": T0 - 56_814.0,
                "limits": [{
                    "id": "openai-codex:primary",
                    "label": "7 days",
                    "window": {"id": "7d", "label": "7 days", "durationMs": 604_800_000, "resetsAt": T0 + 440_235_685.0},
                    "amount": {"used": 27, "limit": 100, "remaining": 73, "usedFraction": 0.27, "unit": "percent"},
                    "status": "ok"
                }],
                "metadata": {"planType": "plus", "email": "fa*", "accountId": "ke*"}
            }],
            "accountsWithoutUsage": [],
            "disabledCredentials": [],
            "capacity": {}
        })
    }

    fn parse(payload: &Value) -> Outcome {
        parse_omp_usage_payload(&payload.to_string(), "", Some(0))
    }

    fn available(account: &str) -> Outcome {
        Outcome {
            kind: Kind::Available,
            snapshots: vec![
                json!({"provider": "p", "accountId": account, "windows": [], "status": "available"}),
            ],
            capacity: vec![json!({"provider": "p"})],
            message: String::new(),
        }
    }

    fn failed(kind: Kind) -> Outcome {
        Outcome {
            kind,
            snapshots: vec![],
            capacity: vec![],
            message: "boom".to_owned(),
        }
    }

    #[test]
    fn parse_should_map_a_report_onto_an_available_snapshot() {
        let outcome = parse(&usage_payload());
        assert_eq!(outcome.kind, Kind::Available);
        assert_eq!(outcome.message, "Reported quota for 1 account report(s).");
        assert_eq!(
            outcome.snapshots,
            [json!({
                "provider": "openai-codex",
                "accountId": "ke*",
                "accountLabel": "fa*",
                "windows": [{
                    "id": "openai-codex:primary",
                    "label": "7 days",
                    "windowLabel": "7 days",
                    "durationMs": 604_800_000,
                    "used": 27,
                    "limit": 100,
                    "remaining": 73,
                    "usedFraction": 0.27,
                    "resetAt": iso_from_ms(1_790_914_741_315 + 440_235_685),
                    "reportedUnit": "percent",
                    "status": "ok"
                }],
                "fetchedAt": iso_from_ms(1_790_914_741_315 - 56_814),
                "status": "available"
            })]
        );
    }

    #[test]
    fn parse_should_skip_progress_lines_before_the_json() {
        let stdout = format!("Syncing session files...\n{}", usage_payload());
        assert_eq!(
            parse_omp_usage_payload(&stdout, "", Some(0)).kind,
            Kind::Available
        );
    }

    #[test]
    fn parse_should_keep_the_provider_unit_and_default_an_absent_one() {
        let mut payload = usage_payload();
        payload["reports"][0]["limits"][0]["amount"] = json!({"used": 3});
        let outcome = parse(&payload);
        assert_eq!(
            outcome.snapshots[0]["windows"][0]["reportedUnit"],
            "unknown"
        );
    }

    #[test]
    fn parse_should_read_capacity_rows_in_the_order_the_provider_keys_came() {
        let text = r#"{"reports":[],"capacity":{"zeta":[{"window":"5h","durationMs":1,"accounts":2,"usedAccounts":1,"remainingAccounts":1,"meter":"m"}],"alpha":[{"window":"7d","durationMs":2,"accounts":1,"usedAccounts":0,"remainingAccounts":1}]}}"#;
        let outcome = parse_omp_usage_payload(text, "", Some(0));
        assert_eq!(
            outcome.capacity,
            [
                json!({"provider": "zeta", "window": "5h", "durationMs": 1, "meter": "m", "accounts": 2, "usedAccounts": 1, "remainingAccounts": 1}),
                json!({"provider": "alpha", "window": "7d", "durationMs": 2, "accounts": 1, "usedAccounts": 0, "remainingAccounts": 1}),
            ]
        );
    }

    #[test]
    fn parse_should_treat_a_malformed_capacity_as_invalid() {
        let mut payload = usage_payload();
        payload["capacity"] = json!({"p": [{"window": "5h"}]});
        let outcome = parse(&payload);
        assert_eq!(outcome.kind, Kind::Invalid);
        assert_eq!(
            outcome.message,
            "Quota payload capacity is not the documented shape."
        );
    }

    #[test]
    fn parse_should_treat_a_null_capacity_as_invalid() {
        let mut payload = usage_payload();
        payload["capacity"] = Value::Null;
        assert_eq!(parse(&payload).kind, Kind::Invalid);
    }

    #[test]
    fn parse_should_treat_exit_zero_output_that_is_not_json_as_invalid() {
        let outcome = parse_omp_usage_payload("hello", "", Some(0));
        assert_eq!(outcome.kind, Kind::Invalid);
        assert!(
            outcome.message.starts_with("Quota payload is not JSON: "),
            "{}",
            outcome.message
        );
    }

    #[test]
    fn parse_should_treat_a_payload_without_reports_as_invalid() {
        let outcome = parse(&json!({"capacity": {}}));
        assert_eq!(outcome.message, "Quota payload has no reports list.");
    }

    #[test]
    fn parse_should_treat_a_failed_command_that_printed_no_json_as_an_error() {
        let outcome = parse_omp_usage_payload("oops", " boom \n", Some(2));
        assert_eq!(outcome.kind, Kind::Error);
        assert_eq!(
            outcome.message,
            "Quota command exited with code 2 and printed no JSON: boom"
        );
    }

    #[test]
    fn parse_should_read_a_missing_credential_message_as_unauthenticated() {
        let outcome = parse_omp_usage_payload("", "Error: No credentials found", Some(1));
        assert_eq!(outcome.kind, Kind::Unauthenticated);
    }

    #[test]
    fn parse_should_read_a_provider_without_an_endpoint_as_unsupported() {
        let outcome = parse_omp_usage_payload("", "provider without a usage endpoint", Some(1));
        assert_eq!(outcome.kind, Kind::Unsupported);
    }

    #[test]
    fn parse_should_report_no_output_as_an_error() {
        let outcome = parse_omp_usage_payload("  ", "", Some(0));
        assert_eq!(outcome.kind, Kind::Error);
        assert_eq!(outcome.message, "Quota command produced no output.");
    }

    #[test]
    fn parse_should_type_an_account_without_a_usage_endpoint_as_unsupported() {
        let mut payload = usage_payload();
        payload["reports"] = json!([]);
        payload["accountsWithoutUsage"] = json!([{"provider": "kimi", "email": "a*"}]);
        let outcome = parse(&payload);
        assert_eq!(outcome.kind, Kind::Unsupported);
        assert_eq!(outcome.snapshots[0]["note"], NOTE_NO_USAGE_ENDPOINT);
        assert_eq!(outcome.snapshots[0]["status"], "unsupported");
        assert_eq!(outcome.snapshots[0]["accountLabel"], "a*");
    }

    #[test]
    fn parse_should_type_a_disabled_credential_as_unauthenticated() {
        let mut payload = usage_payload();
        payload["reports"] = json!([]);
        payload["disabledCredentials"] = json!([{"provider": "kimi", "accountId": "x*"}]);
        let outcome = parse(&payload);
        assert_eq!(outcome.kind, Kind::Unauthenticated);
        assert_eq!(outcome.snapshots[0]["note"], NOTE_DISABLED_CREDENTIAL);
    }

    #[test]
    fn parse_should_report_nothing_authenticated_when_the_payload_names_no_provider() {
        let mut payload = usage_payload();
        payload["reports"] = json!([]);
        let outcome = parse(&payload);
        assert_eq!(outcome.kind, Kind::Unauthenticated);
        assert_eq!(
            outcome.message,
            "No credentials found for any usage-reporting provider."
        );
    }

    #[test]
    fn run_outcome_should_be_a_timeout_error_when_the_process_was_killed() {
        let result = RunResult {
            stdout: String::new(),
            stderr: String::new(),
            exit_code: None,
            timed_out: true,
        };
        let outcome = outcome_of_run(&result, 20_000);
        assert_eq!(outcome.kind, Kind::Error);
        assert_eq!(outcome.message, "Quota command timed out after 20000ms.");
    }

    #[test]
    fn state_should_run_the_first_refresh() {
        assert!(QuotaState::default().should_run(0));
    }

    #[test]
    fn state_should_hold_the_cooldown_after_an_attempt() {
        let mut state = QuotaState::default();
        state.begin_attempt(1_000);
        assert!(!state.should_run(1_000 + MIN_REFRESH_MS - 1));
    }

    #[test]
    fn state_should_allow_a_refresh_after_the_cooldown() {
        let mut state = QuotaState::default();
        state.begin_attempt(1_000);
        assert!(state.should_run(1_000 + MIN_REFRESH_MS));
    }

    #[test]
    fn state_should_have_no_status_before_an_attempt() {
        assert_eq!(QuotaState::default().result().status, None);
    }

    #[test]
    fn state_should_keep_the_last_numbers_stale_after_a_failure() {
        let mut state = QuotaState::default();
        state.apply(&available("a"));
        state.apply(&failed(Kind::Error));
        let result = state.result();
        assert_eq!(result.status, Some(Kind::Error));
        assert_eq!(result.snapshots[0]["status"], "stale");
        assert_eq!(result.capacity.len(), 1);
    }

    #[test]
    fn state_should_keep_two_accounts_of_one_provider_as_two_rows() {
        let mut state = QuotaState::default();
        let mut both = available("a");
        both.snapshots
            .push(json!({"provider": "p", "accountId": "b", "windows": [], "status": "available"}));
        state.apply(&both);
        assert_eq!(state.result().snapshots.len(), 2);
    }

    #[test]
    fn state_should_drop_an_account_a_full_report_no_longer_names() {
        let mut state = QuotaState::default();
        state.apply(&available("a"));
        state.apply(&available("b"));
        let ids: Vec<Value> = state
            .result()
            .snapshots
            .iter()
            .map(|s| s["accountId"].clone())
            .collect();
        assert_eq!(ids, [json!("b")]);
    }

    #[test]
    fn state_should_mark_kept_rows_with_a_typed_state_when_the_payload_names_none() {
        let mut state = QuotaState::default();
        state.apply(&available("a"));
        state.apply(&failed(Kind::Unauthenticated));
        assert_eq!(state.result().snapshots[0]["status"], "unauthenticated");
    }
}
