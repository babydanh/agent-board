//! Real git for the projects tests: repos in temp folders, run with an empty global config and no
//! system config, so nothing of the user's setup is read or written.

use std::path::Path;
use std::process::Command;

use crate::ledger::db::{EventRow, PendingRow, SessionRow};
use crate::ledger::git::{Git, RepoScan};
use crate::ledger::process::{RunOptions, RunResult};

use super::test_support::TempDir;
use super::tree::{Fut, TreeNode, TreeSource};

/// A temp root with an empty git config; repos live under it.
pub(crate) struct GitWorld {
    pub(crate) root: TempDir,
    pub(crate) env: Vec<(String, String)>,
}

impl GitWorld {
    pub(crate) fn new(name: &str) -> Self {
        let root = TempDir::new(name);
        let config = root.path().join("empty.gitconfig");
        std::fs::write(&config, "").unwrap();
        let home = root.path().to_string_lossy().into_owned();
        let pairs = [
            ("GIT_CONFIG_GLOBAL", config.to_string_lossy().into_owned()),
            ("GIT_CONFIG_NOSYSTEM", "1".to_owned()),
            ("HOME", home.clone()),
            ("USERPROFILE", home),
            ("GIT_TERMINAL_PROMPT", "0".to_owned()),
            ("GIT_AUTHOR_NAME", "Tester".to_owned()),
            ("GIT_AUTHOR_EMAIL", "tester@example.invalid".to_owned()),
            ("GIT_COMMITTER_NAME", "Tester".to_owned()),
            ("GIT_COMMITTER_EMAIL", "tester@example.invalid".to_owned()),
        ];
        let env = pairs
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect();
        Self { root, env }
    }

    /// A path under the root, as text.
    pub(crate) fn path(&self, parts: &[&str]) -> String {
        self.root.join(parts)
    }

    /// Runs git in `cwd` and returns its trimmed stdout; a failure fails the test.
    pub(crate) fn git(&self, cwd: &str, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(args)
            .current_dir(cwd)
            .envs(self.env.iter().map(|(key, value)| (key, value)))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    /// A new repo on `main` with one commit of `files`.
    pub(crate) fn repo(&self, name: &str, files: &[(&str, &str)]) -> String {
        let repo = self.path(&[name]);
        std::fs::create_dir_all(&repo).unwrap();
        self.git(&repo, &["init", "-q", "-b", "main"]);
        self.commit(&repo, files, "first");
        repo
    }

    /// Writes `files` and commits them all.
    pub(crate) fn commit(&self, repo: &str, files: &[(&str, &str)], message: &str) {
        for (name, content) in files {
            write_file(repo, name, content);
        }
        self.git(repo, &["add", "-A"]);
        self.git(repo, &["commit", "-q", "-m", message]);
    }

    /// The tree source the engines read git through, with this world's environment.
    pub(crate) fn source(&self) -> RealGit<'_> {
        RealGit { world: self }
    }
}

pub(crate) fn write_file(repo: &str, name: &str, content: &str) {
    let path = Path::new(repo).join(name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, content).unwrap();
}

/// A tree node of `kind` with an id and a path.
pub(crate) fn node(kind: &str, id: &str, path: &str) -> TreeNode {
    TreeNode::default()
        .with_text("id", id)
        .with_text("kind", kind.to_owned())
        .with_text("path", path)
}

/// Git as production runs it (`--no-optional-locks -C cwd`), nothing else.
pub(crate) struct RealGit<'a> {
    world: &'a GitWorld,
}

impl TreeSource for RealGit<'_> {
    fn session_rows(&self) -> Vec<SessionRow> {
        Vec::new()
    }

    fn event_rows(&self, _since: &str) -> Vec<EventRow> {
        Vec::new()
    }

    fn pending_rows(&self) -> Vec<PendingRow> {
        Vec::new()
    }

    fn git<'a>(
        &'a self,
        cwd: &'a str,
        args: &'a [&'a str],
        options: &'a RunOptions<'a>,
    ) -> Fut<'a, RunResult> {
        Box::pin(async move {
            let env: Vec<(&str, &str)> = self
                .world
                .env
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_str()))
                .collect();
            let options = RunOptions {
                env: &env,
                ..*options
            };
            let git = Git {
                program: vec!["git".to_owned()],
            };
            git.run(cwd, args, &options).await
        })
    }

    fn read_repo<'a>(&'a self, _repo: &'a str) -> Fut<'a, RepoScan> {
        Box::pin(async { RepoScan::NotRepo })
    }
}
