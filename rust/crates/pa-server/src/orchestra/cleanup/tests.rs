//! A real repository with one worktree per case.

use std::path::{Path, PathBuf};

use pa_orchestra::contract::tidy::{Leftover, LeftoverState};
use pa_orchestra::service::Member;
use pa_orchestra::wire::JobState;
use pa_orchestra::{Child, Made};

use super::{Records, crew, remove, survey};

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
        // Git makes no folder under the long form Windows gives here.
        let root = PathBuf::from(root.to_str().unwrap().trim_start_matches(r"\\?\"));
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
        ("clean", LeftoverState::Removable, "Đã gộp, sạch"),
        ("cache", LeftoverState::Removable, "Đã gộp, sạch"),
        ("dirty", LeftoverState::Kept, "1 file chưa commit"),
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

/// A worker whose own copy is the worktree `name`.
fn member(repo: &Repo, folder: &Path, branch: &str) -> Member {
    Member {
        id: "o3".to_owned(),
        name: "Web".to_owned(),
        folder: folder.to_str().unwrap().to_owned(),
        copy: Some((repo.root.to_str().unwrap().to_owned(), branch.to_owned())),
        busy: None,
    }
}

#[tokio::test]
async fn a_worker_goes_only_when_it_is_done_merged_and_clean() {
    let mut repo = Repo::new();
    let mut found = Vec::new();
    for name in [
        "clean", "pages", "dirty", "unmerged", "other", "gone", "busy",
    ] {
        let folder = repo.tree(name, false);
        let mut one = member(&repo, &folder, &format!("worktree-agent-{name}"));
        match name {
            "pages" => {
                std::fs::create_dir(folder.join(".lavish")).unwrap();
                std::fs::write(folder.join(".lavish/hai bản.html"), "a").unwrap();
            }
            "dirty" => std::fs::write(folder.join("new.txt"), "x").unwrap(),
            "unmerged" => git(&folder, &["commit", "-qm", "more", "--allow-empty"]),
            "other" => {
                git(&folder, &["checkout", "-qb", "elsewhere"]);
                git(&folder, &["commit", "-qm", "more", "--allow-empty"]);
            }
            // Its copy was cleaned up, its branch still holds what nobody has.
            "gone" => {
                git(&folder, &["commit", "-qm", "more", "--allow-empty"]);
                let at = folder.to_str().unwrap();
                git(&repo.root, &["worktree", "remove", at]);
            }
            "busy" => one.busy = Some("Đang làm"),
            _ => {}
        }
        found.push(crew::keeps(&one).await.unwrap());
    }
    let said: Vec<_> = found.iter().map(Option::as_deref).collect();
    let unmerged = Some("Còn commit chưa gộp");
    assert_eq!(
        said,
        [
            None,
            None,
            Some("1 file chưa commit"),
            unmerged,
            unmerged,
            unmerged,
            Some("Đang làm"),
        ]
    );
    // One that works in the project's own folder.
    let mut shared = member(&repo, &repo.root, "");
    shared.copy = None;
    assert_eq!(crew::keeps(&shared).await.unwrap(), None);
    std::fs::write(repo.root.join("a.txt"), "x").unwrap();
    let why = crew::keeps(&shared).await.unwrap();
    assert_eq!(why.as_deref(), Some("1 file chưa commit"));
    let outside = std::env::temp_dir();
    shared.folder = outside.to_str().unwrap().to_owned();
    assert!(crew::keeps(&shared).await.unwrap().is_some());
    repo.end();
}

#[test]
fn a_worker_goes_by_itself_only_after_an_hour_of_being_done() {
    const MINUTE: i64 = 60_000;
    let ids = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
    let nobody: [&str; 0] = [];
    let mut rested = crew::Rested::default();
    assert_eq!(rested.due(&ids(&["w1", "w2"]), 0), nobody);
    // Work in between: its hour starts again.
    assert_eq!(rested.due(&ids(&["w1"]), 20 * MINUTE), nobody);
    assert_eq!(rested.due(&ids(&["w1", "w2"]), 40 * MINUTE), nobody);
    assert_eq!(rested.due(&ids(&["w1", "w2"]), 60 * MINUTE), ["w1"]);
    assert_eq!(rested.due(&ids(&["w2"]), 100 * MINUTE), ["w2"]);
}
