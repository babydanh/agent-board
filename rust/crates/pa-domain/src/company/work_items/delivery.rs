//! Port of the pure parts of `server/src/company/workItems/workItemDelivery.ts` (tests:
//! `server/__tests__/workItemDelivery.test.ts`, ported in `delivery_tests.rs`): how far an item's
//! branch has travelled toward production, and what is missing. "In" is a content test, not
//! ancestry: a branch is in a target when merging it into the target leaves the target's tree as it
//! is. Node runs git itself; here `ProbeDelivery` is a step machine the caller drives with the
//! results of the git commands it asks for.

use pa_protocol::messages::{WorkItemDelivery, WorkItemDeliveryStage};
use serde_json::Value;

use super::js::{js_number, js_trim, json_integer, split_lines, utf16_slice};
use super::worktree::{CommandPlan, CommandResult, SquadWorktree, Step};

const GIT_TIMEOUT_MS: u64 = 30_000;
const FETCH_TIMEOUT_MS: u64 = 120_000;
const SCRIPTS: &str = "C:\\Users\\GIGABYTE\\.omp\\scripts";
/// Longest next step kept from a stored delivery, in UTF-16 code units.
const NEXT_STEP_MAX: usize = 600;

/// What git said about one branch, before it is turned into a stage and a next step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryFacts {
    /// The branch.
    pub branch: String,
    /// The worktree path, or `None` when its directory is gone.
    pub worktree_path: Option<String>,
    /// Uncommitted files, the tool baseline aside.
    pub dirty_files: i64,
    /// Commits on the branch that origin/main lacks.
    pub commits_ahead: i64,
    /// Whether the branch's content is in origin/main.
    pub in_main: bool,
    /// Whether it is in origin/staging; `None` when the repo has no origin/staging.
    pub in_staging: Option<bool>,
}

/// What a probe found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeliveryProbeOutcome {
    /// The facts.
    Facts(DeliveryFacts),
    /// The branch no longer exists, or origin/main is unknown (Node's `undefined`).
    Gone,
    /// A check could not run, so the caller keeps what it knew (Node's `null`).
    Unknown,
}

/// The wire name of a stage.
#[must_use]
pub fn stage_name(stage: WorkItemDeliveryStage) -> &'static str {
    match stage {
        WorkItemDeliveryStage::Uncommitted => "uncommitted",
        WorkItemDeliveryStage::NoCommits => "no_commits",
        WorkItemDeliveryStage::Branch => "branch",
        WorkItemDeliveryStage::Staging => "staging",
        WorkItemDeliveryStage::Main => "main",
    }
}

fn stage_from_name(name: &str) -> Option<WorkItemDeliveryStage> {
    match name {
        "uncommitted" => Some(WorkItemDeliveryStage::Uncommitted),
        "no_commits" => Some(WorkItemDeliveryStage::NoCommits),
        "branch" => Some(WorkItemDeliveryStage::Branch),
        "staging" => Some(WorkItemDeliveryStage::Staging),
        "main" => Some(WorkItemDeliveryStage::Main),
        _ => None,
    }
}

/// The stage a branch has reached; uncommitted work comes first, whatever else is true.
#[must_use]
pub fn delivery_stage(facts: &DeliveryFacts) -> WorkItemDeliveryStage {
    if facts.dirty_files > 0 {
        WorkItemDeliveryStage::Uncommitted
    } else if facts.in_main {
        WorkItemDeliveryStage::Main
    } else if facts.commits_ahead == 0 {
        WorkItemDeliveryStage::NoCommits
    } else if facts.in_staging == Some(true) {
        WorkItemDeliveryStage::Staging
    } else {
        WorkItemDeliveryStage::Branch
    }
}

/// One line naming what is missing and the command that fixes it, with the real path and branch.
#[must_use]
pub fn delivery_next_step(facts: &DeliveryFacts, stage: WorkItemDeliveryStage) -> String {
    let branch = &facts.branch;
    let where_ = facts.worktree_path.clone().unwrap_or_else(|| {
        format!(
            "nhánh {branch} (worktree đã dọn: mở lại bằng git worktree add <đường dẫn> {branch})"
        )
    });
    let checkout = facts
        .worktree_path
        .as_deref()
        .unwrap_or("<worktree mở lại từ nhánh>");
    match stage {
        WorkItemDeliveryStage::Uncommitted => {
            // The committed part may already be on staging or in main: say so, and only ask for a resync.
            let landed = if facts.in_main {
                " Phần đã commit đã có trong origin/main; file chưa commit là thay đổi mới, commit xong thì gộp lại như một việc mới."
            } else if facts.in_staging == Some(true) {
                " Phần đã commit đã lên staging; commit xong thì chạy lại staging-sync để staging có bản mới."
            } else {
                " Commit xong mới lên staging."
            };
            format!(
                "Còn {} file chưa commit trong {where_}. Commit hẹp trên nhánh {branch} (git add đúng file, không git add .).{landed}",
                facts.dirty_files
            )
        }
        WorkItemDeliveryStage::NoCommits => format!(
            "Nhánh {branch} chưa có commit nào ngoài origin/main: chưa có gì để gộp. Agent cần làm và commit trên {where_}."
        ),
        WorkItemDeliveryStage::Branch => match facts.in_staging {
            None => format!(
                "Đã commit {} commit, repo không có nhánh staging. Lên main (deploy production): python {SCRIPTS}\\merge-lane.py {checkout} --check \"<test liên quan>\" --push",
                facts.commits_ahead
            ),
            Some(_) => format!(
                "Đã commit {} commit, chưa lên staging. Khi người dùng nói \"lên staging\": python {SCRIPTS}\\staging-sync.py {checkout} --branch {branch} (việc có phần Backend lẫn Web cùng tên nhánh thì truyền cả hai worktree; commit hết trước).",
                facts.commits_ahead
            ),
        },
        WorkItemDeliveryStage::Staging => format!(
            "Đã lên staging, chưa vào main. Kiểm trên staging.sporto.asia rồi lên main (deploy production): python {SCRIPTS}\\merge-lane.py {checkout} --check \"<test liên quan>\" --push"
        ),
        WorkItemDeliveryStage::Main => match &facts.worktree_path {
            None => "Đã vào origin/main. Xong hẳn.".to_owned(),
            Some(path) => {
                format!("Đã vào origin/main. Có thể bấm Dọn worktree ({path}); nhánh vẫn giữ.")
            }
        },
    }
}

/// The wire value for a set of facts, stamped with when they were read.
#[must_use]
pub fn to_delivery(facts: &DeliveryFacts, checked_at: &str) -> WorkItemDelivery {
    let stage = delivery_stage(facts);
    WorkItemDelivery {
        checked_at: checked_at.to_owned(),
        branch: facts.branch.clone(),
        stage,
        dirty_files: facts.dirty_files,
        commits_ahead: facts.commits_ahead,
        in_staging: facts.in_staging,
        in_main: facts.in_main,
        next_step: delivery_next_step(facts, stage),
    }
}

/// A stored delivery read back from the file; anything malformed is dropped (`None`) and checked again.
#[must_use]
pub fn parse_delivery(value: &Value) -> Option<WorkItemDelivery> {
    let map = value.as_object()?;
    let count = |key: &str| map.get(key).and_then(json_integer).filter(|n| *n >= 0);
    let checked_at = map.get("checkedAt")?.as_str()?;
    let branch = map
        .get("branch")?
        .as_str()
        .filter(|branch| !branch.is_empty())?;
    let stage = stage_from_name(map.get("stage")?.as_str()?)?;
    let dirty_files = count("dirtyFiles")?;
    let commits_ahead = count("commitsAhead")?;
    let in_main = map.get("inMain")?.as_bool()?;
    let in_staging = match map.get("inStaging")? {
        Value::Null => None,
        Value::Bool(flag) => Some(*flag),
        _ => return None,
    };
    let next_step = map.get("nextStep")?.as_str()?;
    Some(WorkItemDelivery {
        checked_at: checked_at.to_owned(),
        branch: branch.to_owned(),
        stage,
        dirty_files,
        commits_ahead,
        in_staging,
        in_main,
        next_step: utf16_slice(next_step, 0, Some(NEXT_STEP_MAX)).to_owned(),
    })
}

/// Whether two deliveries say the same thing, origin fetch time included.
#[must_use]
pub fn same_delivery(left: Option<&WorkItemDelivery>, right: Option<&WorkItemDelivery>) -> bool {
    left == right
}

/// The command that brings origin's refs up to date (`fetchOrigin`).
#[must_use]
pub fn fetch_origin_plan(repo: &str) -> CommandPlan {
    git_plan(
        repo,
        &["fetch", "origin", "--quiet", "--prune"],
        FETCH_TIMEOUT_MS,
    )
}

/// Whether that fetch worked. False when git failed (network, auth): the refs stay as last fetched.
#[must_use]
pub fn fetch_succeeded(result: &CommandResult) -> bool {
    result.code == 0
}

fn git_plan(cwd: &str, args: &[&str], timeout_ms: u64) -> CommandPlan {
    CommandPlan {
        file: "git".to_owned(),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        cwd: cwd.to_owned(),
        timeout_ms,
    }
}

/// `git(...)`: the trimmed stdout of a command that worked.
fn output(result: Option<&CommandResult>) -> Option<String> {
    result
        .filter(|result| result.code == 0)
        .map(|result| js_trim(&result.stdout).to_owned())
}

/// Whether a porcelain status line names the tool baseline file, which never counts as dirty.
fn is_ignored_dirty(line: &str) -> bool {
    let path = js_trim(utf16_slice(line, 3, None)).replace('\\', "/");
    path == ".ripwire_quality_baseline" || path.ends_with("/.ripwire_quality_baseline")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProbeStage {
    Start,
    Branch,
    Main,
    Ahead,
    Staging,
    Status,
    MainTree,
    MainMerge,
    StagingTree,
    StagingMerge,
    Finished,
}

/// `probeDelivery` as a step machine: reads the facts for one item's branch from the repo (origin
/// refs as last fetched) and its worktree.
#[derive(Debug, Clone)]
pub struct ProbeDelivery {
    repo: String,
    worktree: SquadWorktree,
    worktree_present: bool,
    stage: ProbeStage,
    ahead: Option<f64>,
    has_staging: bool,
    dirty_files: i64,
    target_tree: Option<String>,
    in_main: bool,
}

impl ProbeDelivery {
    /// A probe of `worktree`'s branch in `repo`; `worktree_present` says whether its directory exists.
    #[must_use]
    pub fn new(repo: &str, worktree: &SquadWorktree, worktree_present: bool) -> Self {
        Self {
            repo: repo.to_owned(),
            worktree: worktree.clone(),
            worktree_present,
            stage: ProbeStage::Start,
            ahead: None,
            has_staging: false,
            dirty_files: 0,
            target_tree: None,
            in_main: false,
        }
    }

    fn run(&mut self, stage: ProbeStage, args: &[&str]) -> Step<DeliveryProbeOutcome> {
        self.stage = stage;
        Step::Run(git_plan(&self.repo, args, GIT_TIMEOUT_MS))
    }

    fn done(&mut self, outcome: DeliveryProbeOutcome) -> Step<DeliveryProbeOutcome> {
        self.stage = ProbeStage::Finished;
        Step::Done(outcome)
    }

    /// The next git command to run, given the result of the last one (`None` on the first call).
    pub fn step(&mut self, last: Option<&CommandResult>) -> Step<DeliveryProbeOutcome> {
        let branch = self.worktree.branch.clone();
        match self.stage {
            ProbeStage::Start => self.run(
                ProbeStage::Branch,
                &[
                    "rev-parse",
                    "--verify",
                    "--quiet",
                    &format!("refs/heads/{branch}"),
                ],
            ),
            ProbeStage::Branch | ProbeStage::Main if output(last).is_none() => {
                self.done(DeliveryProbeOutcome::Gone)
            }
            ProbeStage::Branch => self.run(
                ProbeStage::Main,
                &[
                    "rev-parse",
                    "--verify",
                    "--quiet",
                    "refs/remotes/origin/main",
                ],
            ),
            ProbeStage::Main => self.run(
                ProbeStage::Ahead,
                &["rev-list", "--count", &format!("origin/main..{branch}")],
            ),
            ProbeStage::Ahead => {
                self.ahead = output(last).and_then(|count| js_number(&count));
                self.run(
                    ProbeStage::Staging,
                    &[
                        "rev-parse",
                        "--verify",
                        "--quiet",
                        "refs/remotes/origin/staging",
                    ],
                )
            }
            ProbeStage::Staging => {
                self.has_staging = output(last).is_some();
                if !self.worktree_present {
                    return self.after_status(true, None);
                }
                self.stage = ProbeStage::Status;
                // Read raw: porcelain lines start with a status column that may be a space.
                Step::Run(git_plan(
                    &self.worktree.path,
                    &["status", "--porcelain"],
                    GIT_TIMEOUT_MS,
                ))
            }
            ProbeStage::Status => {
                self.after_status(last.is_some_and(|result| result.code == 0), last)
            }
            ProbeStage::MainTree | ProbeStage::StagingTree => {
                self.target_tree = output(last);
                let target = if self.stage == ProbeStage::MainTree {
                    "origin/main"
                } else {
                    "origin/staging"
                };
                let next = if self.stage == ProbeStage::MainTree {
                    ProbeStage::MainMerge
                } else {
                    ProbeStage::StagingMerge
                };
                self.run(next, &["merge-tree", "--write-tree", target, &branch])
            }
            ProbeStage::MainMerge => {
                self.in_main = self.content_in(last);
                if self.has_staging {
                    return self.run(
                        ProbeStage::StagingTree,
                        &["rev-parse", "origin/staging^{tree}"],
                    );
                }
                let facts = self.facts(None);
                self.done(DeliveryProbeOutcome::Facts(facts))
            }
            ProbeStage::StagingMerge => {
                let in_staging = self.content_in(last);
                let facts = self.facts(Some(in_staging));
                self.done(DeliveryProbeOutcome::Facts(facts))
            }
            ProbeStage::Finished => Step::Done(DeliveryProbeOutcome::Unknown),
        }
    }

    /// After `git status`: `status_ok` is false when it failed; `status` is `None` when the worktree
    /// is gone and no status ran.
    fn after_status(
        &mut self,
        status_ok: bool,
        status: Option<&CommandResult>,
    ) -> Step<DeliveryProbeOutcome> {
        // A check that could not run says nothing: "0 uncommitted files" would be a false all-clear.
        if !self.ahead.is_some_and(f64::is_finite) || !status_ok {
            return self.done(DeliveryProbeOutcome::Unknown);
        }
        let stdout = status.map_or("", |result| result.stdout.as_str());
        let dirty = split_lines(stdout)
            .into_iter()
            .filter(|line| !js_trim(line).is_empty() && !is_ignored_dirty(line))
            .count();
        self.dirty_files = i64::try_from(dirty).unwrap_or(i64::MAX);
        self.run(ProbeStage::MainTree, &["rev-parse", "origin/main^{tree}"])
    }

    /// Whether merging the branch into the target left the target's tree as it was.
    fn content_in(&self, merged: Option<&CommandResult>) -> bool {
        let merged = output(merged);
        match (&self.target_tree, merged) {
            (Some(tree), Some(merged)) => split_lines(&merged)
                .first()
                .is_some_and(|first| first == tree),
            _ => false,
        }
    }

    fn facts(&self, in_staging: Option<bool>) -> DeliveryFacts {
        #[allow(clippy::cast_possible_truncation)]
        let commits_ahead = self.ahead.unwrap_or(0.0) as i64;
        DeliveryFacts {
            branch: self.worktree.branch.clone(),
            worktree_path: self.worktree_present.then(|| self.worktree.path.clone()),
            dirty_files: self.dirty_files,
            commits_ahead,
            in_main: self.in_main,
            in_staging,
        }
    }
}
