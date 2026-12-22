//! Validation of what the extension sends, ported from ompBridge.ts: the peer is a process, not
//! an authority, so every field is checked and one bad field refuses the whole answer. Each
//! parser returns the JSON text of the object Node builds, keys in Node's order.

use std::collections::HashMap;
use std::ops::Range;

use serde_json::value::RawValue;
use serde_json::{Map, Value};

use super::json::{Obj, array, integer, string_array};
use super::{
    MAX_ASK_OPTIONS, MAX_ASK_QUESTIONS, MAX_ASK_TEXT, MAX_CATALOG_MODELS, MAX_INFO_ITEMS,
    MAX_INFO_PATH, MAX_INFO_TEXT,
};

/// JavaScript's string length: UTF-16 code units.
pub(crate) fn js_len(value: &str) -> usize {
    value.encode_utf16().count()
}

/// A non-empty string, the only shape accepted for ids and nonces.
pub(crate) fn non_empty(value: Option<&Value>) -> Option<&str> {
    value
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
}

/// A non-empty string of at most limit UTF-16 units.
fn bounded(value: Option<&Value>, limit: usize) -> Option<&str> {
    non_empty(value).filter(|text| js_len(text) <= limit)
}

/// A field that refuses the whole answer.
struct Refused;

/// Absent, or a bounded text.
fn optional_bounded(value: Option<&Value>, limit: usize) -> Result<Option<&str>, Refused> {
    match value {
        None => Ok(None),
        Some(_) => bounded(value, limit).map(Some).ok_or(Refused),
    }
}

/// A string array, or None when absent or malformed.
fn string_items(value: Option<&Value>) -> Option<Vec<String>> {
    value?
        .as_array()?
        .iter()
        .map(|item| item.as_str().map(str::to_owned))
        .collect()
}

/// Numeric equality as JavaScript's strict equality sees it (7 and 7.0 are equal).
pub(crate) fn same_number(value: Option<&Value>, expected: u64) -> bool {
    value.and_then(Value::as_f64).is_some_and(|number| {
        #[expect(
            clippy::cast_precision_loss,
            reason = "JavaScript compares numbers as f64"
        )]
        let expected = expected as f64;
        (number - expected).abs() < f64::EPSILON
    })
}

/// The model rows of a catalog answer, or None.
pub(crate) fn model_catalog(value: Option<&Value>) -> Option<String> {
    let models = value?.as_object()?.get("models")?.as_array()?;
    if models.len() > MAX_CATALOG_MODELS {
        return None;
    }
    let rows: Option<Vec<String>> = models.iter().map(model_row).collect();
    Some(array(&rows?))
}

fn model_row(row: &Value) -> Option<String> {
    let row = row.as_object()?;
    let id = non_empty(row.get("id"))?;
    let provider = non_empty(row.get("provider"))?;
    let model = non_empty(row.get("model"))?;
    let input = string_items(row.get("input"))?;
    let configured = row.get("configured")?.as_bool()?;
    let thinking = match row.get("thinkingLevels") {
        None => None,
        levels => Some(string_items(levels)?),
    };
    let mut obj = Obj::new()
        .str("id", id)
        .str("provider", provider)
        .str("model", model)
        .raw("input", &string_array(&input));
    if let Some(levels) = thinking {
        obj = obj.raw("thinkingLevels", &string_array(&levels));
    }
    Some(obj.bool("configured", configured).end())
}

/// A describe answer, or None.
pub(crate) fn session_description(value: Option<&Value>) -> Option<String> {
    let info = value?.as_object()?;
    let cwd = bounded(info.get("cwd"), MAX_INFO_PATH)?;
    let model = optional_bounded(info.get("model"), MAX_INFO_TEXT).ok()?;
    let thinking = optional_bounded(info.get("thinking"), MAX_INFO_TEXT).ok()?;
    let session_file = optional_bounded(info.get("sessionFile"), MAX_INFO_PATH).ok()?;
    let tools = session_items(info.get("tools"), tool_entry)?;
    let skills = session_items(info.get("skills"), skill_entry)?;
    Some(
        Obj::new()
            .str("cwd", cwd)
            .opt_str("model", model)
            .opt_str("thinking", thinking)
            .opt_str("sessionFile", session_file)
            .raw("tools", &tools)
            .raw("skills", &skills)
            .end(),
    )
}

fn session_items(
    value: Option<&Value>,
    entry: fn(&Map<String, Value>) -> Option<String>,
) -> Option<String> {
    let entries = value?.as_array()?;
    if entries.len() > MAX_INFO_ITEMS {
        return None;
    }
    let items: Option<Vec<String>> = entries.iter().map(|e| entry(e.as_object()?)).collect();
    Some(array(&items?))
}

fn tool_entry(entry: &Map<String, Value>) -> Option<String> {
    let name = bounded(entry.get("name"), MAX_INFO_TEXT)?;
    let source = entry
        .get("source")?
        .as_str()
        .filter(|source| ["builtin", "extension", "mcp", "sdk", "other"].contains(source))?;
    let active = entry.get("active")?.as_bool()?;
    let mcp_server = optional_bounded(entry.get("mcpServer"), MAX_INFO_TEXT).ok()?;
    Some(
        Obj::new()
            .str("name", name)
            .str("source", source)
            .opt_str("mcpServer", mcp_server)
            .bool("active", active)
            .end(),
    )
}

fn skill_entry(entry: &Map<String, Value>) -> Option<String> {
    let name = bounded(entry.get("name"), MAX_INFO_TEXT)?;
    let description = optional_bounded(entry.get("description"), MAX_INFO_TEXT).ok()?;
    Some(
        Obj::new()
            .str("name", name)
            .opt_str("description", description)
            .end(),
    )
}

/// The questions of a native ask call, or None.
pub(crate) fn ask_questions(value: Option<&Value>) -> Option<String> {
    let entries = value?.as_array()?;
    if entries.is_empty() || entries.len() > MAX_ASK_QUESTIONS {
        return None;
    }
    let items: Option<Vec<String>> = entries.iter().map(ask_question).collect();
    Some(array(&items?))
}

fn ask_question(entry: &Value) -> Option<String> {
    let entry = entry.as_object()?;
    let id = non_empty(entry.get("id"))?;
    let question = bounded(entry.get("question"), MAX_ASK_TEXT)?;
    let options = entry.get("options")?.as_array()?;
    if options.is_empty() || options.len() > MAX_ASK_OPTIONS {
        return None;
    }
    let options: Option<Vec<String>> = options.iter().map(ask_option).collect();
    let options = options?;
    let header = optional_kind(entry.get("header"), Value::is_string).ok()?;
    let multi = optional_kind(entry.get("multi"), Value::is_boolean).ok()?;
    let recommended = optional_kind(entry.get("recommended"), is_integer).ok()?;
    let mut obj = Obj::new().str("id", id).str("question", question);
    if let Some(header) = header.and_then(Value::as_str) {
        obj = obj.str("header", header);
    }
    obj = obj.raw("options", &array(&options));
    if let Some(multi) = multi.and_then(Value::as_bool) {
        obj = obj.bool("multi", multi);
    }
    if let Some(number) = recommended.and_then(Value::as_number) {
        obj = obj.raw("recommended", &integer(number));
    }
    Some(obj.end())
}

/// Absent, or present with the required kind.
fn optional_kind(
    value: Option<&Value>,
    kind: fn(&Value) -> bool,
) -> Result<Option<&Value>, Refused> {
    match value {
        None => Ok(None),
        Some(value) if kind(value) => Ok(Some(value)),
        Some(_) => Err(Refused),
    }
}

/// Number.isInteger.
fn is_integer(value: &Value) -> bool {
    value
        .as_f64()
        .is_some_and(|n| n.is_finite() && n.fract() == 0.0)
}

fn ask_option(option: &Value) -> Option<String> {
    let option = option.as_object()?;
    let label = bounded(option.get("label"), MAX_ASK_TEXT)?;
    let description = optional_kind(option.get("description"), Value::is_string).ok()?;
    let mut obj = Obj::new().str("label", label);
    if let Some(description) = description.and_then(Value::as_str) {
        obj = obj.str("description", description);
    }
    Some(obj.end())
}

/// One answer: what it selects and says, written after an optional id.
struct AskAnswer {
    selected: Vec<String>,
    custom: Option<String>,
    multi: bool,
}

impl AskAnswer {
    fn write(&self, id: Option<&str>) -> String {
        let mut obj = Obj::new().opt_str("id", id);
        obj = obj.raw("selectedOptions", &string_array(&self.selected));
        obj = obj.opt_str("customInput", self.custom.as_deref());
        obj.bool("multi", self.multi).end()
    }
}

fn ask_answer_of(value: &Value) -> Option<AskAnswer> {
    let value = value.as_object()?;
    let selected = string_items(value.get("selectedOptions"))?;
    if selected.iter().any(String::is_empty) || selected.len() > MAX_ASK_OPTIONS {
        return None;
    }
    let multi = value.get("multi")?.as_bool()?;
    let custom = optional_kind(value.get("customInput"), Value::is_string)
        .ok()?
        .and_then(Value::as_str)
        .map(str::to_owned);
    if selected.is_empty() && custom.as_deref().is_none_or(str::is_empty) {
        return None;
    }
    if custom
        .as_deref()
        .is_some_and(|text| js_len(text) > MAX_ASK_TEXT)
    {
        return None;
    }
    Some(AskAnswer {
        selected,
        custom,
        multi,
    })
}

/// One answer of a native dialog, or None.
pub(crate) fn ask_answer(value: Option<&Value>) -> Option<String> {
    Some(ask_answer_of(value?)?.write(None))
}

/// The per-question answers of one board answer, or None.
pub(crate) fn question_answers(value: Option<&Value>) -> Option<String> {
    let entries = value?.as_array()?;
    if entries.is_empty() || entries.len() > MAX_ASK_QUESTIONS {
        return None;
    }
    let items: Option<Vec<String>> = entries
        .iter()
        .map(|entry| {
            let answer = ask_answer_of(entry)?;
            let id = non_empty(entry.get("id"))?;
            Some(answer.write(Some(id)))
        })
        .collect();
    Some(array(&items?))
}

/// The run identity every correlated request starts with.
pub(crate) struct Identity<'a> {
    pub(crate) session_id: &'a str,
    pub(crate) run_epoch: u64,
    pub(crate) id: &'a str,
}

/// A request the host owns, as Node's parseRpcRequest builds it.
pub(crate) struct RpcRequest {
    pub(crate) json: String,
    /// The claimed role and tool of a company tool call.
    pub(crate) company_tool: Option<(String, String)>,
}

/// Builds the typed request from the frame's method and params, or None.
pub(crate) fn rpc_request(
    identity: &Identity<'_>,
    method: Option<&Value>,
    params: &Map<String, Value>,
    raw: &HashMap<String, &str>,
) -> Option<RpcRequest> {
    let method = method?.as_str()?;
    let base = Obj::new()
        .str("sessionId", identity.session_id)
        .num("runEpoch", identity.run_epoch)
        .str("id", identity.id)
        .str("method", method);
    let tool_call = non_empty(params.get("toolCallId"));
    let tool_name = non_empty(params.get("toolName"));
    let plain = |json: String| {
        Some(RpcRequest {
            json,
            company_tool: None,
        })
    };
    match method {
        "authorize_tool" => {
            let input = raw_object(params, raw, "input")?;
            let obj = base
                .str("toolCallId", tool_call?)
                .str("toolName", tool_name?);
            let obj = obj.raw("input", input);
            plain(
                obj.opt_str("agentKind", non_empty(params.get("agentKind")))
                    .end(),
            )
        }
        "company_tool" => {
            let (tool_call, tool_name) = (tool_call?, tool_name?);
            let role = non_empty(params.get("role"))?;
            let payload = raw_object(params, raw, "payload")?;
            let obj = base.str("toolCallId", tool_call).str("toolName", tool_name);
            let json = obj.str("role", role).raw("payload", payload).end();
            let claim = Some((role.to_owned(), tool_name.to_owned()));
            Some(RpcRequest {
                json,
                company_tool: claim,
            })
        }
        "authorize_subagent" => subagent(base, params),
        "publish_question" => {
            let questions = ask_questions(params.get("questions"))?;
            plain(
                base.str("toolCallId", tool_call?)
                    .raw("questions", &questions)
                    .end(),
            )
        }
        "answer_question" => {
            let (tool_call, question) = (tool_call?, non_empty(params.get("questionId"))?);
            let answer = ask_answer(params.get("answer"))?;
            let obj = base
                .str("toolCallId", tool_call)
                .str("questionId", question);
            plain(obj.raw("answer", &answer).end())
        }
        "cancel_question" => {
            let (tool_call, question) = (tool_call?, non_empty(params.get("questionId"))?);
            let code = non_empty(params.get("code"))?;
            let obj = base
                .str("toolCallId", tool_call)
                .str("questionId", question);
            plain(obj.str("code", code).end())
        }
        _ => None,
    }
}

fn subagent(base: Obj, params: &Map<String, Value>) -> Option<RpcRequest> {
    let agent = non_empty(params.get("agent"))?;
    let kind = params
        .get("invocationKind")?
        .as_str()
        .filter(|kind| *kind == "task" || *kind == "eval")?;
    let patterns = string_items(params.get("patterns"))?;
    let json = base
        .str("agent", agent)
        .str("invocationKind", kind)
        .raw("patterns", &string_array(&patterns))
        .opt_str("modelRole", non_empty(params.get("modelRole")))
        .opt_str("spawnKey", non_empty(params.get("spawnKey")))
        .end();
    Some(RpcRequest {
        json,
        company_tool: None,
    })
}

/// The raw text of an object field (passed through unchanged), or None.
fn raw_object<'a>(
    params: &Map<String, Value>,
    raw: &HashMap<String, &'a str>,
    key: &str,
) -> Option<&'a str> {
    params.get(key)?.as_object()?;
    raw.get(key).copied()
}

/// One line off the pipe, parsed. JavaScript's JSON.parse accepts a lone surrogate escape that
/// `serde_json` refuses, so the line is parsed with each lone surrogate escape replaced by the
/// replacement character escape (same length, so byte offsets stay valid), while passthrough
/// fields are cut from the original line and reach Node exactly as the extension wrote them.
pub(crate) struct Line<'a> {
    original: &'a str,
    parsable: String,
    pub(crate) value: Value,
}

impl<'a> Line<'a> {
    /// Parses one frame line, or None when it is not JSON.
    pub(crate) fn parse(original: &'a str) -> Option<Self> {
        let parsable = without_lone_surrogates(original);
        let value = serde_json::from_str(&parsable).ok()?;
        Some(Self {
            original,
            parsable,
            value,
        })
    }

    /// The original text of each top-level field of the frame object.
    pub(crate) fn fields(&self) -> HashMap<String, &'a str> {
        self.fields_in(0..self.original.len())
    }

    /// The original text of each field of the object found at a top-level key.
    pub(crate) fn fields_of(&self, key: &str) -> HashMap<String, &'a str> {
        match spans(&self.parsable, 0..self.parsable.len()).remove(key) {
            Some(range) => self.fields_in(range),
            None => HashMap::new(),
        }
    }

    fn fields_in(&self, range: Range<usize>) -> HashMap<String, &'a str> {
        let original = self.original;
        spans(&self.parsable, range)
            .into_iter()
            .filter_map(|(key, span)| original.get(span).map(|text| (key, text)))
            .collect()
    }
}

/// An `rpc` frame that is valid JSON nested deeper than `serde_json` parses (128 levels), which
/// JavaScript's JSON.parse accepts: its fields and its params' fields, each as far as it parses
/// alone (reading raw text has no depth limit; a field too deep is left out).
pub(crate) struct DeepRpc {
    pub(crate) frame: Map<String, Value>,
    pub(crate) params: Map<String, Value>,
}

/// The frame [`Line::parse`] refused, read as a [`DeepRpc`]; None when it is not JSON or not
/// an `rpc` frame with object params.
pub(crate) fn deep_rpc(text: &str) -> Option<DeepRpc> {
    let parsable = without_lone_surrogates(text);
    let fields: HashMap<String, &RawValue> = serde_json::from_str(&parsable).ok()?;
    let frame = shallow(&fields);
    if frame.get("t").and_then(Value::as_str) != Some("rpc") {
        return None;
    }
    let params: HashMap<String, &RawValue> =
        serde_json::from_str(fields.get("params")?.get()).ok()?;
    Some(DeepRpc {
        frame,
        params: shallow(&params),
    })
}

/// The fields that parse on their own.
fn shallow(fields: &HashMap<String, &RawValue>) -> Map<String, Value> {
    fields
        .iter()
        .filter_map(|(key, raw)| Some((key.clone(), serde_json::from_str(raw.get()).ok()?)))
        .collect()
}

/// Byte ranges (within the whole text) of each field of the object at range.
fn spans(text: &str, range: Range<usize>) -> HashMap<String, Range<usize>> {
    let Some(object) = text.get(range.clone()) else {
        return HashMap::new();
    };
    let fields: HashMap<String, &RawValue> = serde_json::from_str(object).unwrap_or_default();
    let base = object.as_ptr() as usize;
    fields
        .into_iter()
        .map(|(key, raw)| {
            let start = range.start + (raw.get().as_ptr() as usize - base);
            (key, start..start + raw.get().len())
        })
        .collect()
}

/// The text with every unpaired surrogate escape replaced by the replacement character escape.
fn without_lone_surrogates(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    let mut copied = 0;
    while index < bytes.len() {
        if bytes[index] != b'\\' {
            index += 1;
            continue;
        }
        let unit = escape_unit(bytes, index);
        let next = escape_unit(bytes, index + 6);
        match unit {
            Some(0xD800..=0xDBFF) if matches!(next, Some(0xDC00..=0xDFFF)) => index += 12,
            Some(0xD800..=0xDFFF) => {
                out.push_str(&text[copied..index]);
                out.push_str("\\uFFFD");
                index += 6;
                copied = index;
            }
            Some(_) => index += 6,
            // Any other escape is two characters; skipping both keeps an escaped backslash
            // from being read as the start of the next escape.
            None => index += 2,
        }
    }
    out.push_str(text.get(copied..).unwrap_or_default());
    out
}

/// The code unit of a six-character unicode escape starting at index, or None.
fn escape_unit(bytes: &[u8], index: usize) -> Option<u32> {
    let escape = bytes.get(index..index + 6)?;
    if escape[0] != b'\\' || escape[1] != b'u' {
        return None;
    }
    let hex = std::str::from_utf8(&escape[2..]).ok()?;
    u32::from_str_radix(hex, 16).ok()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Line, ask_questions, model_catalog, question_answers, session_description};

    #[test]
    fn a_catalog_row_keeps_node_key_order_and_refuses_a_null_thinking_list() {
        let good = json!({"models": [{"configured": true, "model": "m", "provider": "p", "id": "p/m", "input": ["text"]}]});
        assert_eq!(
            model_catalog(Some(&good)).as_deref(),
            Some(r#"[{"id":"p/m","provider":"p","model":"m","input":["text"],"configured":true}]"#)
        );
        let bad = json!({"models": [{"configured": true, "model": "m", "provider": "p", "id": "p/m", "input": [], "thinkingLevels": null}]});
        assert_eq!(model_catalog(Some(&bad)), None);
    }

    #[test]
    fn a_describe_answer_refuses_an_unknown_tool_source() {
        let info = json!({"cwd": "/w", "tools": [{"name": "read", "source": "plugin", "active": true}], "skills": []});
        assert_eq!(session_description(Some(&info)), None);
    }

    #[test]
    fn an_ask_question_writes_fields_in_node_order() {
        let questions = json!([{"options": [{"label": "A"}], "question": "Q?", "id": "q1", "recommended": 0.0}]);
        assert_eq!(
            ask_questions(Some(&questions)).as_deref(),
            Some(r#"[{"id":"q1","question":"Q?","options":[{"label":"A"}],"recommended":0}]"#)
        );
    }

    #[test]
    fn an_empty_board_answer_is_not_a_decision() {
        let answers = json!([{"id": "q1", "selectedOptions": [], "multi": false}]);
        assert_eq!(question_answers(Some(&answers)), None);
    }

    #[test]
    fn an_rpc_nested_to_the_frame_cap_is_read_without_recursing() {
        // About a 256 KiB frame of brackets: raw reading must not use the stack per level.
        let depth = 120_000;
        let text = format!(
            r#"{{"v":1,"t":"rpc","id":"r","params":{{"sessionId":"s","input":{}1{}}}}}"#,
            "[".repeat(depth),
            "]".repeat(depth)
        );
        let read = super::deep_rpc(&text).map(|rpc| {
            let session = rpc.params.get("sessionId").cloned();
            (
                rpc.frame.get("id").cloned(),
                session,
                rpc.params.contains_key("input"),
            )
        });
        assert_eq!(read, Some((Some(json!("r")), Some(json!("s")), false)));
    }

    #[test]
    fn a_lone_surrogate_escape_parses_and_the_field_keeps_its_original_text() {
        let line = r#"{"t":"event","event":{"k":"text","text":"a\ud83d"},"x":"\\ud800"}"#;
        let parsed = Line::parse(line);
        let event = parsed
            .as_ref()
            .map(|line| line.fields().get("event").copied());
        assert_eq!(event, Some(Some(r#"{"k":"text","text":"a\ud83d"}"#)));
    }

    #[test]
    fn nested_fields_keep_their_bytes_and_order() {
        let line = r#"{"params":{"input":{"z":1.0,"a":[]}}}"#;
        let parsed = Line::parse(line);
        let input = parsed
            .as_ref()
            .map(|line| line.fields_of("params").get("input").copied());
        assert_eq!(input, Some(Some(r#"{"z":1.0,"a":[]}"#)));
    }
}
