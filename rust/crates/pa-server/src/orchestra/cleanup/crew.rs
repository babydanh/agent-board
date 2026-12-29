//! "Dọn thợ đã xong": which workers are done, merged and clean. Removing one touches no file: its
//! folder and its branch stay for the list of leftovers.

use std::path::Path;
use std::sync::Arc;

use pa_orchestra::contract::tidy::{KeptWorker, TidiedCrew, Worker};
use pa_orchestra::repository;
use pa_orchestra::service::{Member, Service};

use super::{DIRTY, UNMERGED, UNREADABLE};
use crate::orchestra::changes::git::run;

const NO_GIT: &str = "Thư mục không có git để kiểm";
const TAKEN: &str = "Vừa nhận việc";
/// The pages a worker showed, and the copies other workers have in the project: no work of its own.
const NO_WORK: [&str; 2] = [".lavish/", ".claude/worktrees/"];

/// How many files are changed or new in `folder`; ignored ones stay where they are anyway.
async fn unsaved(folder: &Path) -> Result<Option<String>, String> {
    let status = run(folder, &["status", "--porcelain", "--untracked-files=all"]).await?;
    if status.cut {
        return Ok(Some(DIRTY.to_owned()));
    }
    let no_work = |line: &&str| {
        let path = line.get(3..).unwrap_or_default().trim_start_matches('"');
        NO_WORK.iter().any(|folder| path.starts_with(folder))
    };
    let changed = status.text.lines().filter(|line| !no_work(line)).count();
    Ok((changed > 0).then(|| format!("{changed} file chưa commit")))
}

/// Whether what `name` stands for in `folder` is all in what the project has checked out.
async fn merged(root: &Path, folder: &Path, name: &str) -> Result<bool, String> {
    let read = async |at: &Path, name: &str| {
        let said = run(at, &["rev-parse", "--verify", "--quiet", name]).await;
        said.map(|out| out.text.trim().to_owned())
    };
    let (main, own) = (read(root, "HEAD").await?, read(folder, name).await?);
    if main.is_empty() {
        return Err(UNREADABLE.to_owned());
    }
    // A branch that is gone was deleted by git, which only does so once it is merged.
    if own.is_empty() {
        return Ok(true);
    }
    let count = run(root, &["rev-list", "--count", &own, "--not", &main]).await?;
    Ok(count.text.trim() == "0")
}

/// Why the worker stays, or `None` when it may go.
pub(super) async fn keeps(one: &Member) -> Result<Option<String>, String> {
    if let Some(why) = one.busy {
        return Ok(Some(why.to_owned()));
    }
    let folder = Path::new(&one.folder);
    let here = folder.exists();
    if here && repository(folder).is_none() {
        return Ok(Some(NO_GIT.to_owned()));
    }
    if here && let Some(why) = unsaved(folder).await? {
        return Ok(Some(why));
    }
    let Some((root, branch)) = &one.copy else {
        return Ok(None);
    };
    let root = Path::new(root);
    let mut held = merged(root, root, &format!("refs/heads/{branch}")).await?;
    // It may have changed to a branch of its own making.
    if here {
        held &= merged(root, folder, "HEAD").await?;
    }
    Ok((!held).then(|| UNMERGED.to_owned()))
}

/// Judges the workers of `project`, or of all; with `go` those that may go are removed.
pub(super) async fn tidy(service: &Arc<Service>, project: Option<&str>, go: bool) -> TidiedCrew {
    let mut done = TidiedCrew {
        gone: Vec::new(),
        kept: Vec::new(),
    };
    for one in service.crew(project) {
        let mut why = keeps(&one)
            .await
            .unwrap_or_else(|_| Some(UNREADABLE.to_owned()));
        if go && why.is_none() && service.let_go(&one.id).is_err() {
            why = Some(TAKEN.to_owned());
        }
        let Member { id, name, .. } = one;
        match why {
            None => done.gone.push(Worker { id, name }),
            Some(reason) => done.kept.push(KeptWorker { id, name, reason }),
        }
    }
    done
}
