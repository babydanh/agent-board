//! Parts that are over. What came home, merged into the branch open here, is removed from its
//! machine and from origin; everything else is kept, with why. The machine checks its own side and
//! nothing is forced: a branch is deleted only while it is still at the commit that was merged.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::process::Command;

use super::cloud::{Fleet, mark, push_address};
use super::parts::Part;

/// One git call that may reach origin.
const GIT_TIMEOUT: Duration = Duration::from_mins(1);
const FAILED: &str = "Việc hỏng";
const STOPPED: &str = "Đã dừng";
const ASLEEP: &str = "Máy đang ngủ, dọn sau";
const NO_BRANCH: &str = "Chưa thấy nhánh trả về trên origin";
const NOT_MERGED: &str = "Chưa gộp vào nhánh đang mở";
const ELSEWHERE: &str = "Địa chỉ origin đã đổi từ lúc bấm Chạy";
const SILENT: &str = "Máy không trả lời, dọn sau";
const MACHINE_KEEPS: &str = "Máy giữ lại";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Tidy {
    /// It ended done: it may be removed.
    pub(super) done: bool,
    /// Why it is still there.
    pub(super) why: String,
    /// What its folder holds on the machine; 0 while unknown.
    pub(super) kb: u64,
    /// The merged commit its machine was tidied at: only the branches on origin are left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) cleaned: Option<String>,
    /// The size was asked since the app started.
    #[serde(skip)]
    pub(super) asked: bool,
}

impl Tidy {
    pub(super) fn done() -> Self {
        Self {
            done: true,
            ..Self::default()
        }
    }

    pub(super) fn failed() -> Self {
        Self {
            why: FAILED.to_owned(),
            ..Self::default()
        }
    }

    pub(super) fn stopped() -> Self {
        Self {
            why: STOPPED.to_owned(),
            ..Self::default()
        }
    }
}

/// What one look at a part that is over came to.
pub(super) enum Look {
    /// Removed here, on the machine and on origin.
    Tidied,
    /// The machine holds nothing of it any more.
    Gone,
    Kept(Tidy),
}

/// `git -C <dir> <args>`, never asking at a terminal; its output when it succeeded.
async fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let out = tokio::time::timeout(GIT_TIMEOUT, command.output()).await;
    let out = out.ok()?.ok().filter(|out| out.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// The commit the machine sent back, once it is part of the branch open here with what was sent.
async fn merged_tip(part: &Part) -> Result<String, &'static str> {
    let back = part.back();
    let tracking = format!("refs/remotes/origin/{back}");
    let refspec = format!("+refs/heads/{back}:{tracking}");
    let fetched = git(&part.dir, &["fetch", "--quiet", "origin", &refspec]).await;
    fetched.ok_or(NO_BRANCH)?;
    let tip = git(&part.dir, &["rev-parse", "--verify", &tracking]).await;
    let tip = tip.ok_or(NO_BRANCH)?;
    for commit in [&tip, &part.head] {
        let inside = git(&part.dir, &["merge-base", "--is-ancestor", commit, "HEAD"]).await;
        inside.ok_or(NOT_MERGED)?;
    }
    Ok(tip)
}

/// Deletes one branch of origin only while it is at `commit`; one already gone counts.
async fn delete_branch(dir: &Path, branch: &str, commit: &str) -> bool {
    // Only branches this app makes.
    if !branch.starts_with("orch/") && !branch.starts_with("cloud/") {
        return false;
    }
    let full = format!("refs/heads/{branch}");
    let lease = format!("--force-with-lease={full}:{commit}");
    let gone = format!(":{full}");
    let pushed = git(dir, &["push", "--quiet", &lease, "origin", &gone]).await;
    pushed.is_some() || git(dir, &["ls-remote", "origin", &full]).await == Some(String::new())
}

async fn ask(fleet: &dyn Fleet, part: &Part, commit: &str) -> Option<Value> {
    let args = json!([part.machine, part.slug, commit]);
    fleet.call("doneTask", args).await.ok()
}

/// The machine's side of a done part: the commit it was removed at.
async fn clear_machine(fleet: &dyn Fleet, part: &Part, tidy: &mut Tidy) -> Result<String, String> {
    let tip = merged_tip(part).await?;
    let answer = ask(fleet, part, &tip).await.ok_or(SILENT)?;
    tidy.kb = answer["kb"].as_u64().unwrap_or(tidy.kb);
    if answer["done"] != true {
        let why = answer["why"].as_str().unwrap_or_default();
        return Err(format!("{MACHINE_KEEPS}: {why}"));
    }
    Ok(tip)
}

async fn clear(fleet: &dyn Fleet, part: &Part, tidy: &mut Tidy, awake: bool) -> Result<(), String> {
    let address = push_address(&part.dir).await;
    if address.map(|address| mark(&address)).ok() != Some(part.origin.clone()) {
        return Err(ELSEWHERE.to_owned());
    }
    let tip = match &tidy.cleaned {
        Some(tip) => tip.clone(),
        None if !awake => return Err(ASLEEP.to_owned()),
        None => clear_machine(fleet, part, tidy).await?,
    };
    tidy.cleaned = Some(tip.clone());
    for (branch, commit) in [(part.back(), tip), (part.branch.clone(), part.head.clone())] {
        let ours = part.listed.contains(&branch);
        if ours && !delete_branch(&part.dir, &branch, &commit).await {
            return Err(format!(
                "Còn nhánh {branch} trên origin: đã đổi hoặc chưa xoá được"
            ));
        }
    }
    Ok(())
}

/// One look at a part that is over; a sleeping machine is never woken for it.
pub(super) async fn look(fleet: &dyn Fleet, part: &Part, mut tidy: Tidy, awake: bool) -> Look {
    if tidy.done {
        return match clear(fleet, part, &mut tidy, awake).await {
            Ok(()) => Look::Tidied,
            Err(why) => {
                tidy.why = why;
                Look::Kept(tidy)
            }
        };
    }
    // Kept for good: only its size is asked, once a run of the app.
    if !tidy.asked
        && awake
        && let Some(answer) = ask(fleet, part, "").await
    {
        let Some(kb) = answer["kb"].as_u64().filter(|kb| *kb > 0) else {
            return Look::Gone;
        };
        tidy.kb = kb;
        tidy.asked = true;
    }
    Look::Kept(tidy)
}
