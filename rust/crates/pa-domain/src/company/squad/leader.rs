//! Port of the leader's reply parser and the board rows check of `squadModel.ts`
//! (`parseLeaderReply`, `parseSquadRows`, `rowsOf` and their checks). Every refusal is the Vietnamese
//! text Node shows.

use std::collections::{BTreeSet, HashSet};

use pa_protocol::messages::{
    CompanyRole, SquadDependency, SquadDependencyKind, SquadRow, WorkItemAssignee,
    WorkItemAssigneeKind,
};
use serde::Serialize;
use serde_json::{Map, Value};

use super::model::{
    Checked, RowFields, SQUAD_COMPACT_NOTE_MAX_CHARS, SQUAD_MAX_ROWS, SQUAD_NOTE_MAX_CHARS,
    SQUAD_REASON_MAX_CHARS, SquadCatalog, SquadMember, item_ref, item_role, parse_assignee,
    parse_dependency_ref, row_ref,
};
use crate::company::work_items::catalog::find_agent;
use crate::company::work_items::graph::{
    WORK_ITEM_ACCEPTANCE_MAX_CHARS, WORK_ITEM_DEPENDS_MAX, WORK_ITEM_PRIORITY_DEFAULT,
    WORK_ITEM_PRIORITY_MAX, graph_has_cycle, is_work_item_priority,
};
use crate::company::work_items::js::{clip, js_trim, js_trim_start, json_integer, utf16_len};
use crate::company::work_items::model::{
    TextRefusal, WORK_ITEM_AREA_MAX_CHARS, WORK_ITEM_AREAS_MAX, normalize_areas,
    normalize_assignee, refuse_text,
};
use crate::company::work_items::scheduler::checkout_key;

const REPLY_KEYS: [&str; 3] = ["assignments", "note", "done"];
const ASSIGNMENT_KEYS: [&str; 10] = [
    "assignee",
    "text",
    "reason",
    "priority",
    "acceptance",
    "dependsOn",
    "repo",
    "role",
    "agent",
    "areas",
];
const AUTO_REF: &str = "auto";
const NEW_SESSION_REF: &str = "new-session";
const CLAUDE_REF: &str = "claude";

/// One assignment the leader proposed, after validation.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeaderAssignment {
    /// Who it goes to.
    pub assignee: WorkItemAssignee,
    /// What the row or item asks for.
    pub text: String,
    /// P0 (most urgent) to P3.
    pub priority: i64,
    /// What it waits for.
    pub depends_on: Vec<SquadDependency>,
    /// Its "done when" line, when it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acceptance: Option<String>,
    /// The leader's reason, when it gave one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The repo it works in; none means the folder root.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// The company role it runs as, when one is named.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<CompanyRole>,
    /// The omp agent it runs under; none means the default worker.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The lowercase code areas it edits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub areas: Option<Vec<String>>,
}

/// The leader's reply, after validation.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LeaderReply {
    /// The rows the leader proposed, in its order.
    pub assignments: Vec<LeaderAssignment>,
    /// The leader's note for the user.
    pub note: String,
    /// Whether the leader reports the request finished.
    pub done: bool,
}

/// One row ready for the work items' `createWorkItems`: `depends_on` names existing items by id,
/// `depends_on_drafts` rows of the same batch by their index in it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SquadDraft {
    /// What the row or item asks for.
    pub text: String,
    /// Who it goes to.
    pub assignee: WorkItemAssignee,
    /// P0 (most urgent) to P3.
    pub priority: i64,
    /// Its "done when" line, when it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acceptance: Option<String>,
    /// The repo it works in; none means the folder root.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// The company role it runs as, when one is named.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<CompanyRole>,
    /// The omp agent it runs under; none means the default worker.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The lowercase code areas it edits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub areas: Option<Vec<String>>,
    /// What it waits for.
    pub depends_on: Vec<String>,
    /// Rows of the same batch it waits for, by index.
    pub depends_on_drafts: Vec<i64>,
}

/// The approved rows, checked: the drafts to create, and the rows the proposal keeps.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SquadApproval {
    /// The work items to create.
    pub drafts: Vec<SquadDraft>,
    /// The rows the proposal keeps.
    pub rows: Vec<SquadRow>,
}

/// Parses the leader's final text: one JSON object with exactly the keys the prompt asks for,
/// optionally inside one code fence. `open` holds the #n the leader may wait for; `catalog` the
/// repos and agents a row may name.
///
/// # Errors
/// The refusal Node shows; nothing is assigned then.
pub fn parse_leader_reply(
    output: &str,
    members: &[SquadMember],
    catalog: &SquadCatalog,
    open: &BTreeSet<i64>,
    compact: bool,
) -> Checked<LeaderReply> {
    let Ok(value) = serde_json::from_str::<Value>(&strip_code_fence(output)) else {
        return Err("Đội trưởng không trả lời đúng định dạng JSON. Thử lại.".to_owned());
    };
    let Some(map) = value.as_object() else {
        return Err("Đội trưởng không trả lời bằng một đối tượng JSON.".to_owned());
    };
    if let Some(extra) = map.keys().find(|key| !REPLY_KEYS.contains(&key.as_str())) {
        return Err(format!(
            "Đội trưởng trả về trường không hỗ trợ: {}.",
            clip(extra, 40)
        ));
    }
    let Some(Value::Array(raw)) = map.get("assignments") else {
        return Err("Đội trưởng thiếu danh sách \"assignments\".".to_owned());
    };
    let Some(Value::String(note)) = map.get("note") else {
        return Err("Đội trưởng thiếu \"note\".".to_owned());
    };
    let Some(Value::Bool(done)) = map.get("done") else {
        return Err("Đội trưởng thiếu \"done\" (true hoặc false).".to_owned());
    };
    if raw.len() > SQUAD_MAX_ROWS {
        return Err(format!(
            "Đội trưởng đề xuất {} việc, tối đa {SQUAD_MAX_ROWS} việc.",
            raw.len()
        ));
    }
    let mut assignments = Vec::new();
    for (index, entry) in raw.iter().enumerate() {
        assignments.push(parse_assignment(
            entry,
            index,
            raw.len(),
            members,
            catalog,
            open,
        )?);
    }
    let waits: Vec<&[SquadDependency]> = assignments
        .iter()
        .map(|a| a.depends_on.as_slice())
        .collect();
    if let Some(refusal) = refuse_loop(&waits) {
        return Err(refusal);
    }
    if *done && !assignments.is_empty() {
        return Err("Đội trưởng vừa báo xong vừa giao việc. Chỉ một trong hai.".to_owned());
    }
    // No new work and not done is a wait, valid only while items the leader was shown are open.
    if !*done && assignments.is_empty() && open.is_empty() {
        return Err("Đội trưởng không giao việc nào và chưa báo xong.".to_owned());
    }
    let max = if compact {
        SQUAD_COMPACT_NOTE_MAX_CHARS
    } else {
        SQUAD_NOTE_MAX_CHARS
    };
    Ok(LeaderReply {
        assignments,
        note: clip(js_trim(note), max),
        done: *done,
    })
}

/// Checks the rows the board sends back on approval and returns the drafts and the rows to keep.
/// A row waits for another row by its 0-based index, and for an open item by its #n, which
/// `open_item_id` resolves to the item's id.
///
/// # Errors
/// The refusal Node shows.
pub fn parse_squad_rows(
    value: &Value,
    catalog: &SquadCatalog,
    open_item_id: &dyn Fn(i64) -> Option<String>,
) -> Checked<SquadApproval> {
    let entries = match value.as_array() {
        Some(entries) if !entries.is_empty() && entries.len() <= SQUAD_MAX_ROWS => entries,
        _ => return Err(format!("Cần từ 1 đến {SQUAD_MAX_ROWS} việc.")),
    };
    let mut checked = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let row = parse_squad_row(entry, index, catalog)?;
        let is_open = |sequence| open_item_id(sequence).is_some();
        if let Some(refusal) =
            refuse_refs(&row.depends_on, index + 1, index, entries.len(), &is_open)
        {
            return Err(refusal);
        }
        checked.push(row);
    }
    let waits: Vec<&[SquadDependency]> = checked
        .iter()
        .map(|row| row.depends_on.as_slice())
        .collect();
    if let Some(refusal) = refuse_loop(&waits) {
        return Err(refusal);
    }
    let mut drafts = Vec::new();
    for row in &checked {
        let depends_on_drafts = row.depends_on.iter().filter_map(row_of).collect();
        let depends_on = row
            .depends_on
            .iter()
            .filter_map(|dep| sequence_of(dep).and_then(open_item_id))
            .collect();
        drafts.push(SquadDraft {
            text: row.text.clone(),
            assignee: row.assignee.clone(),
            priority: row.priority,
            acceptance: row.acceptance.clone(),
            repo: row.repo.clone(),
            role: row.role,
            agent: row.agent.clone(),
            areas: row.areas.clone(),
            depends_on,
            depends_on_drafts,
        });
    }
    Ok(SquadApproval {
        drafts,
        rows: checked,
    })
}

/// The proposal rows a leader reply becomes, with the reason kept for the user to read.
#[must_use]
pub fn rows_of(assignments: &[LeaderAssignment]) -> Vec<SquadRow> {
    assignments
        .iter()
        .map(|assignment| SquadRow {
            text: assignment.text.clone(),
            assignee: normalize_assignee(&assignment.assignee),
            reason: assignment.reason.clone(),
            priority: assignment.priority,
            acceptance: assignment.acceptance.clone(),
            depends_on: assignment.depends_on.clone(),
            repo: assignment.repo.clone(),
            role: assignment.role,
            agent: assignment.agent.clone(),
            areas: assignment.areas.clone(),
        })
        .collect()
}

fn row_of(dep: &SquadDependency) -> Option<i64> {
    (dep.kind == SquadDependencyKind::Row)
        .then_some(dep.row)
        .flatten()
}

fn sequence_of(dep: &SquadDependency) -> Option<i64> {
    (dep.kind == SquadDependencyKind::Item)
        .then_some(dep.sequence)
        .flatten()
}

fn parse_assignment(
    entry: &Value,
    index: usize,
    count: usize,
    members: &[SquadMember],
    catalog: &SquadCatalog,
    open: &BTreeSet<i64>,
) -> Checked<LeaderAssignment> {
    let position = index + 1;
    let Some(map) = entry.as_object() else {
        return Err(format!("Việc {position} không phải một đối tượng."));
    };
    if let Some(extra) = map
        .keys()
        .find(|key| !ASSIGNMENT_KEYS.contains(&key.as_str()))
    {
        return Err(format!(
            "Việc {position} có trường không hỗ trợ: {}.",
            clip(extra, 40)
        ));
    }
    let reference = match map.get("assignee") {
        None => AUTO_REF,
        Some(Value::String(reference)) => reference.as_str(),
        Some(_) => return Err(format!("Việc {position} có người nhận không phải chữ.")),
    };
    let Some(assignee) = resolve_assignee(reference, members) else {
        return Err(format!(
            "Việc {position} giao cho \"{}\", không có trong danh sách thành viên.",
            clip(reference, 80)
        ));
    };
    let Some(Value::String(raw_text)) = map.get("text") else {
        return Err(format!("Việc {position} thiếu nội dung."));
    };
    let text = checked_text(js_trim(raw_text), position)?;
    let priority = checked_priority(map.get("priority"), position)?;
    let acceptance = check_acceptance(map.get("acceptance"), position)?;
    let fields = check_row_fields(map, position, catalog)?;
    let depends_on = parse_leader_depends_on(map.get("dependsOn"), position, index, count, open)?;
    let reason = match map.get("reason") {
        None => None,
        Some(Value::String(reason)) => {
            Some(clip(js_trim(reason), SQUAD_REASON_MAX_CHARS)).filter(|reason| !reason.is_empty())
        }
        Some(_) => return Err(format!("Việc {position} có lý do không phải chữ.")),
    };
    Ok(LeaderAssignment {
        assignee,
        text,
        priority,
        depends_on,
        acceptance,
        reason,
        repo: fields.repo,
        role: fields.role,
        agent: fields.agent,
        areas: fields.areas,
    })
}

/// A row's text, trimmed, unless it is blank or too large.
fn checked_text(text: &str, position: usize) -> Checked<String> {
    match refuse_text(text) {
        Some(TextRefusal::EmptyText) => Err(format!("Việc {position} không có nội dung.")),
        Some(TextRefusal::PromptTooLarge) => Err(format!("Việc {position} quá dài.")),
        None => Ok(text.to_owned()),
    }
}

/// An optional priority: absent means the default, else a whole number from 0 to the max.
fn checked_priority(raw: Option<&Value>, position: usize) -> Checked<i64> {
    match raw {
        None => Ok(WORK_ITEM_PRIORITY_DEFAULT),
        Some(value) if is_work_item_priority(value) => {
            Ok(json_integer(value).unwrap_or(WORK_ITEM_PRIORITY_DEFAULT))
        }
        Some(_) => Err(format!(
            "Việc {position} có độ ưu tiên không hợp lệ, cần từ 0 đến {WORK_ITEM_PRIORITY_MAX}."
        )),
    }
}

/// An optional "done when" text: absent or blank means none, and it may not pass the limit.
fn check_acceptance(raw: Option<&Value>, position: usize) -> Checked<Option<String>> {
    let text = match raw {
        None => return Ok(None),
        Some(Value::String(text)) => js_trim(text),
        Some(_) => return Err(format!("Việc {position} có tiêu chí xong không phải chữ.")),
    };
    if utf16_len(text) > WORK_ITEM_ACCEPTANCE_MAX_CHARS {
        return Err(format!(
            "Việc {position} có tiêu chí xong dài quá {WORK_ITEM_ACCEPTANCE_MAX_CHARS} ký tự."
        ));
    }
    Ok((!text.is_empty()).then(|| text.to_owned()))
}

/// The optional repo, role, agent and areas a leader row or board row names.
fn check_row_fields(
    map: &Map<String, Value>,
    position: usize,
    catalog: &SquadCatalog,
) -> Checked<RowFields> {
    let repo = check_repo(map.get("repo"), position, catalog)?;
    let role = match map.get("role") {
        None => None,
        Some(value) => Some(
            item_role(value).ok_or_else(|| format!("Việc {position} có vai trò không hợp lệ."))?,
        ),
    };
    let agent = check_agent(map.get("agent"), position, catalog)?;
    let areas = check_areas(map.get("areas"), position)?;
    let info = agent
        .as_deref()
        .and_then(|name| find_agent(&catalog.agents, name));
    if let Some(info) = info.filter(|info| info.read_only && areas.is_some()) {
        return Err(format!(
            "Việc {position} dùng agent chỉ đọc \"{}\" nên không có khu vực sửa.",
            info.name
        ));
    }
    Ok(RowFields {
        repo,
        role,
        agent,
        areas,
    })
}

fn check_repo(
    raw: Option<&Value>,
    position: usize,
    catalog: &SquadCatalog,
) -> Checked<Option<String>> {
    let text = match raw {
        None => return Ok(None),
        Some(Value::String(text)) => js_trim(text),
        Some(_) => {
            return Err(format!(
                "Việc {position} có thư mục làm việc không phải chữ."
            ));
        }
    };
    if text.is_empty() {
        return Ok(None);
    }
    let key = checkout_key(text);
    match catalog.repos.iter().find(|path| checkout_key(path) == key) {
        Some(repo) => Ok(Some(repo.clone())),
        None => Err(format!(
            "Việc {position} làm ở \"{}\", không phải thư mục repo của dự án này.",
            clip(text, 200)
        )),
    }
}

fn check_agent(
    raw: Option<&Value>,
    position: usize,
    catalog: &SquadCatalog,
) -> Checked<Option<String>> {
    let name = match raw {
        None => return Ok(None),
        Some(Value::String(name)) => js_trim(name),
        Some(_) => return Err(format!("Việc {position} có agent không phải chữ.")),
    };
    if name.is_empty() {
        return Ok(None);
    }
    if find_agent(&catalog.agents, name).is_none() {
        return Err(format!(
            "Việc {position} dùng agent \"{}\", không có trong danh sách agent.",
            clip(name, 80)
        ));
    }
    Ok(Some(name.to_owned()))
}

fn check_areas(raw: Option<&Value>, position: usize) -> Checked<Option<Vec<String>>> {
    let entries = match raw {
        None => return Ok(None),
        Some(Value::Array(entries)) => entries,
        Some(_) => {
            return Err(format!(
                "Việc {position} có \"areas\" không phải danh sách."
            ));
        }
    };
    if entries.len() > WORK_ITEM_AREAS_MAX {
        return Err(format!(
            "Việc {position} có {} khu vực, tối đa {WORK_ITEM_AREAS_MAX}.",
            entries.len()
        ));
    }
    if entries.iter().any(|area| !area.is_string()) {
        return Err(format!("Việc {position} có khu vực không phải chữ."));
    }
    let areas = normalize_areas(entries.iter().filter_map(Value::as_str));
    if areas
        .iter()
        .any(|area| utf16_len(area) > WORK_ITEM_AREA_MAX_CHARS)
    {
        return Err(format!(
            "Việc {position} có khu vực dài quá {WORK_ITEM_AREA_MAX_CHARS} ký tự."
        ));
    }
    Ok((!areas.is_empty()).then_some(areas))
}

/// A leader row's "dependsOn": an integer is another row's index, "#n" an open work item.
fn parse_leader_depends_on(
    raw: Option<&Value>,
    position: usize,
    index: usize,
    count: usize,
    open: &BTreeSet<i64>,
) -> Checked<Vec<SquadDependency>> {
    let entries = match raw {
        None => return Ok(Vec::new()),
        Some(Value::Array(entries)) => entries,
        Some(_) => {
            return Err(format!(
                "Việc {position} có \"dependsOn\" không phải danh sách."
            ));
        }
    };
    let mut refs = Vec::new();
    for entry in entries {
        let Some(dep) = leader_dependency_ref(entry) else {
            return Err(format!(
                "Việc {position} có mục \"dependsOn\" không hợp lệ: dùng số thứ tự một việc khác trong đề xuất, hoặc \"#n\" của việc đang mở."
            ));
        };
        refs.push(dep);
    }
    match refuse_refs(&refs, position, index, count, &|sequence| {
        open.contains(&sequence)
    }) {
        Some(refusal) => Err(refusal),
        None => Ok(refs),
    }
}

/// One entry of a leader's "dependsOn": an integer row index, or "#n" for an open item.
fn leader_dependency_ref(entry: &Value) -> Option<SquadDependency> {
    if entry.is_number() {
        return json_integer(entry).map(row_ref);
    }
    let digits = entry.as_str()?.strip_prefix('#')?;
    let valid = digits.starts_with(|c: char| ('1'..='9').contains(&c))
        && digits.chars().all(|c| c.is_ascii_digit());
    valid.then(|| digits.parse().ok().map(item_ref)).flatten()
}

/// A board row's "dependsOn": `{kind:'row', row}` or `{kind:'item', sequence}` entries.
fn parse_row_depends_on(raw: Option<&Value>, position: usize) -> Checked<Vec<SquadDependency>> {
    let entries = match raw {
        None => return Ok(Vec::new()),
        Some(Value::Array(entries)) => entries,
        Some(_) => {
            return Err(format!(
                "Việc {position} có \"dependsOn\" không phải danh sách."
            ));
        }
    };
    entries
        .iter()
        .map(|entry| {
            parse_dependency_ref(entry)
                .ok_or_else(|| format!("Việc {position} có mục phụ thuộc không hợp lệ."))
        })
        .collect()
}

fn parse_squad_row(entry: &Value, index: usize, catalog: &SquadCatalog) -> Checked<SquadRow> {
    let position = index + 1;
    let Some(map) = entry.as_object() else {
        return Err(format!("Việc {position} không hợp lệ."));
    };
    let raw_text = map.get("text").and_then(Value::as_str).map_or("", js_trim);
    let text = checked_text(raw_text, position)?;
    let Some(assignee) = map.get("assignee").and_then(parse_assignee) else {
        return Err(format!("Việc {position} có người nhận không hợp lệ."));
    };
    let priority = checked_priority(map.get("priority"), position)?;
    let acceptance = check_acceptance(map.get("acceptance"), position)?;
    let fields = check_row_fields(map, position, catalog)?;
    let depends_on = parse_row_depends_on(map.get("dependsOn"), position)?;
    Ok(SquadRow {
        text,
        assignee,
        reason: None,
        priority,
        acceptance,
        depends_on,
        repo: fields.repo,
        role: fields.role,
        agent: fields.agent,
        areas: fields.areas,
    })
}

/// Checks one row's waits against its proposal; the refusal, or `None`.
fn refuse_refs(
    refs: &[SquadDependency],
    position: usize,
    index: usize,
    count: usize,
    is_open: &dyn Fn(i64) -> bool,
) -> Option<String> {
    if refs.len() > WORK_ITEM_DEPENDS_MAX {
        return Some(format!(
            "Việc {position} chờ quá {WORK_ITEM_DEPENDS_MAX} việc, tối đa {WORK_ITEM_DEPENDS_MAX}."
        ));
    }
    let mut seen = HashSet::new();
    for dep in refs {
        let key = match (row_of(dep), sequence_of(dep)) {
            (Some(row), _) => {
                if row < 0 || usize::try_from(row).is_ok_and(|row| row >= count) {
                    return Some(format!(
                        "Việc {position} chờ việc {}, nhưng đề xuất chỉ có {count} việc.",
                        row + 1
                    ));
                }
                if usize::try_from(row).is_ok_and(|row| row == index) {
                    return Some(format!("Việc {position} không thể chờ chính nó."));
                }
                format!("row:{row}")
            }
            (None, Some(sequence)) => {
                if !is_open(sequence) {
                    return Some(format!(
                        "Việc {position} chờ \"#{sequence}\", nhưng đó không phải việc đang mở."
                    ));
                }
                format!("item:{sequence}")
            }
            (None, None) => continue,
        };
        if !seen.insert(key) {
            return Some(format!("Việc {position} chờ cùng một việc hai lần."));
        }
    }
    None
}

/// The loop message when rows wait for each other in a cycle.
fn refuse_loop(waits: &[&[SquadDependency]]) -> Option<String> {
    let rows: Vec<usize> = (0..waits.len()).collect();
    let cyclic = graph_has_cycle(&rows, |index| {
        waits.get(*index).map_or_else(Vec::new, |deps| {
            deps.iter()
                .filter_map(row_of)
                .filter_map(|row| usize::try_from(row).ok())
                .collect()
        })
    });
    cyclic.then(|| "Các việc trong đề xuất chờ nhau thành vòng lặp.".to_owned())
}

fn resolve_assignee(reference: &str, members: &[SquadMember]) -> Option<WorkItemAssignee> {
    let kind = |kind| WorkItemAssignee {
        kind,
        pane_id: None,
        session_id: None,
    };
    match reference {
        AUTO_REF => Some(kind(WorkItemAssigneeKind::Auto)),
        NEW_SESSION_REF => Some(kind(WorkItemAssigneeKind::NewSession)),
        CLAUDE_REF => Some(kind(WorkItemAssigneeKind::Claude)),
        _ => members
            .iter()
            .find(|member| member.reference == reference)
            .map(|member| member.assignee.clone()),
    }
}

/// Removes one fenced block around the reply, if the leader added one anyway
/// (`/^```[a-zA-Z]*\s*\n([\s\S]*?)\n?```$/` on the trimmed text).
fn strip_code_fence(text: &str) -> String {
    let trimmed = js_trim(text);
    fenced(trimmed).map_or_else(|| trimmed.to_owned(), |inner| js_trim(inner).to_owned())
}

fn fenced(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("```")?;
    let rest = rest.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    // `\s*\n`: the whitespace run must hold a newline; the block starts after its last one.
    let blank = &rest[..rest.len() - js_trim_start(rest).len()];
    let body = &rest[blank.rfind('\n')? + 1..];
    let body = body.strip_suffix("```")?;
    Some(body.strip_suffix('\n').unwrap_or(body))
}
