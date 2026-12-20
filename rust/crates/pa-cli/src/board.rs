//! `pixel-agents board`: the Agent Board for an agent in a terminal (task 3.10 c), a port of
//! `server/src/boardCli.ts` and `server/src/ledger/handoffFiles.ts`.
//!
//!   board status              who is working where, and the open work items
//!   board task                the work items that are this session's own
//!   board report <#n> <text>  write a progress note onto work item #n
//!   board handoff [#n]        print the handoff notes of work item #n's worktree, or of this one
//!
//! The session names itself by `HERDR_PANE_ID` and its working directory. The board's port and
//! token come from `~/.pixel-agents/server.json`; the token is sent to 127.0.0.1 only and never
//! printed. Every answer is read field by field before it is printed: a board without the agent
//! API answers with its web page.
//!
//! Scope: one command per process; nothing is kept.

use std::io::{Read as _, Write as _};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};

/// `BOARD_HELP`.
pub const BOARD_HELP: &str = "board: xem và báo cho Agent Board từ terminal.

  board status                  phiên nào đang làm gì ở đâu (kèm yêu cầu, cả phiên đang ngủ), và các việc chưa xong trên bảng
  board task                    việc trên bảng giao cho chính phiên này
  board report <#n> <nội dung>  ghi tiến độ vào lịch sử việc #n (không đổi trạng thái)
  board handoff [#n]            in file bàn giao của worktree việc #n (không có #n: worktree đang đứng)

Thêm --json để lấy dữ liệu thô (status, task, report).
Nhắn agent khác (chạy cả khi board tắt): lane send <mã|all> \"<nội dung>\"; tin của mình: lane msgs --me.";

/// A board without the agent API answers an unknown route with its web page: say to restart it.
const OLD_BOARD: &str =
    "Board đang chạy bản chưa có lệnh board, hoặc trả dữ liệu lạ: khởi động lại board.";
/// `HANDOFF_MAX_BYTES`: a handoff note is a page or two.
pub const HANDOFF_MAX_BYTES: u64 = 65_536;
/// A cloud run reports within hours: an older Issue with no summary is not "running".
const CLOUD_SILENT_AFTER_MS: i64 = 8 * 3_600_000;
/// Bound on one answer (the board's status call reads the session tree).
const ANSWER_TIMEOUT: Duration = Duration::from_secs(300);

/// What one `board` invocation asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// The help text.
    Help,
    /// `status` or `task`.
    Read {
        /// `status` or `task`.
        kind: &'static str,
        /// Print the raw answer.
        json: bool,
    },
    /// `report <#n> <text>`.
    Report {
        /// Print the raw answer.
        json: bool,
        /// The item reference.
        item: String,
        /// The note.
        text: String,
    },
    /// `handoff [#n]`.
    Handoff {
        /// The item reference, if any.
        item: Option<String>,
    },
    /// A usage error.
    Error(String),
}

/// `parseBoardArgs`.
#[must_use]
pub fn parse_args(argv: &[String]) -> Command {
    let json = argv.iter().any(|a| a == "--json");
    let rest: Vec<&String> = argv.iter().filter(|a| *a != "--json").collect();
    let Some(command) = rest.first() else {
        return Command::Help;
    };
    match command.as_str() {
        "help" | "--help" | "-h" => Command::Help,
        "status" => Command::Read {
            kind: "status",
            json,
        },
        "task" => Command::Read { kind: "task", json },
        "report" => {
            let item = rest.get(1);
            let text = rest
                .iter()
                .skip(2)
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(" ")
                .trim()
                .to_owned();
            match item {
                Some(item) if !text.is_empty() => Command::Report {
                    json,
                    item: (*item).clone(),
                    text,
                },
                _ => Command::Error("Cách dùng: board report <#n> <nội dung>".to_owned()),
            }
        }
        "handoff" => Command::Handoff {
            item: rest.get(1).map(|s| (*s).clone()),
        },
        other => Command::Error(format!("Không có lệnh \"{other}\".\n\n{BOARD_HELP}")),
    }
}

// ── Reading the board's answer ───────────────────────────────────

type Read<T> = Result<T, String>;

fn old_board<T>() -> Read<T> {
    Err(OLD_BOARD.to_owned())
}

fn text<'a>(record: &'a Value, field: &str) -> Option<&'a str> {
    record.get(field).and_then(Value::as_str)
}

fn need(record: &Value, field: &str) -> Read<String> {
    text(record, field)
        .map(str::to_owned)
        .ok_or_else(|| OLD_BOARD.to_owned())
}

/// A non-empty string field, as `optional` keeps it.
fn optional(record: &Value, field: &str) -> Option<String> {
    text(record, field)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

#[derive(Debug, Default)]
struct Caller {
    pane: Option<String>,
    cwd: Option<String>,
}

fn read_caller(value: &Value) -> Caller {
    let caller = value
        .get("caller")
        .filter(|c| c.is_object())
        .cloned()
        .unwrap_or_else(|| json!({}));
    Caller {
        pane: optional(&caller, "paneId"),
        cwd: optional(&caller, "cwd"),
    }
}

#[derive(Debug)]
struct Progress {
    done: f64,
    total: f64,
    current: Option<String>,
    blocked: Option<String>,
}

fn read_progress(value: &Value) -> Option<Progress> {
    let done = value.get("done")?.as_f64()?;
    let total = value.get("total")?.as_f64()?;
    (total > 0.0).then(|| Progress {
        done,
        total,
        current: optional(value, "current"),
        blocked: optional(value, "blocked"),
    })
}

#[derive(Debug)]
struct Session {
    agent: String,
    state: String,
    title: String,
    cwd: String,
    pane: Option<String>,
    progress: Option<Progress>,
    request: Option<String>,
    last_request: Option<String>,
    interrupted: Option<String>,
}

fn read_session(value: &Value) -> Read<Session> {
    if !value.is_object() {
        return old_board();
    }
    Ok(Session {
        agent: need(value, "agent")?,
        state: need(value, "state")?,
        title: need(value, "title")?,
        cwd: need(value, "cwd")?,
        pane: optional(value, "paneId"),
        progress: value.get("progress").and_then(read_progress),
        request: optional(value, "request"),
        last_request: optional(value, "lastRequest"),
        interrupted: optional(value, "interrupted"),
    })
}

const STATUS_LABELS: [(&str, &str); 6] = [
    ("queued", "Xếp hàng"),
    ("running", "Đang làm"),
    ("needs_input", "Chờ người dùng"),
    ("review", "Đang chấm"),
    ("done", "Xong"),
    ("failed", "Lỗi"),
];

const CLOUD_STATE_LABELS: [(&str, &str); 7] = [
    ("running", "đang chạy trên cloud"),
    ("finished", "xong trên cloud"),
    ("waiting_clean", "chờ worktree sạch"),
    ("diverged", "nhánh bị rẽ"),
    ("pulled", "đã kéo về"),
    ("no_changes", "không có thay đổi"),
    ("closed", "đã đóng"),
];

const DELIVERY_LABELS: [(&str, &str); 5] = [
    ("uncommitted", "CHƯA COMMIT"),
    ("no_commits", "chưa có commit"),
    ("branch", "chỉ trên nhánh"),
    ("staging", "đã lên staging, chưa main"),
    ("main", "đã vào main"),
];

fn label(labels: &[(&'static str, &'static str)], key: &str) -> Option<&'static str> {
    labels.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

#[derive(Debug)]
struct Cloud {
    issue: i64,
    url: String,
    state: String,
    summary: Option<String>,
    log_url: Option<String>,
    reason: Option<String>,
}

#[derive(Debug)]
struct Delivery {
    stage: String,
    next_step: String,
    checked_at: String,
}

#[derive(Debug)]
struct Item {
    sequence: f64,
    status: String,
    text: String,
    folder: String,
    assignee: String,
    reason: Option<String>,
    acceptance: Option<String>,
    repo: Option<String>,
    worktree: Option<(String, String)>,
    delivery: Option<Delivery>,
    history: Vec<(String, String)>,
    cloud: Option<Cloud>,
}

fn read_assignee(value: &Value) -> String {
    if !value.is_object() {
        return "?".to_owned();
    }
    match text(value, "kind").unwrap_or("?") {
        "herdr" => format!("pane {}", text(value, "paneId").unwrap_or("?")),
        "session" => format!("phiên {}", text(value, "sessionId").unwrap_or("?")),
        other => other.to_owned(),
    }
}

/// A positive integer issue number.
fn issue_number(value: &Value) -> Option<i64> {
    value.as_i64().filter(|n| *n >= 1)
}

fn read_cloud(value: &Value) -> Option<Cloud> {
    let issue = issue_number(value.get("issue")?)?;
    let url = text(value, "url")?.to_owned();
    let state = text(value, "state")
        .filter(|s| label(&CLOUD_STATE_LABELS, s).is_some())?
        .to_owned();
    Some(Cloud {
        issue,
        url,
        state,
        summary: optional(value, "summary"),
        log_url: optional(value, "logUrl"),
        reason: optional(value, "reason"),
    })
}

fn read_delivery(value: &Value) -> Option<Delivery> {
    Some(Delivery {
        stage: text(value, "stage")?.to_owned(),
        next_step: text(value, "nextStep")?.to_owned(),
        checked_at: text(value, "checkedAt")?.to_owned(),
    })
}

fn read_item(value: &Value) -> Read<Item> {
    if !value.is_object() {
        return old_board();
    }
    let Some(sequence) = value.get("sequence").and_then(Value::as_f64) else {
        return old_board();
    };
    let status = text(value, "status")
        .filter(|s| label(&STATUS_LABELS, s).is_some())
        .ok_or_else(|| OLD_BOARD.to_owned())?;
    let worktree = &value["worktree"];
    let worktree = match (text(worktree, "path"), text(worktree, "branch")) {
        (Some(path), Some(branch)) if value["worktreeRemoved"] != true => {
            Some((path.to_owned(), branch.to_owned()))
        }
        _ => None,
    };
    let history = value["history"].as_array().map_or_else(Vec::new, |events| {
        events
            .iter()
            .filter_map(|e| Some((text(e, "at")?.to_owned(), text(e, "message")?.to_owned())))
            .collect()
    });
    Ok(Item {
        sequence,
        status: status.to_owned(),
        text: need(value, "text")?,
        folder: need(value, "folder")?,
        assignee: read_assignee(&value["assignee"]),
        reason: optional(value, "reason"),
        acceptance: optional(value, "acceptance"),
        repo: optional(value, "repo"),
        worktree,
        delivery: read_delivery(&value["delivery"]),
        history,
        cloud: read_cloud(&value["cloud"]),
    })
}

#[derive(Debug)]
struct CloudIssue {
    issue: i64,
    title: String,
    url: String,
    created_at: String,
    state: String,
    repo: Option<String>,
    folder: String,
}

fn read_cloud_issue(value: &Value) -> Read<CloudIssue> {
    if !value.is_object() {
        return old_board();
    }
    let issue = value
        .get("issue")
        .and_then(issue_number)
        .ok_or_else(|| OLD_BOARD.to_owned())?;
    let state = text(value, "state")
        .filter(|s| *s == "running" || *s == "finished")
        .ok_or_else(|| OLD_BOARD.to_owned())?;
    Ok(CloudIssue {
        issue,
        title: need(value, "title")?,
        url: need(value, "url")?,
        created_at: need(value, "createdAt")?,
        state: state.to_owned(),
        repo: optional(value, "repo"),
        folder: need(value, "folder")?,
    })
}

fn read_list<T>(value: &Value, field: &str, read: fn(&Value) -> Read<T>) -> Read<Vec<T>> {
    let Some(list) = value.get(field).and_then(Value::as_array) else {
        return old_board();
    };
    list.iter().map(read).collect()
}

fn read_optional_list<T>(value: &Value, field: &str, read: fn(&Value) -> Read<T>) -> Read<Vec<T>> {
    match value.get(field).and_then(Value::as_array) {
        Some(list) => list.iter().map(read).collect(),
        None => Ok(Vec::new()),
    }
}

#[derive(Debug)]
struct Status {
    caller: Caller,
    you: Option<Session>,
    sessions: Vec<Session>,
    work_items: Vec<Item>,
    undelivered: Vec<Item>,
    cloud_issues: Vec<CloudIssue>,
    risks: Option<(u64, u64)>,
    collisions: Option<(u64, u64, bool)>,
}

fn read_status(value: &Value) -> Read<Status> {
    let you = match value.get("you") {
        Some(you) => Some(read_session(you)?),
        None => None,
    };
    let counts = &value["guardRiskCounts"];
    let risks = match (counts["red"].as_u64(), counts["yellow"].as_u64()) {
        (Some(red), Some(yellow)) => Some((red, yellow)),
        _ => None,
    };
    let c = &value["branchCollisions"];
    let collisions = match (
        c["pairs"].as_u64(),
        c["conflicts"].as_u64(),
        c["pending"].as_bool(),
    ) {
        (Some(pairs), Some(conflicts), Some(pending)) => Some((pairs, conflicts, pending)),
        _ => None,
    };
    Ok(Status {
        caller: read_caller(value),
        you,
        sessions: read_list(value, "sessions", read_session)?,
        work_items: read_list(value, "workItems", read_item)?,
        undelivered: read_optional_list(value, "undelivered", read_item)?,
        cloud_issues: read_optional_list(value, "cloudIssues", read_cloud_issue)?,
        risks,
        collisions,
    })
}

// ── Printing ─────────────────────────────────────────────────────

/// `clip`: one line, at most `max` characters.
fn clip(value: &str, max: usize) -> String {
    let line = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= max {
        return line;
    }
    let head: String = line.chars().take(max.saturating_sub(1)).collect();
    format!("{head}…")
}

fn number(n: f64) -> String {
    // JS prints whole numbers without a fraction.
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{n:.0}")
    } else {
        n.to_string()
    }
}

fn progress_text(progress: Option<&Progress>) -> String {
    let Some(p) = progress else {
        return String::new();
    };
    let percent = (p.done.min(p.total) / p.total * 100.0).round();
    let tail = match (&p.blocked, &p.current) {
        (Some(blocked), _) => format!(" · KẸT: {}", clip(blocked, 160)),
        (None, Some(current)) => format!(" · đang: {}", clip(current, 100)),
        _ => String::new(),
    };
    format!(
        " · {}/{} ({}%){tail}",
        number(p.done),
        number(p.total),
        number(percent)
    )
}

fn request_text(session: &Session) -> String {
    let parts: Vec<String> = [
        session
            .request
            .as_ref()
            .map(|r| format!("Yêu cầu: {}", clip(r, 140))),
        session
            .last_request
            .as_ref()
            .map(|r| format!("Gần nhất: {}", clip(r, 140))),
    ]
    .into_iter()
    .flatten()
    .collect();
    if parts.is_empty() {
        String::new()
    } else {
        format!("\n      {}", parts.join(" · "))
    }
}

fn session_line(s: &Session) -> String {
    let pane = s
        .pane
        .as_ref()
        .map_or_else(String::new, |p| format!(" [{p}]"));
    let cut = s
        .interrupted
        .as_ref()
        .map_or_else(String::new, |i| format!(" · BỊ NGẮT: {}", clip(i, 160)));
    format!(
        "  {}{pane} · {} · {} · {}{}{cut}{}",
        s.agent,
        s.state,
        clip(&s.title, 80),
        s.cwd,
        progress_text(s.progress.as_ref()),
        request_text(s)
    )
}

fn status_label(status: &str) -> &'static str {
    label(&STATUS_LABELS, status).unwrap_or("?")
}

fn item_line(item: &Item) -> String {
    let cloud = item.cloud.as_ref().map_or_else(String::new, |c| {
        format!(
            " · cloud #{} [{}]",
            c.issue,
            label(&CLOUD_STATE_LABELS, &c.state).unwrap_or("?")
        )
    });
    let reason = item
        .reason
        .as_ref()
        .map_or_else(String::new, |r| format!(" · {}", clip(r, 140)));
    format!(
        "  #{} [{}] {} → {}{cloud}{reason}",
        number(item.sequence),
        status_label(&item.status),
        clip(&item.text, 100),
        item.assignee
    )
}

fn caller_text(caller: &Caller) -> String {
    let parts: Vec<String> = [
        caller.pane.as_ref().map(|p| format!("pane {p}")),
        caller.cwd.clone(),
    ]
    .into_iter()
    .flatten()
    .collect();
    if parts.is_empty() {
        "không rõ".to_owned()
    } else {
        parts.join(" · ")
    }
}

fn first_chars(value: &str, n: usize) -> String {
    value.chars().take(n).collect()
}

fn delivery_text(item: &Item) -> String {
    let Some(d) = &item.delivery else {
        return String::new();
    };
    format!(
        "{} (kiểm {}) · Tiếp theo: {}",
        label(&DELIVERY_LABELS, &d.stage).unwrap_or(&d.stage),
        first_chars(&d.checked_at, 16).replacen('T', " ", 1),
        d.next_step
    )
}

/// Milliseconds since the epoch of an ISO-8601 UTC time (`Date.parse` of what the board sends).
fn parse_iso_ms(value: &str) -> Option<i64> {
    let v = value.as_bytes();
    let digits = |from: usize, len: usize| -> Option<i64> {
        let s = value.get(from..from + len)?;
        s.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| s.parse().ok())?
    };
    if v.len() < 19 || v[4] != b'-' || v[7] != b'-' || v[10] != b'T' {
        return None;
    }
    let (y, m, d) = (digits(0, 4)?, digits(5, 2)?, digits(8, 2)?);
    let (hh, mm, ss) = (digits(11, 2)?, digits(14, 2)?, digits(17, 2)?);
    let rest = &value[19..];
    let (millis, zone) = match rest.strip_prefix('.') {
        Some(fraction) => {
            let end = fraction
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(fraction.len());
            let ms = format!("{:0<3}", &fraction[..end.min(3)])
                .parse::<i64>()
                .ok()?;
            (ms, &fraction[end..])
        }
        None => (0, rest),
    };
    if zone != "Z" || !(1..=12).contains(&m) {
        return None;
    }
    // Days from the civil date (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(((days * 24 + hh) * 60 + mm) * 60_000 + ss * 1000 + millis)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn cloud_issue_label(issue: &CloudIssue, now: i64) -> &'static str {
    if issue.state == "running"
        && parse_iso_ms(&issue.created_at)
            .is_some_and(|created| now - created > CLOUD_SILENT_AFTER_MS)
    {
        return "chưa có tổng kết sau 8 giờ: xem Issue";
    }
    label(&CLOUD_STATE_LABELS, &issue.state).unwrap_or("?")
}

fn format_status(answer: &Status) -> String {
    let you = answer.you.as_ref().map_or_else(String::new, |y| {
        format!(" · {} \"{}\"", y.agent, clip(&y.title, 60))
    });
    let mut lines = vec![
        format!("Bạn: {}{you}", caller_text(&answer.caller)),
        String::new(),
    ];
    if let Some((red, yellow)) = answer.risks {
        lines.push(format!("Rủi ro mất code: {red} đỏ · {yellow} vàng."));
    }
    if let Some((pairs, conflicts, pending)) = answer.collisions {
        lines.push(if pending {
            format!("Nhánh đụng nhau: đang phân tích ({pairs} cặp gần nhất · {conflicts} xung đột thật).")
        } else {
            format!("Nhánh đụng nhau: {pairs} cặp chạm tệp · {conflicts} xung đột thật.")
        });
    }
    let cut = answer
        .sessions
        .iter()
        .filter(|s| s.interrupted.is_some())
        .count();
    let cut_text = if cut == 0 {
        String::new()
    } else {
        format!(", {cut} bị ngắt giữa chừng")
    };
    lines.push(format!(
        "Phiên đang chạy ({}{cut_text}):",
        answer.sessions.len()
    ));
    if answer.sessions.is_empty() {
        lines.push("  (không có)".to_owned());
    }
    lines.extend(answer.sessions.iter().map(session_line));
    lines.push(String::new());
    lines.push(format!(
        "Việc chưa xong trên bảng ({}):",
        answer.work_items.len()
    ));
    if answer.work_items.is_empty() {
        lines.push("  (không có)".to_owned());
    }
    lines.extend(answer.work_items.iter().map(item_line));
    if !answer.undelivered.is_empty() {
        lines.push(String::new());
        lines.push(format!(
            "Việc xong nhưng chưa vào main ({}):",
            answer.undelivered.len()
        ));
        lines.extend(
            answer
                .undelivered
                .iter()
                .map(|i| format!("{}\n      {}", item_line(i), delivery_text(i))),
        );
    }
    if !answer.cloud_issues.is_empty() {
        lines.push(String::new());
        lines.push(format!(
            "Issue [Handoff] ngoài board ({}):",
            answer.cloud_issues.len()
        ));
        let now = now_ms();
        lines.extend(answer.cloud_issues.iter().map(|issue| {
            let repo = issue
                .repo
                .as_ref()
                .map_or_else(String::new, |r| format!(" · {r}"));
            format!(
                "  #{} [{}] {} · {}{repo}\n      {}",
                issue.issue,
                cloud_issue_label(issue, now),
                clip(&issue.title, 100),
                issue.folder,
                issue.url
            )
        }));
    }
    lines.join("\n")
}

fn task_block(item: &Item) -> String {
    let mut lines = vec![
        format!(
            "#{} · {} · {}",
            number(item.sequence),
            status_label(&item.status),
            item.folder
        ),
        format!("Việc: {}", item.text.trim()),
    ];
    let mut push = |prefix: &str, value: &Option<String>| {
        if let Some(value) = value {
            lines.push(format!("{prefix}{value}"));
        }
    };
    push("Xong khi: ", &item.acceptance);
    push("Repo: ", &item.repo);
    if let Some((path, branch)) = &item.worktree {
        lines.push(format!("Worktree: {path} (nhánh {branch})"));
    }
    if item.delivery.is_some() {
        lines.push(format!("Giao hàng: {}", delivery_text(item)));
    }
    if let Some(reason) = &item.reason {
        lines.push(format!("Lý do/chặn: {reason}"));
    }
    if let Some(c) = &item.cloud {
        lines.push(format!(
            "Cloud: Issue #{} [{}] {}",
            c.issue,
            label(&CLOUD_STATE_LABELS, &c.state).unwrap_or("?"),
            c.url
        ));
        for (prefix, value) in [
            ("Cloud kết quả: ", &c.summary),
            ("Cloud log: ", &c.log_url),
            ("Cloud chặn: ", &c.reason),
        ] {
            if let Some(value) = value {
                lines.push(format!("{prefix}{value}"));
            }
        }
    }
    let recent = &item.history[item.history.len().saturating_sub(6)..];
    if !recent.is_empty() {
        lines.push("Lịch sử gần đây:".to_owned());
        lines.extend(recent.iter().map(|(at, message)| {
            format!(
                "  {} {}",
                first_chars(at, 16).replacen('T', " ", 1),
                clip(message, 200)
            )
        }));
    }
    lines.push(format!(
        "Báo tiến độ: board report #{} \"<nội dung>\"",
        number(item.sequence)
    ));
    lines.join("\n")
}

fn format_task(caller: &Caller, items: &[Item]) -> String {
    if items.is_empty() {
        return format!(
            "Không có việc nào trên bảng giao cho phiên này ({}).",
            caller_text(caller)
        );
    }
    items
        .iter()
        .map(task_block)
        .collect::<Vec<_>>()
        .join("\n\n")
}

// ── Handoff files ────────────────────────────────────────────────

/// One handoff note (`HandoffFile`).
#[derive(Debug)]
pub struct HandoffFile {
    /// Relative to the worktree, with forward slashes.
    pub path: String,
    /// Last change, ms since the epoch.
    pub modified_ms: i64,
    /// The first `HANDOFF_MAX_BYTES` bytes.
    pub text: String,
    /// The file is longer than `HANDOFF_MAX_BYTES`.
    pub truncated: bool,
}

/// `readHandoffFiles`: root `HANDOFF.md` first, then `openspec/changes/<id>/handoff.md` of every change not
/// archived. Unreadable files are skipped.
#[must_use]
pub fn read_handoff_files(worktree: &Path) -> Vec<HandoffFile> {
    let mut candidates = vec![(worktree.join("HANDOFF.md"), "HANDOFF.md".to_owned())];
    if let Ok(entries) = std::fs::read_dir(worktree.join("openspec").join("changes")) {
        let mut changes: Vec<String> = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|name| name != "archive")
            .collect();
        changes.sort();
        for name in changes {
            let file = worktree
                .join("openspec")
                .join("changes")
                .join(&name)
                .join("handoff.md");
            candidates.push((file, format!("openspec/changes/{name}/handoff.md")));
        }
    }
    candidates
        .into_iter()
        .filter_map(|(file, path)| read_one(&file, path))
        .collect()
}

fn read_one(file: &Path, path: String) -> Option<HandoffFile> {
    let handle = std::fs::File::open(file).ok()?;
    let meta = handle.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    handle
        .take(HANDOFF_MAX_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    let modified_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0));
    Some(HandoffFile {
        path,
        modified_ms,
        text: String::from_utf8_lossy(&bytes).into_owned(),
        truncated: meta.len() > HANDOFF_MAX_BYTES,
    })
}

/// The file time as `dd/mm/yyyy hh:mm:ss UTC` (Node prints the local time; Rust's std has no zone).
fn utc_text(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{:02}:{:02}:{:02} {d:02}/{m:02}/{y} UTC",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// `formatHandoff`.
#[must_use]
pub fn format_handoff(worktree: &Path, files: &[HandoffFile]) -> String {
    if files.is_empty() {
        return format!(
            "Không có file bàn giao trong {} (HANDOFF.md hoặc openspec/changes/<id>/handoff.md).\nMẫu: ~/.omp/agent/skills/git-worktree-lanes/handoff-template.md",
            worktree.display()
        );
    }
    files
        .iter()
        .map(|file| {
            let cut = if file.truncated {
                format!("\n… (cắt ở {} KB đầu)", HANDOFF_MAX_BYTES / 1024)
            } else {
                String::new()
            };
            let shown: PathBuf = file
                .path
                .split('/')
                .fold(worktree.to_path_buf(), |p, part| p.join(part));
            format!(
                "── {} · sửa {} ──\n{}{cut}",
                shown.display(),
                utc_text(file.modified_ms),
                file.text.trim_end()
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The nearest folder from `cwd` up that holds `.git` (a worktree has a `.git` file); else `cwd`.
fn worktree_root(cwd: &Path) -> PathBuf {
    cwd.ancestors()
        .find(|dir| dir.join(".git").exists())
        .map_or_else(|| cwd.to_path_buf(), Path::to_path_buf)
}

// ── Talking to the board ─────────────────────────────────────────

struct Server {
    port: u16,
    token: String,
}

fn read_server(home: &Path) -> Read<Server> {
    let file = home.join(".pixel-agents").join("server.json");
    let parsed: Value = std::fs::read(&file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or_else(|| format!("Board chưa chạy (không đọc được {}).", file.display()))?;
    match (
        parsed["port"].as_u64().and_then(|p| u16::try_from(p).ok()),
        parsed["token"].as_str(),
    ) {
        (Some(port), Some(token)) => Ok(Server {
            port,
            token: token.to_owned(),
        }),
        _ => Err(format!("{} thiếu port hoặc token.", file.display())),
    }
}

/// `URLSearchParams.toString()` of one value.
fn form_encode(value: &str) -> String {
    value
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => {
                char::from(b).to_string()
            }
            b' ' => "+".to_owned(),
            other => format!("%{other:02X}"),
        })
        .collect()
}

fn query(fields: &[(&str, &str)]) -> String {
    fields
        .iter()
        .map(|(k, v)| format!("{}={}", form_encode(k), form_encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

/// The body of a chunked HTTP/1.1 answer.
fn dechunk(mut body: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let line_end = body.windows(2).position(|w| w == b"\r\n")?;
        let size_text = std::str::from_utf8(&body[..line_end]).ok()?;
        let size = usize::from_str_radix(size_text.split(';').next()?.trim(), 16).ok()?;
        body = &body[line_end + 2..];
        if size == 0 {
            return Some(out);
        }
        out.extend_from_slice(body.get(..size)?);
        body = body.get(size + 2..)?;
    }
}

/// One HTTP/1.1 exchange with the board on 127.0.0.1: the status and the body.
fn exchange(
    server: &Server,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> std::io::Result<(u16, Vec<u8>)> {
    let mut stream = TcpStream::connect(("127.0.0.1", server.port))?;
    stream.set_read_timeout(Some(ANSWER_TIMEOUT))?;
    let body = body.unwrap_or_default();
    let request = format!(
        "{method} /api/agent/{path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nAccept: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        server.port,
        server.token,
        body.len()
    );
    stream.write_all(request.as_bytes())?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw)?;
    let invalid = || std::io::Error::new(std::io::ErrorKind::InvalidData, "bad answer");
    let head_end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(invalid)?;
    let head = String::from_utf8_lossy(&raw[..head_end]).to_ascii_lowercase();
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(invalid)?;
    let payload = &raw[head_end + 4..];
    let chunked = head
        .lines()
        .any(|l| l.starts_with("transfer-encoding:") && l.contains("chunked"));
    let payload = if chunked {
        dechunk(payload).ok_or_else(invalid)?
    } else {
        payload.to_vec()
    };
    Ok((status, payload))
}

/// `call`: the parsed answer, or the board's error text.
fn call(server: &Server, method: &str, path: &str, body: Option<&str>) -> Read<(Value, String)> {
    let (status, payload) = exchange(server, method, path, body).map_err(|_| {
        format!(
            "Không kết nối được board ở cổng {}: board có đang chạy không?",
            server.port
        )
    })?;
    let text = String::from_utf8_lossy(&payload).into_owned();
    let parsed: Option<Value> = serde_json::from_str(&text).ok();
    if !(200..300).contains(&status) {
        let error = parsed
            .as_ref()
            .and_then(|v| v["error"].as_str())
            .map(str::to_owned);
        return Err(error.unwrap_or_else(|| format!("Board trả lỗi {status}.")));
    }
    Ok((parsed.unwrap_or(Value::Null), text))
}

/// `JSON.stringify(answer, null, 2)` of the answer as received (key order kept).
fn pretty(raw: &str) -> String {
    let mut out = String::new();
    let mut depth = 0_usize;
    let (mut in_string, mut escaped) = (false, false);
    let mut chars = raw.trim().chars().peekable();
    let newline = |out: &mut String, depth: usize| {
        out.push('\n');
        out.push_str(&"  ".repeat(depth));
    };
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            match (escaped, c) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => in_string = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => {
                in_string = true;
                out.push(c);
            }
            '{' | '[' => {
                let close = if c == '{' { '}' } else { ']' };
                while chars.peek().is_some_and(|n| n.is_whitespace()) {
                    chars.next();
                }
                if chars.peek() == Some(&close) {
                    chars.next();
                    out.push(c);
                    out.push(close);
                } else {
                    depth += 1;
                    out.push(c);
                    newline(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                newline(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(c);
                newline(&mut out, depth);
            }
            ':' => out.push_str(": "),
            c if c.is_whitespace() => {}
            c => out.push(c),
        }
    }
    out
}

/// `runBoard`: what the command prints, or the message it fails with.
///
/// # Errors
/// A usage error, an unreachable board, or the board's refusal.
pub fn run(argv: &[String], pane: Option<&str>, cwd: &Path, home: &Path) -> Read<String> {
    let command = parse_args(argv);
    let item = match &command {
        Command::Help => return Ok(BOARD_HELP.to_owned()),
        Command::Error(message) => return Err(message.clone()),
        Command::Handoff { item: None } => {
            let root = worktree_root(cwd);
            return Ok(format_handoff(&root, &read_handoff_files(&root)));
        }
        Command::Handoff { item: Some(item) } => Some(item.clone()),
        _ => None,
    };
    let server = read_server(home)?;
    let cwd_text = cwd.to_string_lossy().into_owned();
    let mut caller: Vec<(&str, &str)> = vec![("cwd", &cwd_text)];
    if let Some(pane) = pane.filter(|p| !p.is_empty()) {
        caller.push(("pane", pane));
    }
    if let Some(item) = item {
        return handoff_of(&server, &caller, &item);
    }
    match command {
        Command::Report { json, item, text } => {
            let mut body = Map::new();
            body.insert("item".to_owned(), json!(item));
            body.insert("text".to_owned(), json!(text));
            for (key, value) in &caller {
                body.insert((*key).to_owned(), json!(value));
            }
            let (answer, raw) = call(
                &server,
                "POST",
                "report",
                Some(&Value::Object(body).to_string()),
            )?;
            let (Some(sequence), Some(folder)) =
                (answer["item"].as_f64(), answer["folder"].as_str())
            else {
                return old_board();
            };
            Ok(if json {
                pretty(&raw)
            } else {
                format!("Đã ghi vào lịch sử việc #{} ({folder}).", number(sequence))
            })
        }
        Command::Read { kind, json } => {
            let (answer, raw) = call(&server, "GET", &format!("{kind}?{}", query(&caller)), None)?;
            let printed = if kind == "status" {
                format_status(&read_status(&answer)?)
            } else {
                format_task(
                    &read_caller(&answer),
                    &read_list(&answer, "items", read_item)?,
                )
            };
            Ok(if json { pretty(&raw) } else { printed })
        }
        _ => old_board(),
    }
}

/// `board handoff #n`: the handoff notes of an open item's worktree.
fn handoff_of(server: &Server, caller: &[(&str, &str)], item: &str) -> Read<String> {
    let wanted: Option<f64> = item.strip_prefix('#').unwrap_or(item).trim().parse().ok();
    let (answer, _) = call(server, "GET", &format!("status?{}", query(caller)), None)?;
    let status = read_status(&answer)?;
    let found = status
        .work_items
        .iter()
        .find(|i| Some(i.sequence) == wanted);
    let Some(found) = found else {
        return Err(format!(
            "Không thấy việc {item} trong các việc chưa xong trên bảng."
        ));
    };
    let Some((path, _)) = &found.worktree else {
        return Err(format!(
            "Việc #{} chưa có worktree.",
            number(found.sequence)
        ));
    };
    Ok(format_handoff(
        Path::new(path),
        &read_handoff_files(Path::new(path)),
    ))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn arguments_parse_as_node_does() {
        assert_eq!(parse_args(&args(&[])), Command::Help);
        assert_eq!(
            parse_args(&args(&["status", "--json"])),
            Command::Read {
                kind: "status",
                json: true
            }
        );
        assert_eq!(
            parse_args(&args(&["report", "#3", "xong", " phần", "--json"])),
            Command::Report {
                json: true,
                item: "#3".to_owned(),
                text: "xong  phần".to_owned()
            }
        );
        assert_eq!(
            parse_args(&args(&["report", "#3"])),
            Command::Error("Cách dùng: board report <#n> <nội dung>".to_owned())
        );
        assert_eq!(
            parse_args(&args(&["handoff", "#2"])),
            Command::Handoff {
                item: Some("#2".to_owned())
            }
        );
        assert!(
            matches!(parse_args(&args(&["nope"])), Command::Error(m) if m.starts_with("Không có lệnh \"nope\"."))
        );
    }

    #[test]
    fn a_status_answer_prints_its_sections() {
        let answer = json!({
            "caller": { "paneId": "w1:p1", "cwd": "C:/w" },
            "sessions": [{ "agent": "omp", "state": "running", "title": "Main", "cwd": "C:/w", "progress": { "done": 1, "total": 3, "current": "x" } }],
            "workItems": [{ "sequence": 4, "status": "running", "text": "do it", "folder": "C:/w", "assignee": { "kind": "herdr", "paneId": "w1:p1" }, "history": [] }],
            "undelivered": [], "cloudIssues": [],
            "guardRiskCounts": { "red": 1, "yellow": 2 },
            "branchCollisions": { "pairs": 0, "conflicts": 0, "pending": true, "analyses": [] },
        });
        let printed = format_status(&read_status(&answer).unwrap());
        assert_eq!(
            printed,
            "Bạn: pane w1:p1 · C:/w\n\nRủi ro mất code: 1 đỏ · 2 vàng.\nNhánh đụng nhau: đang phân tích (0 cặp gần nhất · 0 xung đột thật).\nPhiên đang chạy (1):\n  omp · running · Main · C:/w · 1/3 (33%) · đang: x\n\nViệc chưa xong trên bảng (1):\n  #4 [Đang làm] do it → pane w1:p1"
        );
        assert_eq!(read_status(&json!("<html>")).unwrap_err(), OLD_BOARD);
    }

    #[test]
    fn pretty_keeps_the_answers_key_order() {
        assert_eq!(
            pretty(r#"{"b":[1,{"x":"a,b"}],"a":{},"c":[]}"#),
            "{\n  \"b\": [\n    1,\n    {\n      \"x\": \"a,b\"\n    }\n  ],\n  \"a\": {},\n  \"c\": []\n}"
        );
    }

    #[test]
    fn times_and_queries_match_node() {
        assert_eq!(parse_iso_ms("1970-01-02T00:00:00.5Z"), Some(86_400_500));
        assert_eq!(
            parse_iso_ms("2026-12-20T10:00:00.000Z"),
            Some(1_797_760_800_000)
        );
        assert_eq!(utc_text(1_797_760_800_000), "10:00:00 20/12/2026 UTC");
        assert_eq!(
            query(&[("cwd", "C:\\w x"), ("pane", "w1:p1")]),
            "cwd=C%3A%5Cw+x&pane=w1%3Ap1"
        );
    }

    /// The CLI against a fake board on loopback: the token goes in the header, the caller in the
    /// query, a chunked answer is read whole, a refusal prints the board's error.
    #[test]
    fn the_cli_talks_to_the_board_in_server_json() {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let home = std::env::temp_dir().join(format!("pa-board-home-{}", std::process::id()));
        std::fs::create_dir_all(home.join(".pixel-agents")).unwrap();
        std::fs::write(
            home.join(".pixel-agents/server.json"),
            format!("{{\"port\":{port},\"token\":\"tok-1\"}}"),
        )
        .unwrap();
        let server = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for answer in [
                "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\nb\r\n{\"caller\":{\r\n6\r\n},\"ite\r\n7\r\nms\":[]}\r\n0\r\n\r\n",
                "HTTP/1.1 404 Not Found\r\nconnection: close\r\n\r\n{\"error\":\"Không có việc\"}",
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0_u8; 4096];
                let n = stream.read(&mut buf).unwrap();
                seen.push(String::from_utf8_lossy(&buf[..n]).into_owned());
                stream.write_all(answer.as_bytes()).unwrap();
            }
            seen
        });
        let cwd = Path::new("C:/w x");
        assert_eq!(
            run(&args(&["task"]), Some("w1:p1"), cwd, &home).unwrap(),
            "Không có việc nào trên bảng giao cho phiên này (không rõ)."
        );
        assert_eq!(
            run(&args(&["report", "#1", "hi"]), None, cwd, &home).unwrap_err(),
            "Không có việc"
        );
        let seen = server.join().unwrap();
        assert!(
            seen[0].starts_with("GET /api/agent/task?cwd=C%3A%2Fw+x&pane=w1%3Ap1 HTTP/1.1\r\n"),
            "{}",
            seen[0]
        );
        assert!(seen[0].contains("Authorization: Bearer tok-1\r\n"));
        assert!(seen[1].starts_with("POST /api/agent/report "));
        assert!(
            seen[1].ends_with(r##"{"cwd":"C:/w x","item":"#1","text":"hi"}"##),
            "{}",
            seen[1]
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn handoff_files_are_read_root_first_and_skip_archive() {
        let dir = std::env::temp_dir().join(format!("pa-board-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("openspec/changes/b-change")).unwrap();
        std::fs::create_dir_all(dir.join("openspec/changes/archive")).unwrap();
        std::fs::write(dir.join("HANDOFF.md"), "root\n").unwrap();
        std::fs::write(
            dir.join("openspec/changes/b-change/handoff.md"),
            "x".repeat(70_000),
        )
        .unwrap();
        std::fs::write(dir.join("openspec/changes/archive/handoff.md"), "old").unwrap();
        let files = read_handoff_files(&dir);
        assert_eq!(
            files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
            ["HANDOFF.md", "openspec/changes/b-change/handoff.md"]
        );
        assert!(files[1].truncated);
        assert_eq!(files[1].text.len(), 65_536);
        assert!(format_handoff(&dir, &files).contains("… (cắt ở 64 KB đầu)"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
