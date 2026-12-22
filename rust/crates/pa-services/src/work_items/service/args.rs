//! Reads each command's JSON arguments, as the Node stub sends them (`[command]`, `[id]`, …).

use pa_domain::company::work_items::model::{is_work_item_assignee, normalize_assignee};
use pa_domain::company::work_items::scheduler::role_from_name;
use pa_protocol::messages::{CompanyRole, WorkItemAssignee, WorkItemAssigneeKind, WorkItemVerdict};
use serde_json::{Map, Value};

use super::errors::{Refusal, Res, msg, refuse};

/// The item fields a create or an assign may name. Absent means none.
#[derive(Debug, Clone, Default)]
pub(super) struct FieldsInput {
    pub repo: Option<String>,
    /// Kept as sent: a value that is not an item role is refused when checked.
    pub role: Option<Value>,
    pub areas: Vec<String>,
    pub agent: Option<String>,
}

/// One work item to create (`WorkItemDraft`).
#[derive(Debug, Clone)]
pub(super) struct Draft {
    pub text: String,
    /// Kept as sent: checked with `parse_assignee`.
    pub assignee: Value,
    pub fields: FieldsInput,
    pub priority: Option<Value>,
    pub acceptance: Option<String>,
    pub depends_on: Vec<String>,
    /// Positions in the same batch; `None` for a value that names no position.
    pub depends_on_drafts: Vec<Option<usize>>,
    pub in_place: bool,
}

/// `create`: `{requestId, ...draft}`.
pub(super) struct Create {
    pub request_id: String,
    pub draft: Draft,
}

/// `assign`.
pub(super) struct Assign {
    pub request_id: String,
    pub id: String,
    pub assignee: Value,
    pub fields: FieldsInput,
}

/// A command about one item with a text (`followUp`, `note`).
pub(super) struct WithText {
    pub request_id: String,
    pub id: String,
    pub text: String,
}

/// `mark`.
pub(super) struct Mark {
    pub request_id: String,
    pub id: String,
    pub verdict: WorkItemVerdict,
}

/// A command about one item and nothing else.
pub(super) struct ById {
    pub request_id: String,
    pub id: String,
}

/// `cancel`.
pub(super) struct Cancel {
    pub request_id: String,
    pub id: String,
    pub keep_worktree: bool,
}

/// `closeCloudIssue`.
pub(super) struct CloseIssue {
    pub request_id: String,
    pub issue: i64,
}

/// `setDependencies`.
pub(super) struct SetDependencies {
    pub request_id: String,
    pub id: String,
    pub depends_on: Vec<String>,
}

/// `setRole`.
pub(super) struct SetRole {
    pub request_id: String,
    pub agent: Value,
    pub description: String,
}

/// `setSettings`.
pub(super) struct SetSettings {
    pub request_id: String,
    pub settings: Value,
}

fn invalid(message: &str) -> Refusal {
    refuse("invalid_request", message)
}

fn object(value: &Value) -> Res<&Map<String, Value>> {
    value.as_object().ok_or_else(|| invalid(msg::INVALID_ITEM))
}

/// `stringField(msg, key) ?? ''`.
fn text_or_empty(map: &Map<String, Value>, key: &str) -> String {
    map.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn optional_text(map: &Map<String, Value>, key: &str) -> Res<Option<String>> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid(msg::INVALID_ITEM)),
    }
}

fn text_list(map: &Map<String, Value>, key: &str, message: &str) -> Res<Vec<String>> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(values)) => values
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| invalid(message))
            })
            .collect(),
        Some(_) => Err(invalid(message)),
    }
}

fn request_id(map: &Map<String, Value>) -> Res<String> {
    match map.get("requestId") {
        Some(Value::String(id)) if !id.is_empty() => Ok(id.clone()),
        _ => Err(invalid(msg::REQUEST_ID)),
    }
}

fn fields(map: &Map<String, Value>) -> Res<FieldsInput> {
    Ok(FieldsInput {
        repo: optional_text(map, "repo")?,
        role: map.get("role").cloned(),
        areas: text_list(map, "areas", msg::INVALID_ITEM)?,
        agent: optional_text(map, "agent")?,
    })
}

/// Whether a value is an item role: a role a session runs as. The director leads and is not one.
pub(super) fn is_item_role(value: &Value) -> Option<CompanyRole> {
    role_from_name(value.as_str()?).filter(|role| *role != CompanyRole::Director)
}

/// A valid assignee, normalized (`isWorkItemAssignee`, then `normalizeAssignee`).
pub(super) fn parse_assignee(value: &Value) -> Option<WorkItemAssignee> {
    if !is_work_item_assignee(value) {
        return None;
    }
    let kind: WorkItemAssigneeKind = serde_json::from_value(value.get("kind")?.clone()).ok()?;
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    Some(normalize_assignee(&WorkItemAssignee {
        kind,
        pane_id: text("paneId"),
        session_id: text("sessionId"),
    }))
}

/// One draft of a batch or of a create.
pub(super) fn draft(value: &Value) -> Res<Draft> {
    let map = object(value)?;
    let depends_on_drafts = match map.get("dependsOnDrafts") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(rows)) => rows
            .iter()
            .map(|row| {
                row.as_u64()
                    .and_then(|position| usize::try_from(position).ok())
            })
            .collect(),
        Some(_) => return Err(invalid(msg::INVALID_ITEM)),
    };
    Ok(Draft {
        text: text_or_empty(map, "text"),
        assignee: map.get("assignee").cloned().unwrap_or(Value::Null),
        fields: fields(map)?,
        priority: map.get("priority").cloned(),
        acceptance: optional_text(map, "acceptance")?,
        depends_on: text_list(map, "dependsOn", msg::INVALID_ITEM)?,
        depends_on_drafts,
        in_place: map.get("inPlace") == Some(&Value::Bool(true)),
    })
}

fn first(args: &[Value]) -> Res<&Map<String, Value>> {
    object(args.first().unwrap_or(&Value::Null))
}

pub(super) fn create(args: &[Value]) -> Res<Create> {
    let map = first(args)?;
    Ok(Create {
        request_id: request_id(map)?,
        draft: draft(&args[0])?,
    })
}

pub(super) fn assign(args: &[Value]) -> Res<Assign> {
    let map = first(args)?;
    Ok(Assign {
        request_id: request_id(map)?,
        id: text_or_empty(map, "id"),
        assignee: map.get("assignee").cloned().unwrap_or(Value::Null),
        fields: fields(map)?,
    })
}

pub(super) fn with_text(args: &[Value]) -> Res<WithText> {
    let map = first(args)?;
    Ok(WithText {
        request_id: request_id(map)?,
        id: text_or_empty(map, "id"),
        text: text_or_empty(map, "text"),
    })
}

pub(super) fn mark(args: &[Value]) -> Res<Mark> {
    let map = first(args)?;
    let verdict = match map.get("verdict").and_then(Value::as_str) {
        Some("done") => WorkItemVerdict::Done,
        Some("failed") => WorkItemVerdict::Failed,
        _ => {
            return Err(refuse(
                "invalid_work_item_verdict",
                "Kết quả phải là done hoặc failed.",
            ));
        }
    };
    Ok(Mark {
        request_id: request_id(map)?,
        id: text_or_empty(map, "id"),
        verdict,
    })
}

pub(super) fn by_id(args: &[Value]) -> Res<ById> {
    let map = first(args)?;
    Ok(ById {
        request_id: request_id(map)?,
        id: text_or_empty(map, "id"),
    })
}

pub(super) fn cancel(args: &[Value]) -> Res<Cancel> {
    let map = first(args)?;
    Ok(Cancel {
        request_id: request_id(map)?,
        id: text_or_empty(map, "id"),
        keep_worktree: map.get("keepWorktree") == Some(&Value::Bool(true)),
    })
}

pub(super) fn close_issue(args: &[Value]) -> Res<CloseIssue> {
    let map = first(args)?;
    let issue = map
        .get("issue")
        .and_then(Value::as_i64)
        .filter(|issue| *issue >= 1)
        .ok_or_else(|| invalid("Số Issue không hợp lệ."))?;
    Ok(CloseIssue {
        request_id: request_id(map)?,
        issue,
    })
}

pub(super) fn set_dependencies(args: &[Value]) -> Res<SetDependencies> {
    let map = first(args)?;
    let message = "Danh sách việc chờ không hợp lệ.";
    if !matches!(map.get("dependsOn"), Some(Value::Array(_))) {
        return Err(invalid(message));
    }
    Ok(SetDependencies {
        request_id: request_id(map)?,
        id: text_or_empty(map, "id"),
        depends_on: text_list(map, "dependsOn", message)?,
    })
}

pub(super) fn set_role(args: &[Value]) -> Res<SetRole> {
    let map = first(args)?;
    Ok(SetRole {
        request_id: request_id(map)?,
        agent: map.get("agent").cloned().unwrap_or(Value::Null),
        description: text_or_empty(map, "description"),
    })
}

pub(super) fn set_settings(args: &[Value]) -> Res<SetSettings> {
    let map = first(args)?;
    Ok(SetSettings {
        request_id: request_id(map)?,
        settings: map.get("settings").cloned().unwrap_or(Value::Null),
    })
}

/// `createWorkItems(drafts, {squadRunId})`: the drafts and the run id as sent (not yet checked).
pub(super) fn batch(args: &[Value]) -> Res<(Vec<Draft>, String)> {
    let drafts = match args.first() {
        Some(Value::Array(rows)) => rows.iter().map(draft).collect::<Res<Vec<_>>>()?,
        _ => return Err(invalid(msg::INVALID_ITEM)),
    };
    let run = args
        .get(1)
        .and_then(|options| options.get("squadRunId"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    Ok((drafts, run))
}
