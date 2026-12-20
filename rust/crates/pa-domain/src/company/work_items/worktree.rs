//! Port of the pure parts of `server/src/company/workItems/squadWorktree.ts` (tests:
//! `server/__tests__/squadWorktree.test.ts`, ported in `worktree_tests.rs`): isolated git worktrees
//! for squad editing items. Node runs git itself; here each sequence is a step machine. The caller
//! runs every `CommandPlan` the machine returns (argv, no shell) and feeds the `CommandResult` back,
//! until the machine is `Done`. `runCommand` (process spawning) is the service's.

use pa_protocol::messages::WorkItemWorktree;

use super::js::{js_trim, node_join, split_lines};
use super::scheduler::{checkout_key, is_inside_repo};

/// A worktree the squad created for one editing item.
pub type SquadWorktree = WorkItemWorktree;

/// The outcome of one external command. A program that failed to start reads as code 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandResult {
    /// The exit code.
    pub code: i32,
    /// What it printed on stdout.
    pub stdout: String,
    /// What it printed on stderr.
    pub stderr: String,
}

/// One program to run with argv in `cwd`, giving up after `timeout_ms`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandPlan {
    /// The program.
    pub file: String,
    /// Its arguments.
    pub args: Vec<String>,
    /// Where to run it.
    pub cwd: String,
    /// How long it may run.
    pub timeout_ms: u64,
}

/// What a step machine asks for next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step<T> {
    /// Run this command and pass its result to the next `step`.
    Run(CommandPlan),
    /// The sequence is over.
    Done(T),
}

const FETCH_TIMEOUT_MS: u64 = 120_000;
/// git-wt may run the user's hooks, such as an install step, so it gets the longest wait.
const WORKTREE_TIMEOUT_MS: u64 = 300_000;
const LIST_TIMEOUT_MS: u64 = 30_000;

fn plan(file: &str, args: &[&str], cwd: &str, timeout_ms: u64) -> CommandPlan {
    CommandPlan {
        file: file.to_owned(),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        cwd: cwd.to_owned(),
        timeout_ms,
    }
}

/// `requireOk`: the error with the first line of git's own message when a command failed.
fn require_ok(result: Option<&CommandResult>, what: &str) -> Result<(), String> {
    let Some(result) = result else {
        return Err(format!("{what} lỗi"));
    };
    if result.code == 0 {
        return Ok(());
    }
    let stderr = js_trim(&result.stderr);
    let text = if stderr.is_empty() {
        js_trim(&result.stdout)
    } else {
        stderr
    };
    let first = split_lines(text).first().copied().unwrap_or("");
    Err(if first.is_empty() {
        format!("{what} lỗi")
    } else {
        format!("{what} lỗi: {first}")
    })
}

/// What the create machine is waiting for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CreateStage {
    Start,
    Fetch,
    List,
    Switch,
    Relist,
    Add,
    Finished,
}

/// Where the create machine stands, with what it needs to finish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SquadWorktreeOptions {
    /// The repo the item works in; the worktree is made from it.
    pub repo: String,
    /// The folder root. The worktree must sit inside it.
    pub folder_root: String,
    /// The first eight characters of the item id: part of the worktree and branch names.
    pub short_id: String,
    /// Full path of git-wt when it is installed; `None` means plain git.
    pub git_wt: Option<String>,
}

/// `createSquadWorktree` as a step machine: fetch origin, reuse the worktree already on the squad
/// branch or make one (git-wt, else plain git under `<repo>/.worktrees/`), then check it sits in
/// the folder. Ends with the worktree, or the reason it could not be made.
#[derive(Debug, Clone)]
pub struct CreateSquadWorktree {
    options: SquadWorktreeOptions,
    branch: String,
    stage: CreateStage,
}

impl CreateSquadWorktree {
    /// A machine for one item's worktree.
    #[must_use]
    pub fn new(options: SquadWorktreeOptions) -> Self {
        let branch = match options.git_wt {
            None => format!("squad/{}", options.short_id),
            Some(_) => format!("squad-{}", options.short_id),
        };
        Self {
            options,
            branch,
            stage: CreateStage::Start,
        }
    }

    /// The path plain git puts the worktree at.
    fn plain_path(&self) -> String {
        node_join(&[
            &self.options.repo,
            ".worktrees",
            &format!("squad-{}", self.options.short_id),
        ])
    }

    fn run(
        &mut self,
        stage: CreateStage,
        plan: CommandPlan,
    ) -> Step<Result<SquadWorktree, String>> {
        self.stage = stage;
        Step::Run(plan)
    }

    fn done(
        &mut self,
        outcome: Result<SquadWorktree, String>,
    ) -> Step<Result<SquadWorktree, String>> {
        self.stage = CreateStage::Finished;
        Step::Done(outcome)
    }

    fn list_plan(&self) -> CommandPlan {
        plan(
            "git",
            &["worktree", "list", "--porcelain"],
            &self.options.repo,
            LIST_TIMEOUT_MS,
        )
    }

    /// The worktree, once it is known to sit in the folder.
    fn finish(&mut self, path: String) -> Step<Result<SquadWorktree, String>> {
        let root = &self.options.folder_root;
        // git-wt puts a repo's worktrees in the sibling `<repo>.worktrees`. When the folder is that
        // repo itself, the sibling belongs to the folder too.
        let folder_is_repo = checkout_key(&self.options.repo) == checkout_key(root);
        let sibling = format!("{}.worktrees", root.trim_end_matches(['\\', '/']));
        let inside = is_inside_repo(Some(&path), root)
            || (folder_is_repo && is_inside_repo(Some(&path), &sibling));
        if !inside {
            return self.done(Err(format!("worktree nằm ngoài thư mục của đội ({path})")));
        }
        let branch = self.branch.clone();
        self.done(Ok(SquadWorktree { path, branch }))
    }

    /// The next command to run, given the result of the last one (`None` on the first call).
    pub fn step(&mut self, last: Option<&CommandResult>) -> Step<Result<SquadWorktree, String>> {
        let repo = self.options.repo.clone();
        match self.stage {
            CreateStage::Start => self.run(
                CreateStage::Fetch,
                plan("git", &["fetch", "origin"], &repo, FETCH_TIMEOUT_MS),
            ),
            CreateStage::Fetch => {
                if let Err(error) = require_ok(last, "git fetch origin") {
                    self.done(Err(error))
                } else {
                    let listing = self.list_plan();
                    self.run(CreateStage::List, listing)
                }
            }
            CreateStage::List => self.after_list(last),
            CreateStage::Switch => {
                if let Err(error) = require_ok(last, "git-wt switch") {
                    self.done(Err(error))
                } else {
                    let listing = self.list_plan();
                    self.run(CreateStage::Relist, listing)
                }
            }
            CreateStage::Relist => match require_ok(last, "git worktree list") {
                Err(error) => self.done(Err(error)),
                Ok(()) => {
                    match last.and_then(|result| worktree_on_branch(&result.stdout, &self.branch)) {
                        Some(path) => self.finish(path),
                        None => self.done(Err(
                            "git-wt chạy xong nhưng không thấy worktree của nhánh".to_owned(),
                        )),
                    }
                }
            },
            CreateStage::Add => {
                if let Err(error) = require_ok(last, "git worktree add") {
                    self.done(Err(error))
                } else {
                    let path = self.plain_path();
                    self.finish(path)
                }
            }
            CreateStage::Finished => Step::Done(Err("worktree đã xong".to_owned())),
        }
    }

    fn after_list(&mut self, last: Option<&CommandResult>) -> Step<Result<SquadWorktree, String>> {
        if let Err(error) = require_ok(last, "git worktree list") {
            return self.done(Err(error));
        }
        if let Some(path) = last.and_then(|result| worktree_on_branch(&result.stdout, &self.branch))
        {
            return self.finish(path);
        }
        let repo = self.options.repo.clone();
        if let Some(git_wt) = self.options.git_wt.clone() {
            let args = [
                "switch",
                "-c",
                self.branch.as_str(),
                "--base",
                "origin/main",
                "--no-cd",
                "-y",
            ];
            self.run(
                CreateStage::Switch,
                plan(&git_wt, &args, &repo, WORKTREE_TIMEOUT_MS),
            )
        } else {
            let path = self.plain_path();
            let args = [
                "worktree",
                "add",
                "-b",
                self.branch.as_str(),
                path.as_str(),
                "origin/main",
            ];
            let add = plan("git", &args, &repo, WORKTREE_TIMEOUT_MS);
            self.run(CreateStage::Add, add)
        }
    }
}

/// What a cleanup did: the worktree was removed, or it was refused for the reason named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorktreeRemoval {
    /// The worktree is gone.
    Removed,
    /// It holds uncommitted work.
    Dirty,
    /// Its branch is not in origin/main.
    Unmerged,
}

/// What a removal needs.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoveWorktreeOptions {
    /// The repo the worktree was made from.
    pub repo: String,
    /// The worktree.
    pub worktree: SquadWorktree,
    /// Full path of git-wt when it is installed; `None` means plain git.
    pub git_wt: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RemoveStage {
    Start,
    Status,
    Diff,
    Checkout,
    StatusAfter,
    MergeBase,
    Tree,
    MergeTree,
    Remove,
    Finished,
}

/// `removeSquadWorktree` as a step machine: removes one squad worktree once nothing in it is lost
/// (no uncommitted change; its branch in origin/main by ancestry or content). Never forces. Files
/// that differ only in line endings are put back first.
#[derive(Debug, Clone)]
pub struct RemoveSquadWorktree {
    options: RemoveWorktreeOptions,
    stage: RemoveStage,
    files: Vec<String>,
    tree: Option<String>,
}

impl RemoveSquadWorktree {
    /// A machine for one worktree.
    #[must_use]
    pub fn new(options: RemoveWorktreeOptions) -> Self {
        Self {
            options,
            stage: RemoveStage::Start,
            files: Vec::new(),
            tree: None,
        }
    }

    fn run(
        &mut self,
        stage: RemoveStage,
        plan: CommandPlan,
    ) -> Step<Result<WorktreeRemoval, String>> {
        self.stage = stage;
        Step::Run(plan)
    }

    fn done(
        &mut self,
        outcome: Result<WorktreeRemoval, String>,
    ) -> Step<Result<WorktreeRemoval, String>> {
        self.stage = RemoveStage::Finished;
        Step::Done(outcome)
    }

    fn status_plan(&self) -> CommandPlan {
        plan(
            "git",
            &["status", "--porcelain"],
            &self.options.worktree.path,
            LIST_TIMEOUT_MS,
        )
    }

    fn merge_base(&mut self) -> Step<Result<WorktreeRemoval, String>> {
        let args = [
            "merge-base",
            "--is-ancestor",
            self.options.worktree.branch.as_str(),
            "origin/main",
        ];
        let merge_base = plan("git", &args, &self.options.repo, LIST_TIMEOUT_MS);
        self.run(RemoveStage::MergeBase, merge_base)
    }

    fn remove(&mut self) -> Step<Result<WorktreeRemoval, String>> {
        let worktree = &self.options.worktree;
        let removal = match &self.options.git_wt {
            None => plan(
                "git",
                &["worktree", "remove", &worktree.path],
                &self.options.repo,
                LIST_TIMEOUT_MS,
            ),
            Some(git_wt) => plan(
                git_wt,
                &["remove", &worktree.branch, "-y"],
                &self.options.repo,
                WORKTREE_TIMEOUT_MS,
            ),
        };
        self.run(RemoveStage::Remove, removal)
    }

    /// The next command to run, given the result of the last one (`None` on the first call).
    pub fn step(&mut self, last: Option<&CommandResult>) -> Step<Result<WorktreeRemoval, String>> {
        match self.stage {
            RemoveStage::Start => {
                let status = self.status_plan();
                self.run(RemoveStage::Status, status)
            }
            RemoveStage::Status => self.after_status(last),
            RemoveStage::Diff => {
                if last.is_none_or(|result| result.code != 0) {
                    return self.done(Ok(WorktreeRemoval::Dirty));
                }
                let mut args = vec!["checkout", "--"];
                args.extend(self.files.iter().map(String::as_str));
                let checkout = plan("git", &args, &self.options.worktree.path, LIST_TIMEOUT_MS);
                self.run(RemoveStage::Checkout, checkout)
            }
            RemoveStage::Checkout => {
                if let Err(error) = require_ok(last, "git checkout") {
                    self.done(Err(error))
                } else {
                    let status = self.status_plan();
                    self.run(RemoveStage::StatusAfter, status)
                }
            }
            RemoveStage::StatusAfter => match require_ok(last, "git status") {
                Err(error) => self.done(Err(error)),
                Ok(()) if last.is_some_and(|result| js_trim(&result.stdout).is_empty()) => {
                    self.merge_base()
                }
                Ok(()) => self.done(Ok(WorktreeRemoval::Dirty)),
            },
            RemoveStage::MergeBase => self.after_merge_base(last),
            RemoveStage::Tree => {
                self.tree = last
                    .filter(|result| result.code == 0)
                    .map(|result| js_trim(&result.stdout).to_owned());
                let args = [
                    "merge-tree",
                    "--write-tree",
                    "origin/main",
                    self.options.worktree.branch.as_str(),
                ];
                let merge_tree = plan("git", &args, &self.options.repo, LIST_TIMEOUT_MS);
                self.run(RemoveStage::MergeTree, merge_tree)
            }
            RemoveStage::MergeTree => {
                let merged = last.filter(|result| result.code == 0).map(|result| {
                    split_lines(&result.stdout)
                        .first()
                        .copied()
                        .unwrap_or("")
                        .to_owned()
                });
                match (&self.tree, merged) {
                    (Some(tree), Some(merged)) if *tree == merged => self.remove(),
                    _ => self.done(Ok(WorktreeRemoval::Unmerged)),
                }
            }
            RemoveStage::Remove => {
                let what = if self.options.git_wt.is_none() {
                    "git worktree remove"
                } else {
                    "git-wt remove"
                };
                match require_ok(last, what) {
                    Err(error) => self.done(Err(error)),
                    Ok(()) => self.done(Ok(WorktreeRemoval::Removed)),
                }
            }
            RemoveStage::Finished => Step::Done(Err("worktree đã xong".to_owned())),
        }
    }

    fn after_status(
        &mut self,
        last: Option<&CommandResult>,
    ) -> Step<Result<WorktreeRemoval, String>> {
        if let Err(error) = require_ok(last, "git status") {
            return self.done(Err(error));
        }
        let stdout = last.map_or_default(|result| result.stdout.as_str());
        let entries: Vec<&str> = stdout
            .split('\n')
            .filter(|line| !js_trim(line).is_empty())
            .collect();
        if entries.is_empty() {
            return self.merge_base();
        }
        // Only " M" (modified in the working tree, nothing staged) can be a line-ending rewrite.
        if !entries.iter().all(|line| line.starts_with(" M ")) {
            return self.done(Ok(WorktreeRemoval::Dirty));
        }
        self.files = entries.iter().map(|line| line[3..].to_owned()).collect();
        let diff = plan(
            "git",
            &["diff", "--ignore-cr-at-eol", "--quiet"],
            &self.options.worktree.path,
            LIST_TIMEOUT_MS,
        );
        self.run(RemoveStage::Diff, diff)
    }

    fn after_merge_base(
        &mut self,
        last: Option<&CommandResult>,
    ) -> Step<Result<WorktreeRemoval, String>> {
        let code = last.map_or(1, |result| result.code);
        // Exit 1 means the branch has commits origin/main lacks by hash; anything else is a failed check.
        if code != 0
            && code != 1
            && let Err(error) = require_ok(last, "git merge-base")
        {
            return self.done(Err(error));
        }
        if code == 1 {
            let tree = plan(
                "git",
                &["rev-parse", "origin/main^{tree}"],
                &self.options.repo,
                LIST_TIMEOUT_MS,
            );
            return self.run(RemoveStage::Tree, tree);
        }
        self.remove()
    }
}

/// The path of the worktree that has `branch` checked out, read from `git worktree list --porcelain`.
#[must_use]
pub fn worktree_on_branch(porcelain: &str, branch: &str) -> Option<String> {
    let wanted = format!("branch refs/heads/{branch}");
    let mut path: Option<&str> = None;
    for line in split_lines(porcelain) {
        if let Some(rest) = line.strip_prefix("worktree ") {
            path = Some(rest);
        } else if line == wanted && path.is_some() {
            return path.map(str::to_owned);
        } else if line.is_empty() {
            path = None;
        }
    }
    None
}

/// `findOnPath`: full path of a program on `path_value` (the PATH the caller read), or `None`. On
/// Windows the name gets `.exe`. `exists` says whether a file is there.
pub fn find_on_path(
    name: &str,
    path_value: Option<&str>,
    exists: impl Fn(&str) -> bool,
) -> Option<String> {
    let (suffix, delimiter) = if cfg!(windows) {
        (".exe", ';')
    } else {
        ("", ':')
    };
    path_value
        .unwrap_or("")
        .split(delimiter)
        .filter(|dir| !dir.is_empty())
        .map(|dir| node_join(&[dir, &format!("{name}{suffix}")]))
        .find(|candidate| exists(candidate))
}
