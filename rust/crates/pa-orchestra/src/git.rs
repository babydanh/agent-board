//! What is checked out where a project is, read from the files of git itself: the state machine
//! needs it for two decisions and no program may run for them.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use crate::wire::App;

/// git without a console window: the app has none, so Windows would open one for each.
fn quiet() -> Command {
    #[cfg_attr(
        not(windows),
        expect(unused_mut, reason = "only Windows opens a console")
    )]
    let mut git = Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        git.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    git
}

/// The top folder of the repository `folder` is in, with forward slashes, and the branch checked
/// out there (`None` when detached or unreadable). `None` outside a repository.
#[must_use]
pub fn repository(folder: &Path) -> Option<(String, Option<String>)> {
    let root = folder.ancestors().find(|dir| dir.join(".git").exists())?;
    Some((root.to_str()?.replace('\\', "/"), branch(root)))
}

/// Repositories listed for one project.
const MAX_APPS: usize = 20;
/// Endings of the folders of worktrees and runs.
const COPIES: [&str; 2] = ["worktrees", "run"];
/// Copies and leftovers beside the repositories of a workspace.
const NOT_APPS: [&str; 4] = ["_OLD_", "_archive", "_stray", "_release"];

/// The repositories directly below a folder that is in none itself, by name.
pub(crate) fn apps_below(folder: &Path) -> Vec<App> {
    if repository(folder).is_some() {
        return Vec::new();
    }
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let apps = entries.filter_map(Result::ok).filter_map(|entry| {
        let name = entry.file_name().into_string().ok()?;
        let kind = Path::new(&name).extension().and_then(|kind| kind.to_str());
        let copy = kind.is_some_and(|kind| COPIES.iter().any(|one| kind.eq_ignore_ascii_case(one)));
        let left = NOT_APPS.iter().any(|start| name.starts_with(start));
        let path = entry.path();
        let folder = path.to_str()?.replace('\\', "/");
        (!copy && !left && path.join(".git").exists()).then_some(App { name, folder })
    });
    let mut apps: Vec<App> = apps.collect();
    apps.sort_by(|one, other| one.name.cmp(&other.name));
    apps.truncate(MAX_APPS);
    apps
}

/// The commit checked out in `folder`; `None` outside a repository.
pub(crate) fn head(folder: &Path) -> Option<String> {
    let mut git = quiet();
    git.current_dir(folder)
        .args(["--no-optional-locks", "rev-parse", "HEAD"]);
    let out = git.output().ok().filter(|out| out.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Whether something in `folder` is not committed; `false` also outside a repository.
pub(crate) fn unsaved(folder: &Path) -> bool {
    let mut git = quiet();
    git.current_dir(folder)
        .args(["--no-optional-locks", "status", "--porcelain"]);
    let out = git.output().ok().filter(|out| out.status.success());
    out.is_some_and(|out| !out.stdout.is_empty())
}

/// A worker's own worktree: the repository it is of, and its branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Worktree {
    pub repository: String,
    pub branch: String,
    /// The commit a second worker's branch was made from; empty for any other.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub forked: String,
}

/// Longest wait for git to lay out or bring forward a worktree.
const WORKTREE_TIMEOUT: Duration = Duration::from_mins(2);

/// Whether the branch holds commits its repository has not: `false` also before it exists.
pub(crate) fn unmerged(tree: &Worktree) -> bool {
    let mut git = quiet();
    git.current_dir(&tree.repository)
        .args(["merge-base", "--is-ancestor", &tree.branch, "HEAD"]);
    git.output().is_ok_and(|out| out.status.code() == Some(1))
}

/// Whether a second worker is done with: its branch got commits of its own (a fast-forward is
/// none), its repository holds them all, and nothing in its folder is left uncommitted.
pub(crate) fn merged_in(tree: &Worktree, folder: &Path) -> bool {
    let repository = Path::new(&tree.repository);
    let git = |at: &Path, args: &[&str]| {
        let mut git = quiet();
        git.current_dir(at).arg("--no-optional-locks").args(args);
        let out = git.output().ok().filter(|out| out.status.success())?;
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    if tree.forked.is_empty() {
        return false;
    }
    let steps = git(
        repository,
        &["log", "-g", "--format=%gs", &tree.branch, "--"],
    );
    let own = steps.is_some_and(|steps| steps.lines().any(|step| step.starts_with("commit")));
    let held = git(
        repository,
        &["merge-base", "--is-ancestor", &tree.branch, "HEAD"],
    );
    // A folder that was removed after the merge holds nothing.
    let clean = !folder.exists()
        || git(folder, &["status", "--porcelain"]).is_some_and(|left| left.is_empty());
    own && held.is_some() && clean
}

/// git in `folder`, with the user's hooks off: none of them is to hold a worker's start.
async fn quiet_git(folder: &Path, args: &[&str]) -> bool {
    let mut git = tokio::process::Command::from(quiet());
    git.current_dir(folder)
        .args(["-c", "core.hooksPath=/dev/null"])
        .args(args)
        .kill_on_drop(true);
    let out = tokio::time::timeout(WORKTREE_TIMEOUT, git.output()).await;
    out.is_ok_and(|out| out.is_ok_and(|out| out.status.success()))
}

/// Makes the worktree at `folder` from what the repository has checked out, or brings one that
/// is there up to it. `false` when there is none to work in.
pub(crate) async fn prepare_worktree(tree: &Worktree, folder: &Path) -> bool {
    let repository = Path::new(&tree.repository);
    if !folder.join(".git").exists() {
        let Some(at) = folder.to_str() else {
            return false;
        };
        let args = ["worktree", "add", "-q", "-b", &tree.branch, at, "HEAD"];
        // Removed after a merge, with its branch kept: that branch is taken up again.
        let again = ["worktree", "add", "-q", at, &tree.branch];
        if !quiet_git(repository, &args).await && !quiet_git(repository, &again).await {
            return false;
        }
    }
    if let Some(head) = head(repository) {
        // Cannot lose anything: what does not fast-forward stays as it is.
        quiet_git(folder, &["merge", "-q", "--ff-only", &head]).await;
    }
    true
}

/// Files named in a merge's summary; the rest are counted.
const MAX_NAMES: usize = 20;

/// What `git diff` says `name` brings into what is checked out in `folder`: how many files, lines
/// added and removed, and their names. `None` when git cannot tell.
pub(crate) fn coming_in(folder: &Path, name: &str) -> Option<String> {
    let range = format!("HEAD...{name}");
    let mut git = quiet();
    let args = ["diff", "--numstat", "--no-renames", "--end-of-options"];
    let out = git
        .current_dir(folder)
        .args(args)
        .arg(range)
        .output()
        .ok()?;
    let text = String::from_utf8(out.stdout)
        .ok()
        .filter(|_| out.status.success())?;
    let (mut files, mut added, mut removed) = (Vec::new(), 0_u64, 0_u64);
    for line in text.lines() {
        let mut fields = line.split('\t');
        added += fields.next()?.parse().unwrap_or(0);
        removed += fields.next()?.parse().unwrap_or(0);
        files.push(fields.next()?);
    }
    let count = files.len();
    let more = count.saturating_sub(MAX_NAMES);
    files.truncate(MAX_NAMES);
    let twice = both_changed(folder, name);
    let tail = (more > 0).then(|| format!("\n… và {more} tệp nữa"));
    let warn = (!twice.is_empty()).then(|| format!("\nCả hai bên đã sửa: {}", twice.join(", ")));
    Some(format!(
        "Gộp {name}: {count} tệp, +{added} −{removed}\n{}{}{}",
        files.join("\n"),
        tail.unwrap_or_default(),
        warn.unwrap_or_default()
    ))
}

/// Files that `name` and what is in `folder`, uncommitted included, have both changed since they
/// parted: compared again right before every merge.
fn both_changed(folder: &Path, name: &str) -> Vec<String> {
    let said = |args: &[&str]| {
        let mut git = quiet();
        git.current_dir(folder)
            .arg("--no-optional-locks")
            .args(args);
        let out = git.output().ok().filter(|out| out.status.success())?;
        String::from_utf8(out.stdout).ok()
    };
    let base = said(&["merge-base", "--end-of-options", "HEAD", name]);
    let Some(base) = base.map(|base| base.trim().to_owned()) else {
        return Vec::new();
    };
    let names = ["diff", "--name-only", "--no-renames", "--end-of-options"];
    let changed = |to: &[&str]| said(&[&names[..], to].concat()).unwrap_or_default();
    let (ours, theirs) = (changed(&[&base]), changed(&[&base, name]));
    let ours: Vec<&str> = ours.lines().collect();
    let twice = theirs.lines().filter(|file| ours.contains(file));
    twice.take(MAX_NAMES).map(str::to_owned).collect()
}

fn branch(root: &Path) -> Option<String> {
    let dot = root.join(".git");
    // In a linked worktree `.git` is a file that names the folder.
    let git = if dot.is_dir() {
        dot
    } else {
        let link = fs::read_to_string(dot).ok()?;
        root.join(link.strip_prefix("gitdir:")?.trim())
    };
    let head = fs::read_to_string(git.join("HEAD")).ok()?;
    // `.invalid`: what HEAD says in a reftable repository, whose branch is kept elsewhere.
    let name = head.strip_prefix("ref: refs/heads/")?.trim();
    let name = (name != ".invalid").then_some(name)?;
    Some(name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_branch_is_read_from_a_repository_and_from_a_worktree_of_it() {
        let root = std::env::temp_dir().join(format!(
            "pa-orchestra-git-{}",
            pa_os::system::random_uuid().unwrap_or_default()
        ));
        let linked = root.join("linked");
        fs::create_dir_all(root.join(".git").join("worktrees").join("w")).unwrap_or_default();
        fs::create_dir_all(root.join("sub")).unwrap_or_default();
        fs::create_dir_all(&linked).unwrap_or_default();
        let write = |path: &Path, text: &str| assert!(fs::write(path, text).is_ok());
        write(&root.join(".git").join("HEAD"), "ref: refs/heads/feat/x\n");
        write(
            &root.join(".git").join("worktrees").join("w").join("HEAD"),
            "0123456789012345678901234567890123456789\n",
        );
        write(&linked.join(".git"), "gitdir: ../.git/worktrees/w\n");

        let text = root.to_str().unwrap_or_default().replace('\\', "/");
        let on = |branch: &str| Some((text.clone(), Some(branch.to_owned())));
        assert_eq!(repository(&root.join("sub")), on("feat/x"));
        assert_eq!(repository(&linked).map(|(_, branch)| branch), Some(None));
        assert!(fs::remove_dir_all(&root).is_ok());
    }

    #[test]
    fn a_reftable_repository_does_not_tell_its_branch_here() {
        let id = pa_os::system::random_uuid().unwrap();
        let root = std::env::temp_dir().join(format!("pa-orchestra-reftable-{id}"));
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/HEAD"), "ref: refs/heads/.invalid\n").unwrap();
        assert_eq!(repository(&root).unwrap().1, None);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod worktree_tests {
    use super::*;

    #[tokio::test]
    async fn a_worktree_removed_after_its_merge_is_made_again_on_the_same_branch() {
        let repository = std::env::temp_dir().join(format!("pa-tree-{}", std::process::id()));
        std::fs::create_dir_all(&repository).unwrap();
        let git = |args: &[&str]| {
            let mut git = Command::new("git");
            git.current_dir(&repository)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"]);
            assert!(
                git.args(args).output().unwrap().status.success(),
                "{args:?}"
            );
        };
        git(&["init", "-q"]);
        git(&["commit", "-q", "--allow-empty", "-m", "start"]);
        let folder = repository.join(".claude/worktrees/two");
        let tree = Worktree {
            repository: repository.to_string_lossy().into_owned(),
            branch: "orchestra/two".to_owned(),
            forked: String::new(),
        };
        assert!(prepare_worktree(&tree, &folder).await);
        git(&["worktree", "remove", "--force", folder.to_str().unwrap()]);
        let again = prepare_worktree(&tree, &folder).await;
        let there = folder.join(".git").exists();
        std::fs::remove_dir_all(&repository).unwrap();
        assert!(again && there);
    }

    #[tokio::test]
    async fn a_second_workers_branch_counts_as_merged_only_with_a_commit_of_its_own() {
        let repository = std::env::temp_dir().join(format!(
            "pa-merged-{}",
            pa_os::system::random_uuid().unwrap()
        ));
        std::fs::create_dir_all(&repository).unwrap();
        let git = |at: &Path, args: &[&str]| {
            let mut git = Command::new("git");
            git.current_dir(at)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"]);
            assert!(
                git.args(args).output().unwrap().status.success(),
                "{args:?}"
            );
        };
        git(&repository, &["init", "-q"]);
        git(
            &repository,
            &["commit", "-q", "--allow-empty", "-m", "start"],
        );
        let folder = repository.join(".claude/worktrees/two");
        let tree = Worktree {
            repository: repository.to_string_lossy().into_owned(),
            branch: "orchestra/two".to_owned(),
            forked: head(&repository).unwrap(),
        };
        // The repository moves on before the worktree is made: the branch is not where it forked.
        git(
            &repository,
            &["commit", "-q", "--allow-empty", "-m", "more"],
        );
        assert!(prepare_worktree(&tree, &folder).await);
        git(
            &repository,
            &["commit", "-q", "--allow-empty", "-m", "again"],
        );
        assert!(prepare_worktree(&tree, &folder).await);
        let without = merged_in(&tree, &folder);
        git(&folder, &["commit", "-q", "--allow-empty", "-m", "own"]);
        let before = merged_in(&tree, &folder);
        git(&repository, &["merge", "-q", "--ff-only", "orchestra/two"]);
        let after = merged_in(&tree, &folder);
        std::fs::write(folder.join("left.txt"), "x").unwrap();
        let dirty = merged_in(&tree, &folder);
        // The project removes the worktree right after its merge.
        let at = folder.to_str().unwrap();
        git(&repository, &["worktree", "remove", "--force", at]);
        let gone = merged_in(&tree, &folder);
        std::fs::remove_dir_all(&repository).unwrap();
        assert_eq!(
            (without, before, after, dirty, gone),
            (false, false, true, false, true)
        );
    }
}
