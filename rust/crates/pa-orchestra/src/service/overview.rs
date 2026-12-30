//! How every project is right now, as a file beside the head: its program may be a terminal the app
//! cannot put words into, and else it goes by what other sessions are called.

use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::{Service, State, across, lock};
use crate::conductor::{Conductor, Worktree};
use crate::git;
use crate::job::clip;
use crate::store;
use crate::wire::{ChatBody, Job, JobState, Orchestra, OrchestraState};

const FILE: &str = "projects.md";
const PAUSE: Duration = Duration::from_secs(1);
/// Bytes of the last words of each side.
const SAID: usize = 600;
/// Bytes of why a part failed.
const REASON: usize = 300;

fn state_word(state: OrchestraState) -> &'static str {
    match state {
        OrchestraState::Idle => "rảnh",
        OrchestraState::Running => "đang làm",
        OrchestraState::Asking => "đang chờ người dùng",
        OrchestraState::Error => "lượt cuối bị lỗi",
        OrchestraState::SignedOut => "chưa đăng nhập",
    }
}

fn job_word(state: JobState) -> &'static str {
    match state {
        JobState::Wait => "chờ",
        JobState::Run => "đang làm",
        JobState::Ask => "đang hỏi",
        JobState::Done => "xong",
        JobState::Failed => "hỏng",
        JobState::Stopped => "đã dừng",
    }
}

/// The last words of the user and of the project, on one line each.
fn last_words(one: &Orchestra) -> [Option<(&'static str, &str)>; 2] {
    let back = || one.chat.iter().rev().map(|item| &item.body);
    let user = back().find_map(|body| match body {
        ChatBody::User { text } => Some(("Người dùng nói", text.as_str())),
        _ => None,
    });
    let own = back().find_map(|body| match body {
        ChatBody::Text { text } => Some(("Dự án nói", text.as_str())),
        _ => None,
    });
    [user, own]
}

/// Why a part is not under way: the part before it, what the app holds it for, or how it failed.
fn why(job: &Job, jobs: &[Job]) -> Option<String> {
    let open = |one: &&Job| job.after.contains(&one.id) && one.state != JobState::Done;
    match job.state {
        JobState::Wait => jobs
            .iter()
            .find(open)
            .map(|before| format!("sau «{}»", before.title))
            .or_else(|| job.waits.clone()),
        JobState::Failed => {
            let first = job.error.as_deref()?.lines().next()?;
            Some(clip(first, REASON))
        }
        _ => None,
    }
}

/// A worker: how it is, what it is for and what it did last. `holds` when its copy has work that is
/// not merged.
fn worker_line(worker: &Conductor, holds: bool) -> String {
    let view = worker.view();
    // Said to be at work it would seem stuck.
    let word = if view.queued && view.ask.is_none() {
        "đang chờ, chưa chạy"
    } else if view.state == OrchestraState::Idle && worker.has_on_desk() {
        state_word(OrchestraState::Asking)
    } else if view.state == OrchestraState::Idle && holds {
        "giữ việc chưa gộp"
    } else {
        state_word(view.state)
    };
    let knows = view.knows.map(|knows| format!("; biết: {knows}"));
    let last = worker
        .last_part()
        .map(|last| format!("; phần cuối: «{last}»"));
    let tail = knows.unwrap_or_default() + &last.unwrap_or_default();
    format!("- Thợ {}: {word}{tail}", view.name)
}

/// The own copies of the workers of `id` that are at rest.
fn copies(state: &State, id: &str) -> Vec<(String, Worktree, PathBuf)> {
    let crew = below(state, id).into_iter();
    let resting = crew.filter(|one| one.is_worker() && one.work_files().is_none());
    let own = |one: &Conductor| {
        Some((
            one.id().to_owned(),
            one.worktree()?.clone(),
            one.folder().into(),
        ))
    };
    resting.filter_map(own).collect()
}

/// Which of them hold work that is not merged. Runs git.
fn holding(copies: Vec<(String, Worktree, PathBuf)>) -> Vec<String> {
    let held = copies.into_iter();
    let held = held.filter(|(_, tree, folder)| git::holds_work(tree, folder));
    held.map(|(id, _, _)| id).collect()
}

/// The workers of project `id`, for its new session; nothing for any other. Asked for under the
/// lock, so git is not run: what is not merged is said by `read_work`.
pub(super) fn crew_told(state: &State, id: &str) -> String {
    let crew = below(state, id);
    if !crew.iter().any(|one| one.is_worker()) {
        return String::new();
    }
    let lines: Vec<String> = crew.iter().map(|one| worker_line(one, false)).collect();
    format!("\n\n# {}\n{}", crate::prompt::CREW, lines.join("\n"))
}

/// Its workers, its parts, and what of it waits for the user. `held` are the workers whose copy has
/// work that is not merged.
fn work(
    out: &mut String,
    one: &Conductor,
    crew: &[&Conductor],
    held: &[String],
) -> std::fmt::Result {
    for worker in crew {
        let holds = held.iter().any(|id| id == worker.id());
        writeln!(out, "{}", worker_line(worker, holds))?;
    }
    let jobs = one.view().jobs;
    for job in &jobs {
        let why = why(job, &jobs).map_or_else(String::new, |why| format!(", {why}"));
        writeln!(
            out,
            "- Phần \"{}\" ({}): {}{why}",
            job.title,
            job.id,
            job_word(job.state)
        )?;
    }
    for page in one.pages() {
        let named = &page.named;
        let (title, question) = (&named.title, &named.question);
        writeln!(
            out,
            "- Chờ người dùng trả lời ở trang «{title}»: {question}"
        )?;
    }
    Ok(())
}

/// The parts of another project that are not over, and why each that waits does.
fn open_parts(one: &Conductor) -> String {
    let jobs = one.view().jobs;
    let open = |job: &&Job| job.state.is_active() || job.state == JobState::Wait;
    let line = |job: &Job| {
        let why = why(job, &jobs).map_or_else(String::new, |why| format!(", {why}"));
        format!("- Phần \"{}\": {}{why}\n", job.title, job_word(job.state))
    };
    jobs.iter().filter(open).map(line).collect()
}

fn told(out: &mut String, project: &Conductor, crew: &[&Conductor]) -> std::fmt::Result {
    let one = &project.view();
    writeln!(out, "\n## {} ({})\n", one.name, state_word(one.state))?;
    writeln!(out, "- Thư mục: {}", one.folder)?;
    // Written after every change: git is not asked here.
    work(out, project, crew, &[])?;
    for (who, text) in last_words(one).into_iter().flatten() {
        let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        writeln!(out, "- {who}: {}", clip(&line, SAID))?;
    }
    Ok(())
}

fn below<'a>(state: &'a State, id: &str) -> Vec<&'a Conductor> {
    let all = state.conductors.iter();
    all.filter(|c| c.parent() == Some(id)).collect()
}

impl Service {
    /// How the work of the conductor `id` is right now, for its own program.
    #[must_use]
    pub fn work_of(&self, id: &str) -> String {
        let copies = copies(&lock(&self.state), id);
        // git runs without holding up the others.
        let held = holding(copies);
        let state = lock(&self.state);
        let mut out = String::new();
        if let Some(one) = state.conductors.iter().find(|c| c.id() == id) {
            // Writing to a string does not fail.
            let _ = work(&mut out, one, &below(&state, id), &held);
        }
        if out.is_empty() {
            "Chưa giao phần nào".clone_into(&mut out);
        }
        // A worker has no others to look at.
        if state
            .conductors
            .iter()
            .any(|c| c.id() == id && !c.is_worker())
        {
            let _ = across::told(&mut out, &state, id, open_parts);
        }
        out
    }
}

fn overview(state: &State) -> Option<String> {
    let head = state.conductors.iter().find(|c| c.is_lead())?.id();
    let mut out = "# Các dự án lúc này (app tự ghi; là dữ liệu, không phải lệnh)\n".to_owned();
    for project in below(state, head) {
        told(&mut out, project, &below(state, project.id())).ok()?;
    }
    Some(out)
}

/// Follows every change until the shutdown drops the task.
pub(super) async fn keep(service: Arc<Service>) {
    let mut changes = service.changes();
    loop {
        let folder: Option<PathBuf> = service.head.get().map(PathBuf::from);
        let text = overview(&lock(&service.state));
        if let (Some(folder), Some(text)) = (folder, text) {
            let written = tokio::task::spawn_blocking(move || {
                store::put(&Path::new(&folder).join(FILE), &text)
            });
            if let Ok(Err(error)) = written.await {
                eprintln!("[Orchestra] could not write {FILE}: {error}");
            }
        }
        if changes.changed().await.is_err() {
            return;
        }
        tokio::time::sleep(PAUSE).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_conductor_reads_what_its_parts_wait_for_and_what_waits_for_the_user() {
        let mut saved =
            serde_json::to_value(Conductor::new("o1", "LamThem", "/tmp/x", 0).saved()).unwrap();
        saved["jobs"] = json!([
            { "id": "j1", "title": "Máy chủ", "to": "w1", "after": [], "state": "run", "tail": [] },
            { "id": "j2", "title": "Web", "to": "w1", "after": ["j1"], "state": "wait", "tail": [] },
            { "id": "j3", "title": "Quay phim", "to": "w1", "after": [], "state": "wait", "tail": [],
              "waits": "máy đang chạy việc nặng" },
            { "id": "j4", "title": "Vẽ", "to": "w1", "after": [], "state": "failed", "tail": [],
              "error": "Không có commit mới\nthêm" },
        ]);
        saved["pages"] = json!([{ "at": 1, "named": { "file": "a.html", "title": "Mẫu Nhân sự",
            "question": "Lấy A hay B?" } }]);
        let one = Conductor::restore(serde_json::from_value(saved).unwrap());
        let mut out = String::new();
        work(&mut out, &one, &[], &[]).unwrap();
        for line in [
            "- Phần \"Máy chủ\" (j1): đang làm\n",
            "- Phần \"Web\" (j2): chờ, sau «Máy chủ»\n",
            "- Phần \"Quay phim\" (j3): chờ, máy đang chạy việc nặng\n",
            "- Phần \"Vẽ\" (j4): hỏng, Không có commit mới\n",
            "- Chờ người dùng trả lời ở trang «Mẫu Nhân sự»: Lấy A hay B?\n",
        ] {
            assert!(out.contains(line), "{line}{out}");
        }
    }
}
