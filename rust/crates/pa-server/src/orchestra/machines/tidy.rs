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
const TWIN: &str = "Hai tài khoản cùng có máy tên này, chưa dọn";
/// `CREATE_NO_WINDOW` process creation flag (Win32): the app has no console of its own.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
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
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    let out = tokio::time::timeout(GIT_TIMEOUT, command.output()).await;
    let out = out.ok()?.ok().filter(|out| out.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// The commit the machine sent back, once it is part of the branch open here with what was sent.
async fn merged_tip(part: &Part) -> Result<String, &'static str> {
    let back = part.back();
    let tracking = format!("refs/remotes/origin/{back}");
    let refspec = format!("+refs/heads/{back}:{tracking}");
    // FETCH_HEAD is the conductor's: it merges what it fetched last.
    let fetch = [
        "fetch",
        "--quiet",
        "--no-write-fetch-head",
        "origin",
        &refspec,
    ];
    let tip = if git(&part.dir, &fetch).await.is_some() {
        let tip = git(&part.dir, &["rev-parse", "--verify", &tracking]).await;
        tip.ok_or(NO_BRANCH)?
    } else {
        // Work without a commit pushes nothing back: it stands where it was sent. The machine
        // still says no when it holds a commit of its own.
        let full = format!("refs/heads/{back}");
        let there = git(&part.dir, &["ls-remote", "origin", &full]).await;
        if there != Some(String::new()) {
            return Err(NO_BRANCH);
        }
        part.head.clone()
    };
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
    // Nothing is sent: the project's push hook has no say and no tag goes along.
    let flags = ["--no-verify", "--no-follow-tags", "--recurse-submodules=no"];
    let mut push = vec!["push", "--quiet"];
    push.extend(flags);
    push.extend([lease.as_str(), "origin", gone.as_str()]);
    let pushed = git(dir, &push).await;
    pushed.is_some() || git(dir, &["ls-remote", "origin", &full]).await == Some(String::new())
}

async fn ask(fleet: &dyn Fleet, part: &Part, commit: &str) -> Option<Value> {
    let args = json!([part.machine, part.slug, commit]);
    fleet.call("doneTask", args).await.ok()
}

/// The machine's side of a done part: the commit it was removed at.
async fn clear_machine(fleet: &dyn Fleet, part: &Part, tidy: &mut Tidy) -> Result<String, String> {
    let tip = match merged_tip(part).await {
        Ok(tip) => tip,
        Err(why) => {
            // Listed with its size while it waits for the merge.
            size(fleet, part, tidy).await;
            return Err(why.to_owned());
        }
    };
    let answer = ask(fleet, part, &tip).await.ok_or(SILENT)?;
    tidy.kb = answer["kb"].as_u64().unwrap_or(tidy.kb);
    if answer["done"] != true {
        let why = answer["why"].as_str().unwrap_or_default();
        return Err(format!("{MACHINE_KEEPS}: {why}"));
    }
    Ok(tip)
}

/// Asks the size once a run of the app; whether the machine says it holds nothing any more.
async fn size(fleet: &dyn Fleet, part: &Part, tidy: &mut Tidy) -> bool {
    if tidy.asked {
        return false;
    }
    let Some(answer) = ask(fleet, part, "").await else {
        return false;
    };
    let Some(kb) = answer["kb"].as_u64() else {
        return false;
    };
    tidy.kb = kb;
    tidy.asked = true;
    // One that could not look says 0 too.
    kb == 0 && answer["done"] == true
}

/// Removes what a done part left on origin, after its machine.
async fn clear_origin(part: &Part, tip: String) -> Result<(), String> {
    let mine = [(part.back(), tip), (part.branch.clone(), part.head.clone())];
    let mine = mine
        .into_iter()
        .filter(|(branch, _)| part.listed.contains(branch));
    for (branch, commit) in mine.chain(part.earlier.clone()) {
        if !delete_branch(&part.dir, &branch, &commit).await {
            return Err(format!(
                "Còn nhánh {branch} trên origin: đã đổi hoặc chưa xoá được"
            ));
        }
    }
    Ok(())
}

async fn clear(
    fleet: &dyn Fleet,
    part: &Part,
    tidy: &mut Tidy,
    there: There,
    save: &(dyn Fn(&Tidy) + Sync),
) -> Result<(), String> {
    let address = push_address(&part.dir).await;
    if address.map(|address| mark(&address)).ok() != Some(part.origin.clone()) {
        return Err(ELSEWHERE.to_owned());
    }
    let tip = match &tidy.cleaned {
        Some(tip) => tip.clone(),
        None if !there.awake => return Err(ASLEEP.to_owned()),
        None => {
            let tip = clear_machine(fleet, part, tidy).await?;
            tidy.cleaned = Some(tip.clone());
            // Saved first: a close right here must not forget which commit was tidied.
            save(tidy);
            tip
        }
    };
    clear_origin(part, tip).await
}

/// What the listing says of the machine of a part.
#[derive(Clone, Copy)]
pub(super) struct There {
    pub(super) awake: bool,
    /// Two accounts have a machine of this name: which one would be asked is a guess.
    pub(super) twin: bool,
}

/// One look at a part that is over; a sleeping machine is never woken for it.
pub(super) async fn look(
    fleet: &dyn Fleet,
    part: &Part,
    mut tidy: Tidy,
    there: There,
    save: &(dyn Fn(&Tidy) + Sync),
) -> Look {
    if there.twin {
        TWIN.clone_into(&mut tidy.why);
        return Look::Kept(tidy);
    }
    if tidy.done {
        return match clear(fleet, part, &mut tidy, there, save).await {
            Ok(()) => Look::Tidied,
            Err(why) => {
                tidy.why = why;
                Look::Kept(tidy)
            }
        };
    }
    // Kept for good: only its size is asked.
    if there.awake && size(fleet, part, &mut tidy).await {
        return Look::Gone;
    }
    Look::Kept(tidy)
}
