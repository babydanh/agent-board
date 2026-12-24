//! A real repository with one worktree per case.

use std::path::{Path, PathBuf};

use pa_orchestra::contract::tidy::{Leftover, LeftoverState};
use pa_orchestra::wire::JobState;
use pa_orchestra::{Child, Made};

use super::{Records, remove, survey};

fn git(dir: &Path, args: &[&str]) {
    let done = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(done.status.success(), "git {args:?}: {done:?}");
}

struct Repo {
    root: PathBuf,
    records: Records,
}

impl Repo {
    fn new() -> Self {
        let id = pa_os::system::random_uuid().unwrap();
        let root = std::env::temp_dir().join(format!("pa-cleanup-{id}"));
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        git(&root, &["init", "-q", "-b", "main"]);
        std::fs::write(root.join(".gitignore"), ".claude/\n.env\nnode_modules/\n").unwrap();
        git(&root, &["add", ".gitignore"]);
        git(&root, &["commit", "-qm", "start"]);
        Self {
            root,
            records: Records::default(),
        }
    }

    /// A worktree with the usual name; `ours` also writes the app's record of it.
    fn tree(&mut self, name: &str, ours: bool) -> PathBuf {
        let folder = self
            .root
            .join(".claude/worktrees")
            .join(format!("agent-{name}"));
        let branch = format!("worktree-agent-{name}");
        let at = folder.to_str().unwrap();
        git(&self.root, &["worktree", "add", "-q", "-b", &branch, at]);
        if ours {
            self.records.made.push(Made {
                project: "Cáo".to_owned(),
                root: self.root.to_str().unwrap().to_owned(),
                child: Child {
                    job: name.to_owned(),
                    title: format!("việc {name}"),
                    state: JobState::Done,
                    task: Some(name.to_owned()),
                    folder: Some(at.to_owned()),
                    branch: Some(branch),
                    ended_at: None,
                },
            });
        }
        folder
    }

    async fn found(&self, name: &str) -> Leftover {
        let items = survey(&self.records).await.items;
        let end = format!("agent-{name}");
        items
            .into_iter()
            .find(|item| item.path.ends_with(&end))
            .unwrap()
    }

    fn end(self) {
        std::fs::remove_dir_all(self.root).unwrap();
    }
}

/// One worktree for every reason to keep it, and one that may go.
fn every_case() -> Repo {
    let mut repo = Repo::new();
    repo.tree("clean", true);
    let cache = repo.tree("cache", true).join("node_modules");
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(cache.join("x.js"), "1").unwrap();
    std::fs::write(repo.tree("dirty", true).join("new.txt"), "x").unwrap();
    std::fs::write(repo.tree("secret", true).join(".env"), "A=1").unwrap();
    let unmerged = repo.tree("unmerged", true);
    git(&unmerged, &["commit", "-qm", "more", "--allow-empty"]);
    let locked = repo.tree("locked", true);
    git(&repo.root, &["worktree", "lock", locked.to_str().unwrap()]);
    let busy = repo.tree("busy", true);
    repo.records.busy.push(busy.to_str().unwrap().to_owned());
    repo.tree("theirs", false);
    repo
}

#[tokio::test]
async fn every_leftover_says_whether_it_may_go_and_why() {
    let repo = every_case();
    for (name, state, reason) in [
        ("clean", LeftoverState::Removable, "Đã gộp, không còn gì dở"),
        ("cache", LeftoverState::Removable, "Đã gộp, không còn gì dở"),
        ("dirty", LeftoverState::Kept, "Còn tệp chưa commit"),
        (
            "secret",
            LeftoverState::Kept,
            "Có tệp riêng git bỏ qua: .env",
        ),
        ("unmerged", LeftoverState::Kept, "Còn commit chưa gộp"),
        ("locked", LeftoverState::Kept, "Đang bị khoá"),
        ("busy", LeftoverState::Kept, "Đang có con làm ở đây"),
        ("theirs", LeftoverState::NotOurs, "Không phải do app tạo"),
    ] {
        let found = repo.found(name).await;
        assert_eq!(
            (found.state, found.reason.as_str()),
            (state, reason),
            "{name}"
        );
    }
    assert!(repo.found("cache").await.bytes.unwrap() > 0);
    assert_eq!(repo.found("clean").await.title, "việc clean");
    repo.end();
}

#[tokio::test]
async fn only_what_may_go_is_removed_with_its_branch() {
    let repo = every_case();
    let items = survey(&repo.records).await.items;
    let all: Vec<String> = items.iter().map(|item| item.path.clone()).collect();
    let done = remove(&repo.records, &all).await;
    assert_eq!(done.removed.len(), 2, "{done:?}");
    assert_eq!(done.kept.len(), 6, "{done:?}");
    let trees = repo.root.join(".claude/worktrees");
    assert!(!trees.join("agent-clean").exists());
    for name in ["dirty", "secret", "unmerged", "locked", "busy", "theirs"] {
        assert!(trees.join(format!("agent-{name}")).exists(), "{name}");
    }
    assert!(
        !repo
            .root
            .join(".git/refs/heads/worktree-agent-clean")
            .exists()
    );
    assert!(
        repo.root
            .join(".git/refs/heads/worktree-agent-theirs")
            .exists()
    );
    // A second press finds nothing left to do.
    let again = remove(&repo.records, &done.removed).await;
    assert_eq!((again.removed.len(), again.kept.len()), (0, 2));
    repo.end();
}
