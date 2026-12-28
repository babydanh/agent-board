//! The fixed fields of a hand-over down and of a report up, and what is sent back when one is
//! missing.

use std::path::Path;

use crate::plan;

/// What every report of work with criteria names.
const REPORT: [&str; 3] = ["Đã làm", "Đã kiểm", "Còn lại"];
/// Times a plan is sent back before it is shown as it is.
pub(super) const MAX_SENT_BACK: u8 = 2;
/// Written for a part that no command can prove.
const NO_CHECK: &str = "không";

/// The command of a part; empty when it says there is none.
pub(super) fn command(check: &str) -> String {
    if check.trim().eq_ignore_ascii_case(NO_CHECK) {
        return String::new();
    }
    check.to_owned()
}

/// The check as it is run by one that stands in `folder`: without going there first.
#[must_use]
pub fn from_folder(check: &str, folder: &str) -> String {
    let folder = Path::new(folder);
    let there = check.trim().strip_prefix("cd ");
    let there = there.and_then(|rest| rest.split_once("&&"));
    match there {
        Some((dir, rest)) => {
            let dir = dir.trim().trim_matches(['"', '\'']).trim_end_matches('/');
            let own = !dir.is_empty() && folder.ends_with(dir.trim_start_matches("./"));
            if own { rest.trim() } else { check }.to_owned()
        }
        None => check.to_owned(),
    }
}

/// What to say to a planner whose parts for workers lack a field.
pub(super) fn lacking(entries: &[plan::Entry]) -> Option<String> {
    let short = entries.iter().filter(|entry| !entry.to.is_empty());
    let lines: Vec<String> = short
        .filter_map(|entry| {
            let fields = [
                ("task", &entry.task),
                ("done", &entry.done),
                ("check", &entry.check),
            ];
            let missing: Vec<&str> = fields
                .iter()
                .filter(|(_, value)| value.trim().is_empty())
                .map(|(name, _)| *name)
                .collect();
            let words = format!("phần {} thiếu {}", entry.id, missing.join(", "));
            (!missing.is_empty()).then_some(words)
        })
        .collect();
    (!lines.is_empty()).then(|| {
        format!(
            "(App) Kế hoạch chưa được nhận: {}. In lại cả kế hoạch, mỗi phần có \"to\" đủ \
             \"task\", \"done\" (khi nào tính là xong) và \"check\" (đúng một lệnh trên \
             một dòng, tối đa {} ký tự, hoặc \"{NO_CHECK}\").",
            lines.join("; "),
            plan::MAX_CHECK
        )
    })
}

/// What to say to a worker whose report lacks a field.
pub(super) fn report_lacks(report: &str) -> Option<String> {
    // Bold or a heading is the same field.
    let said = report.to_lowercase().replace(['*', '#'], "");
    let missing: Vec<&str> = REPORT
        .iter()
        .filter(|field| !said.contains(&format!("{}:", field.to_lowercase())))
        .copied()
        .collect();
    (!missing.is_empty()).then(|| {
        format!(
            "(App) Báo cáo thiếu mục {}. Viết lại báo cáo đủ ba dòng đầu mục: {}.",
            missing.join(", "),
            REPORT.map(|field| format!("\"{field}:\"")).join(", ")
        )
    })
}

/// What to say to a worker whose check the app has not seen run.
pub(super) fn check_unseen(check: &str) -> String {
    format!(
        "(App) Chưa thấy lệnh kiểm chạy. Chạy đúng nguyên lệnh này, một mình nó trong một lần \
         gọi, không nối thêm gì sau nó: {check}\nRồi viết lại báo cáo đủ ba dòng đầu mục: {}.",
        REPORT.map(|field| format!("\"{field}:\"")).join(", ")
    )
}

/// What a worker is told of its work: the task, then when it counts as done.
pub(super) fn hand_over(task: &str, done: &str, check: &str) -> String {
    let check = if check.is_empty() {
        NO_CHECK.to_owned()
    } else {
        format!(
            "{check}\n(Chạy đúng nguyên lệnh đó, một mình nó trong một lần gọi: app đọc mã thoát)"
        )
    };
    format!(
        "{task}\n\nTiêu chí xong: {done}\nCách kiểm: {check}\nBáo cáo đủ ba mục: {}.",
        REPORT.map(|field| format!("\"{field}:\"")).join(", ")
    )
}

/// What one that checks is told: nothing of how the work was meant to be done.
pub(super) fn to_check(done: &str, commit: Option<&str>, check: &str) -> String {
    let commit = commit.unwrap_or("(không có git)");
    let check = if check.is_empty() { NO_CHECK } else { check };
    format!(
        "Soát, không sửa gì.\nTiêu chí: {done}\nCommit: {commit}\nCách kiểm: {check}\nBáo cáo \
         đủ ba mục: {}.",
        REPORT.map(|field| format!("\"{field}:\"")).join(", ")
    )
}
