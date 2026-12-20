//! Port of the pure parsers and helpers of `server/src/company/workItems/workItemCloud.ts` (tests:
//! `server/__tests__/workItemCloud.test.ts`, ported in `cloud_tests.rs`): the cloud handoff record
//! a work item keeps, what fast-handoff and `gh` print, and the handoff file the board writes. The
//! regexes are ported by hand and match what the Node ones match.

use std::collections::HashSet;
use std::hash::BuildHasher;

use pa_protocol::messages::{
    WorkItem, WorkItemCloud, WorkItemCloudIssue, WorkItemCloudIssueState, WorkItemCloudState,
    WorkItemJudgeVerdict, WorkItemStatus,
};
use serde_json::Value;

use super::js::{
    is_iso_string, is_js_space, is_line_terminator, js_trim, json_integer, split_lines, utf16_slice,
};
use super::model::event_kind_name;
use super::worktree::CommandResult;

/// Longest summary and reason kept on a cloud record, in UTF-16 code units.
const CLOUD_TEXT_MAX: usize = 300;
const ORCHESTRATOR_MARKER: &str = "**OMP Orchestrator:**";
const ISSUE_URL_PREFIX: &str = "https://github.com/babydanh/agent-orchestrator/issues/";

/// The Issue fast-handoff opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FastHandoffIssue {
    /// The Issue number.
    pub issue: i64,
    /// Its URL, as printed.
    pub url: String,
}

/// What an OMP Orchestrator comment says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrchestratorComment {
    /// The first non-blank line after the marker, at most 300 characters.
    pub summary: String,
    /// The Actions log link, when the comment has one.
    pub log_url: Option<String>,
}

/// What a page of Issue comments says (`parseOrchestratorComments`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrchestratorComments {
    /// The output is not a JSON array: the API call failed (Node's `undefined`).
    Malformed,
    /// A valid list with no marker comment (Node's `null`).
    NoMarker,
    /// The first marker comment.
    Found(OrchestratorComment),
}

/// The wire name of a cloud state.
#[must_use]
pub fn cloud_state_name(state: WorkItemCloudState) -> &'static str {
    match state {
        WorkItemCloudState::Running => "running",
        WorkItemCloudState::Finished => "finished",
        WorkItemCloudState::WaitingClean => "waiting_clean",
        WorkItemCloudState::Diverged => "diverged",
        WorkItemCloudState::Pulled => "pulled",
        WorkItemCloudState::NoChanges => "no_changes",
        WorkItemCloudState::Closed => "closed",
    }
}

fn cloud_state_from_name(name: &str) -> Option<WorkItemCloudState> {
    [
        WorkItemCloudState::Running,
        WorkItemCloudState::Finished,
        WorkItemCloudState::WaitingClean,
        WorkItemCloudState::Diverged,
        WorkItemCloudState::Pulled,
        WorkItemCloudState::NoChanges,
        WorkItemCloudState::Closed,
    ]
    .into_iter()
    .find(|state| cloud_state_name(*state) == name)
}

/// An optional text field: absent is fine, a present value must be a string.
fn optional_text<'a>(
    map: &'a serde_json::Map<String, Value>,
    key: &str,
) -> Result<Option<&'a str>, ()> {
    match map.get(key) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text)),
        Some(_) => Err(()),
    }
}

/// Validates an optional persisted cloud record; malformed metadata is dropped (`None`), not the item.
#[must_use]
pub fn parse_work_item_cloud(value: &Value) -> Option<WorkItemCloud> {
    let map = value.as_object()?;
    let issue = map
        .get("issue")
        .and_then(json_integer)
        .filter(|issue| *issue >= 1)?;
    let non_empty = |key: &str| {
        map.get(key)
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
    };
    let (url, branch, repo) = (non_empty("url")?, non_empty("branch")?, non_empty("repo")?);
    let started_at = map
        .get("startedAt")
        .filter(|value| is_iso_string(value))?
        .as_str()?;
    let state = cloud_state_from_name(map.get("state")?.as_str()?)?;
    let summary = optional_text(map, "summary").ok()?;
    let log_url = optional_text(map, "logUrl").ok()?;
    let reason = optional_text(map, "reason").ok()?;
    let clip300 = |text: &str| utf16_slice(text, 0, Some(CLOUD_TEXT_MAX)).to_owned();
    Some(WorkItemCloud {
        issue,
        url: url.to_owned(),
        branch: branch.to_owned(),
        repo: repo.to_owned(),
        state,
        started_at: started_at.to_owned(),
        summary: summary.map(clip300),
        log_url: log_url.map(str::to_owned),
        reason: reason.map(clip300),
    })
}

/// Whether two chars are equal under a case-insensitive regex match.
fn same_letter(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

/// The length in chars of `pattern` matched case-insensitively at the start of `text`, or `None`.
/// A `.` in `wildcards` mode matches any char but a line terminator.
fn match_ci(text: &[char], pattern: &str, wildcards: bool) -> Option<usize> {
    let mut at = 0;
    for expected in pattern.chars() {
        let actual = *text.get(at)?;
        let ok = if wildcards && expected == '.' {
            !is_line_terminator(actual)
        } else {
            same_letter(actual, expected)
        };
        if !ok {
            return None;
        }
        at += 1;
    }
    Some(at)
}

fn is_space(ch: char) -> bool {
    is_js_space(ch) || is_line_terminator(ch)
}

fn skip_spaces(text: &[char], mut at: usize) -> usize {
    while text.get(at).is_some_and(|ch| is_space(*ch)) {
        at += 1;
    }
    at
}

/// `ISSUE_URL`: the first Issue link after either success label, as `(url, number)`.
fn find_issue_url(output: &str) -> Option<(String, String)> {
    let chars: Vec<char> = output.chars().collect();
    for start in 0..chars.len() {
        let rest = &chars[start..];
        let Some(label) = match_ci(rest, "LINK ISSUE:", false)
            .or_else(|| match_ci(rest, "DA KICH HOAT QUA GH CLI:", false))
        else {
            continue;
        };
        let url_start = skip_spaces(rest, label);
        let Some(prefix) = match_ci(&rest[url_start..], ISSUE_URL_PREFIX, false) else {
            continue;
        };
        let digits_start = url_start + prefix;
        let digits = rest[digits_start..]
            .iter()
            .take_while(|ch| ch.is_ascii_digit())
            .count();
        if digits == 0 {
            continue;
        }
        let url: String = rest[url_start..digits_start + digits].iter().collect();
        let number: String = rest[digits_start..digits_start + digits].iter().collect();
        return Some((url, number));
    }
    None
}

/// Reads the Issue link printed by either successful fast-handoff path.
///
/// # Errors
///
/// The refusal line of a failed run, its output, or a Vietnamese sentence naming what is missing.
pub fn parse_fast_handoff_result(result: &CommandResult) -> Result<FastHandoffIssue, String> {
    let output = format!("{}\n{}", result.stdout, result.stderr);
    if result.code != 0 {
        let refusal = split_lines(&output)
            .into_iter()
            .find(|line| {
                let chars: Vec<char> = line.chars().collect();
                (0..chars.len()).any(|at| match_ci(&chars[at..], "DUNG HANDOFF", false).is_some())
            })
            .map_or_default(js_trim);
        let message = [refusal, js_trim(&result.stderr), js_trim(&result.stdout)]
            .into_iter()
            .find(|text| !text.is_empty())
            .map_or_else(
                || format!("fast-handoff thoát với mã {}.", result.code),
                str::to_owned,
            );
        return Err(message);
    }
    let Some((url, number)) = find_issue_url(&output) else {
        return Err("fast-handoff thành công nhưng không tìm thấy URL Issue.".to_owned());
    };
    let issue = number
        .parse::<i64>()
        .map_err(|_| "fast-handoff thành công nhưng không tìm thấy URL Issue.".to_owned())?;
    Ok(FastHandoffIssue { issue, url })
}

/// `/^\\s*Log:\\s*(https?:\\/\\/\\S+)\\s*$/i` on one line: the link it names.
fn log_link(line: &str) -> Option<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut at = skip_spaces(&chars, 0);
    at += match_ci(&chars[at..], "Log:", false)?;
    at = skip_spaces(&chars, at);
    let scheme = match_ci(&chars[at..], "https://", false)
        .or_else(|| match_ci(&chars[at..], "http://", false))?;
    let end = at
        + scheme
        + chars[at + scheme..]
            .iter()
            .take_while(|ch| !is_space(**ch))
            .count();
    if end == at + scheme || skip_spaces(&chars, end) != chars.len() {
        return None;
    }
    Some(chars[at..end].iter().collect())
}

/// Reads the summary and optional Actions log from an OMP Orchestrator comment.
#[must_use]
pub fn parse_orchestrator_comment(body: &str) -> Option<OrchestratorComment> {
    let marker = body.find(ORCHESTRATOR_MARKER)?;
    let lines = split_lines(&body[marker + ORCHESTRATOR_MARKER.len()..]);
    let summary = lines
        .iter()
        .map(|line| js_trim(line))
        .find(|line| !line.is_empty())?;
    let log_url = lines.iter().find_map(|line| log_link(line));
    Some(OrchestratorComment {
        summary: summary.chars().take(CLOUD_TEXT_MAX).collect(),
        log_url,
    })
}

/// Distinguishes a valid comments array without a marker from malformed or failed API output.
#[must_use]
pub fn parse_orchestrator_comments(output: &str) -> OrchestratorComments {
    let Ok(Value::Array(comments)) = serde_json::from_str::<Value>(output) else {
        return OrchestratorComments::Malformed;
    };
    // `comments.flat(1)`: one level of nested pages is spread.
    let flat = comments.iter().flat_map(|comment| match comment {
        Value::Array(page) => page.iter().collect::<Vec<_>>(),
        other => vec![other],
    });
    for comment in flat {
        let Some(body) = comment.get("body").and_then(Value::as_str) else {
            continue;
        };
        if let Some(parsed) = parse_orchestrator_comment(body) {
            return OrchestratorComments::Found(parsed);
        }
    }
    OrchestratorComments::NoMarker
}

fn status_label(status: WorkItemStatus) -> &'static str {
    match status {
        WorkItemStatus::Queued => "đang chờ",
        WorkItemStatus::Running => "đang làm",
        WorkItemStatus::NeedsInput => "chờ người dùng",
        WorkItemStatus::Review => "đang kiểm tra",
        WorkItemStatus::Done => "đã xong",
        WorkItemStatus::Failed => "đang lỗi",
    }
}

/// The judge's reason when its verdict was a fail.
fn failed_verdict_reason(item: &WorkItem) -> Option<&str> {
    item.judge
        .as_ref()
        .filter(|judge| judge.verdict == Some(WorkItemJudgeVerdict::Fail))
        .and_then(|judge| judge.reason.as_deref())
}

fn done_when(item: &WorkItem) -> String {
    let acceptance = js_trim(item.acceptance.as_deref().unwrap_or(""));
    if acceptance.is_empty() {
        "việc được hoàn tất theo nội dung yêu cầu.".to_owned()
    } else {
        acceptance.to_owned()
    }
}

/// `/\\s+/g` to one space, then trimmed.
fn one_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_space = false;
    for ch in text.chars() {
        if is_space(ch) {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(ch);
            in_space = false;
        }
    }
    js_trim(&out).to_owned()
}

fn handoff_sections(item: &WorkItem) -> String {
    let verdict_reason = failed_verdict_reason(item).filter(|reason| !reason.is_empty());
    let next_step = item
        .delivery
        .as_ref()
        .map_or("chưa có bước tiếp theo", |delivery| {
            delivery.next_step.as_str()
        });
    let first_kept = item.history.len().saturating_sub(5);
    let mut history: Vec<String> = item.history[first_kept..]
        .iter()
        .map(|event| {
            let outcome = one_line(
                event
                    .message
                    .as_deref()
                    .unwrap_or(event_kind_name(event.kind)),
            )
            .replace('|', "\\|");
            format!(
                "| {} | {outcome} | {} |",
                event_kind_name(event.kind),
                event.at
            )
        })
        .collect();
    if history.is_empty() {
        history.push("| chưa có sự kiện | chưa có | chưa có |".to_owned());
    }
    let open_question = js_trim(item.reason.as_deref().unwrap_or(""));
    let mut lines: Vec<String> = vec![
        "## Mục tiêu".to_owned(),
        js_trim(&item.text).to_owned(),
        format!("Xong khi: {}", done_when(item)),
        String::new(),
        "## Trạng thái".to_owned(),
        format!("- Xong: {}", status_label(item.status)),
        format!(
            "- Đang dở: {}",
            verdict_reason.unwrap_or("không có lý do giám khảo chưa đạt")
        ),
        format!("- Tiếp theo: {next_step}"),
        String::new(),
        "## Đã thử".to_owned(),
        "| Cách | Kết quả | Vì sao / bằng chứng |".to_owned(),
        "|---|---|---|".to_owned(),
    ];
    lines.extend(history);
    lines.extend(
        [
            "",
            "## Ràng buộc đang có",
            "- không đổi (đã so)",
            "",
            "## Ràng buộc thay đổi lần này",
            "- không đổi (đã so)",
            "",
            "## Câu hỏi còn mở",
        ]
        .map(str::to_owned),
    );
    lines.push(format!(
        "- {}",
        if open_question.is_empty() {
            "không"
        } else {
            open_question
        }
    ));
    lines.join("\n")
}

/// `at.slice(0, 16).replace('T', ' ')`: the minute an update was written.
fn minute_of(at: &str) -> String {
    utf16_slice(at, 0, Some(16)).replacen('T', " ", 1)
}

fn handoff_metadata(item: &WorkItem, at: &str) -> String {
    let branch = item
        .worktree
        .as_ref()
        .map_or("không có", |worktree| worktree.branch.as_str());
    format!(
        "Cập nhật: {} · bởi: omp · nhánh: {branch} · OpenSpec: không có",
        minute_of(at)
    )
}

/// Writes a fresh handoff template (`existing` `None`), or appends a timestamped update without
/// discarding prior notes.
#[must_use]
pub fn update_cloud_handoff(existing: Option<&str>, item: &WorkItem, at: &str) -> String {
    let sections = handoff_sections(item);
    let metadata = handoff_metadata(item, at);
    match existing {
        None => format!(
            "# Handoff: {}\n{metadata}\n\n{sections}\n",
            utf16_slice(js_trim(&item.text), 0, Some(80))
        ),
        Some(existing) => format!(
            "{}\n\n## Cập nhật {} từ Agent Board\n\n{metadata}\n\n{sections}\n",
            existing.trim_end_matches(|ch: char| is_space(ch)),
            minute_of(at)
        ),
    }
}

/// `TodoPending`: the item's goal, acceptance, judge blocker, and delivery next step.
#[must_use]
pub fn cloud_todo_pending(item: &WorkItem) -> String {
    let mut lines = vec![
        js_trim(&item.text).to_owned(),
        format!("Xong khi: {}", done_when(item)),
    ];
    if let Some(reason) = failed_verdict_reason(item).filter(|reason| !reason.is_empty()) {
        lines.push(format!("Lý do giám khảo chưa đạt: {reason}"));
    }
    if let Some(delivery) = item
        .delivery
        .as_ref()
        .filter(|delivery| !delivery.next_step.is_empty())
    {
        lines.push(format!("Bước tiếp theo: {}", delivery.next_step));
    }
    lines.retain(|line| !line.is_empty());
    lines.join("\n")
}

/// Counts porcelain status rows; pulling may safely ignore only the tool's baseline file.
#[must_use]
pub fn count_uncommitted_files(status: &str, ignore_quality_baseline: bool) -> usize {
    split_lines(status)
        .into_iter()
        .filter(|line| {
            if js_trim(line).is_empty() {
                return false;
            }
            if !ignore_quality_baseline {
                return true;
            }
            let rest = utf16_slice(line, 3, None);
            let rest = rest.strip_prefix('"').unwrap_or(rest);
            let rest = rest.strip_suffix('"').unwrap_or(rest);
            let path = rest.split(" -> ").last().unwrap_or("").replace('\\', "/");
            path != ".ripwire_quality_baseline"
        })
        .count()
}

/// `/^\\s*[-*]\\s*\\**Repo mục tiêu\\**\\s*:\\s*(.+?)\\s*$/im` matched from `start`: the repo it names.
fn repo_line_at(chars: &[char], start: usize) -> Option<String> {
    let mut at = skip_spaces(chars, start);
    if !matches!(chars.get(at), Some('-' | '*')) {
        return None;
    }
    at = skip_spaces(chars, at + 1);
    while chars.get(at) == Some(&'*') {
        at += 1;
    }
    at += match_ci(&chars[at..], "Repo mục tiêu", false)?;
    while chars.get(at) == Some(&'*') {
        at += 1;
    }
    at = skip_spaces(chars, at);
    if chars.get(at) != Some(&':') {
        return None;
    }
    let colon_end = at + 1;
    let spaces_end = skip_spaces(chars, colon_end);
    // The lazy capture after a greedy \\s*: the rest of the line from the first non-space, trimmed;
    // with nothing left, the regex backs off into the spaces and captures one of them.
    if spaces_end < chars.len() {
        let line_end = (spaces_end..chars.len())
            .find(|at| is_line_terminator(chars[*at]))
            .unwrap_or(chars.len());
        let line: String = chars[spaces_end..line_end].iter().collect();
        return Some(js_trim(&line).to_owned());
    }
    (colon_end..spaces_end)
        .rev()
        .find(|at| !is_line_terminator(chars[*at]))
        .map(|at| chars[at].to_string())
}

/// The repo a handoff Issue body names, read the way the Node regex reads it.
fn repo_of_body(body: &str) -> Option<String> {
    let chars: Vec<char> = body.chars().collect();
    let line_starts = std::iter::once(0).chain(
        (0..chars.len())
            .filter(|at| is_line_terminator(chars[*at]))
            .map(|at| at + 1),
    );
    line_starts
        .filter(|start| *start <= chars.len())
        .find_map(|start| repo_line_at(&chars, start))
}

/// Parses `gh issue list` output and omits issues already attached to a board work item. `None`
/// when the output is not a JSON array.
#[must_use]
pub fn parse_open_cloud_issues<S: BuildHasher>(
    output: &str,
    linked_issues: &HashSet<i64, S>,
) -> Option<Vec<WorkItemCloudIssue>> {
    let Ok(Value::Array(listed)) = serde_json::from_str::<Value>(output) else {
        return None;
    };
    let issues = listed
        .iter()
        .filter_map(|value| {
            let map = value.as_object()?;
            let number = map
                .get("number")
                .and_then(json_integer)
                .filter(|number| !linked_issues.contains(number))?;
            let title = map
                .get("title")?
                .as_str()
                .filter(|title| title.starts_with("[Handoff]"))?;
            let url = map.get("url")?.as_str()?;
            let created_at = map.get("createdAt")?.as_str()?;
            Some(WorkItemCloudIssue {
                issue: number,
                title: title.to_owned(),
                url: url.to_owned(),
                created_at: created_at.to_owned(),
                state: WorkItemCloudIssueState::Running,
                repo: map
                    .get("body")
                    .and_then(Value::as_str)
                    .and_then(repo_of_body),
            })
        })
        .collect();
    Some(issues)
}

/// Whether git's output says the cloud branch is not on the remote.
#[must_use]
pub fn missing_cloud_branch(output: &str) -> bool {
    let chars: Vec<char> = output.chars().collect();
    (0..chars.len()).any(|at| {
        [
            "couldn.t find remote ref",
            "couldn.t find remote branch",
            "not our ref",
        ]
        .iter()
        .any(|pattern| match_ci(&chars[at..], pattern, true).is_some())
    })
}
