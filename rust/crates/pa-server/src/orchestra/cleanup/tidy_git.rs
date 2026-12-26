//! The git of the clean-up. Nothing here ever forces: what git refuses stays.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use pa_orchestra::contract::tidy::Leftover;
use tokio::process::Command;

use super::{DIRTY, MAX_ENTRIES, PRIVATE, REBUILT};
use crate::orchestra::changes::git::run;

/// Removing a worktree with large build folders takes a while.
const REMOVE_TIMEOUT: Duration = Duration::from_mins(2);

pub(super) async fn worktrees(root: &Path) -> Result<String, String> {
    Ok(run(root, &["worktree", "list", "--porcelain"]).await?.text)
}

/// Why the files of the worktree must be kept, if they must.
pub(super) async fn unsaved(tree: &Path) -> Result<Option<String>, String> {
    let args = [
        "status",
        "--porcelain",
        "--ignored",
        "--untracked-files=normal",
    ];
    let status = run(tree, &args).await?;
    // More than could be read is certainly something.
    let changed = status
        .text
        .lines()
        .filter(|l| !l.starts_with("!! "))
        .count();
    if status.cut {
        return Ok(Some(DIRTY.to_owned()));
    }
    if changed > 0 {
        return Ok(Some(format!("{changed} file chưa commit")));
    }
    let rebuilt = |path: &str| {
        let name = path.trim_end_matches('/').rsplit('/').next();
        path.ends_with('/') && name.is_some_and(|name| REBUILT.contains(&name))
    };
    let mut ignored = status.text.lines().filter_map(|l| l.strip_prefix("!! "));
    Ok(ignored
        .find(|path| !rebuilt(path))
        .map(|path| format!("{PRIVATE}{path}")))
}

/// Every commit of the branch is in what the project has checked out.
pub(super) async fn merged(root: &Path, branch: &str) -> Result<bool, String> {
    let range = format!("HEAD..refs/heads/{branch}");
    let count = run(root, &["rev-list", "--count", &range, "--"]).await?;
    Ok(count.text.trim() == "0")
}

/// Not killed when too slow: half a removal is worse than a late one.
async fn change(root: &Path, args: &[&str]) -> Result<(), ()> {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(root)
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    let done = tokio::time::timeout(REMOVE_TIMEOUT, command.status()).await;
    match done {
        Ok(Ok(status)) if status.success() => Ok(()),
        _ => Err(()),
    }
}

/// `worktree remove` and `branch -d`, never their forced forms.
pub(super) async fn discard(item: &Leftover) -> Result<(), ()> {
    // `<root>/.claude/worktrees/<name>`
    let root = Path::new(&item.path).ancestors().nth(3).ok_or(())?;
    change(root, &["worktree", "remove", "--", &item.path]).await?;
    if let Some(branch) = &item.branch {
        // A branch git will not delete stays; the folder is gone either way.
        let _ = change(root, &["branch", "-d", "--", branch]).await;
    }
    Ok(())
}

pub(super) async fn size(path: String) -> Option<u64> {
    let walk = move || {
        let mut total = 0;
        let mut folders = vec![std::path::PathBuf::from(path)];
        let mut seen = 0;
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).ok()?.flatten() {
                seen += 1;
                // Links are not followed: what they point at is not removed.
                let meta = entry.metadata().ok()?;
                if meta.is_dir() {
                    folders.push(entry.path());
                } else {
                    total += meta.len();
                }
            }
            if seen > MAX_ENTRIES {
                break;
            }
        }
        Some(total)
    };
    tokio::task::spawn_blocking(walk).await.ok().flatten()
}
