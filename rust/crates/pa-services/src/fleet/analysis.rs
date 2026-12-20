//! `branchAnalysis.ts` (with the part of `branchCompareEngine.ts` it reads): which local and
//! cloud work branches change the same files, and whether their merge is clean. One analysis
//! runs at a time per Rust host process; a snapshot never waits for it.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use regex::Regex;
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use super::branch_pr::{github_repository, local_git};
use super::cloud::{CloudControl, GitOptions, RemoteGit, futures_join};
use super::consts::STALE_AFTER_MS;
use super::snapshot::{items, number, text};
use crate::ledger::process::RunResult;
use crate::library::jsre::{locale_compare, re};

const BASE_REF: &str = "origin/main";
const MAX_BRANCHES_PER_CYCLE: usize = 12;
const MAX_PAIR_COMPARISONS: usize = 20;
const MAX_CACHED_ANALYSES: usize = 128;
const BRANCH_CONCURRENCY: usize = 3;
const COMPARE_TIMEOUT_MS: u64 = 30_000;
const COMPARE_MAX_BYTES: usize = 2 * 1024 * 1024;
static SHA: LazyLock<Regex> = LazyLock::new(|| re("^[0-9a-fA-F]{40,64}$"));

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A `GitRunner`: this computer's git, or one cloud machine's.
#[derive(Clone)]
pub(crate) enum Git {
    Local,
    Remote(RemoteGit),
}

impl Git {
    pub(crate) async fn run(
        &self,
        cwd: &str,
        argv: &[&str],
        timeout_ms: u64,
        ok_codes: &[i64],
        max_bytes: usize,
    ) -> RunResult {
        let argv: Vec<String> = argv.iter().map(|word| (*word).to_owned()).collect();
        match self {
            Self::Local => local_git(cwd, &argv, timeout_ms, ok_codes, max_bytes).await,
            Self::Remote(remote) => {
                remote
                    .run(
                        cwd,
                        &argv,
                        &GitOptions {
                            timeout_ms,
                            ok_codes,
                            max_bytes,
                        },
                    )
                    .await
            }
        }
    }
}

/// What a failed compare step means to the analysis: nothing, the compare is unusable.
struct Failed;

async fn checked(git: &Git, cwd: &str, argv: &[&str], max_bytes: usize) -> Result<String, Failed> {
    let result = git
        .run(cwd, argv, COMPARE_TIMEOUT_MS, &[0], max_bytes)
        .await;
    if result.timed_out || !result.ok || result.truncated {
        return Err(Failed);
    }
    Ok(result.stdout)
}

fn checked_branch(raw: &str) -> Result<String, Failed> {
    let branch = raw.trim();
    let bad = branch
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '\0' | '~' | '^' | ':' | '?' | '*' | '[' | '\\'));
    if branch.is_empty()
        || branch.encode_utf16().count() > 255
        || branch.starts_with('-')
        || branch.contains("..")
        || bad
    {
        return Err(Failed);
    }
    Ok(branch.to_owned())
}

async fn resolve_branch(git: &Git, repo: &str, branch: &str) -> Result<String, Failed> {
    let reference = format!("{branch}^{{commit}}");
    let result = git
        .run(
            repo,
            &["rev-parse", "--verify", "--quiet", &reference],
            COMPARE_TIMEOUT_MS,
            &[0, 1],
            4096,
        )
        .await;
    let sha = result.stdout.trim();
    if result.timed_out || result.truncated || result.code != Some(0) || !SHA.is_match(sha) {
        return Err(Failed);
    }
    Ok(sha.to_owned())
}

/// `branchSide`: only whether it reads; the side itself is not used here.
async fn branch_side(git: &Git, repo: &str, branch: &str, head: &str) -> Result<(), Failed> {
    let worktrees = checked(git, repo, &["worktree", "list", "--porcelain"], 256 * 1024).await?;
    let mut checkout = None;
    let mut current = String::new();
    for line in crate::library::jsre::split_lines(&worktrees) {
        if let Some(path) = line.strip_prefix("worktree ") {
            current = crate::ledger::text::normalize_path(path);
        } else if line.strip_prefix("branch refs/heads/") == Some(branch) {
            checkout = Some(current.clone());
        }
    }
    if checkout.is_none() {
        let top = checked(git, repo, &["rev-parse", "--show-toplevel"], 4096).await?;
        let on = checked(git, repo, &["branch", "--show-current"], 4096).await?;
        if on.trim() == branch {
            checkout = Some(crate::ledger::text::normalize_path(top.trim()));
        }
    }
    checked(
        git,
        repo,
        &["log", "-1", "--format=%aI%x00%s", head],
        16 * 1024,
    )
    .await?;
    if let Some(checkout) = checkout {
        checked(
            git,
            &checkout,
            &["status", "--porcelain", "-z", "--untracked-files=all"],
            256 * 1024,
        )
        .await?;
    }
    Ok(())
}

async fn name_only(
    git: &Git,
    repo: &str,
    base: &str,
    head: &str,
) -> Result<HashSet<String>, Failed> {
    let out = checked(
        git,
        repo,
        &["diff", "--name-only", "-z", base, head, "--"],
        512 * 1024,
    )
    .await?;
    Ok(out
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect())
}

/// `mergeTree`: whether the merge is clean (the conflict blobs are read as Node reads them).
async fn merge_clean(git: &Git, repo: &str, a: &str, b: &str) -> Result<bool, Failed> {
    let result = git
        .run(
            repo,
            &[
                "merge-tree",
                "--write-tree",
                "--name-only",
                "--no-messages",
                "-z",
                a,
                b,
            ],
            COMPARE_TIMEOUT_MS,
            &[0, 1],
            COMPARE_MAX_BYTES,
        )
        .await;
    if result.timed_out || !result.ok || result.truncated {
        return Err(Failed);
    }
    if result.code == Some(0) {
        return Ok(true);
    }
    let mut parts = result.stdout.split('\0').filter(|part| !part.is_empty());
    let tree = parts.next().unwrap_or_default();
    if !SHA.is_match(tree) {
        return Err(Failed);
    }
    let mut seen = HashSet::new();
    for file in parts.filter(|file| seen.insert(*file)).take(100) {
        checked(
            git,
            repo,
            &["cat-file", "-p", &format!("{tree}:{file}")],
            256 * 1024,
        )
        .await?;
    }
    Ok(false)
}

/// What the analysis reads of `compareProjectBranches`.
struct Compared {
    head_a: String,
    head_b: String,
    in_b: Vec<String>,
    clean: bool,
}

/// `compareProjectBranches` for `repo` (already a known repo): the same git reads, in order.
async fn compare(
    git: &Git,
    repo: &str,
    branch_a: &str,
    branch_b: &str,
) -> Result<Compared, Failed> {
    let repo = crate::ledger::text::normalize_path(repo);
    let (branch_a, branch_b) = (checked_branch(branch_a)?, checked_branch(branch_b)?);
    let (head_a, head_b) = tokio::join!(
        resolve_branch(git, &repo, &branch_a),
        resolve_branch(git, &repo, &branch_b)
    );
    let (head_a, head_b) = (head_a?, head_b?);
    let merge_base = async {
        let result = git
            .run(
                &repo,
                &["merge-base", &head_a, &head_b],
                COMPARE_TIMEOUT_MS,
                &[0, 1],
                4096,
            )
            .await;
        if result.timed_out {
            return Err(Failed);
        }
        let sha = result.stdout.trim();
        Ok((result.code == Some(0) && SHA.is_match(sha)).then(|| sha.to_owned()))
    };
    let (side_a, side_b, base) = tokio::join!(
        branch_side(git, &repo, &branch_a, &head_a),
        branch_side(git, &repo, &branch_b, &head_b),
        merge_base
    );
    side_a?;
    side_b?;
    let base = base?;
    let range_a = format!("{head_b}..{head_a}");
    let range_b = format!("{head_a}..{head_b}");
    let format = "--format=%H%x00%s%x00%an%x00%aI";
    let (log_a, log_b) = (
        ["log", "--max-count=201", format, &range_a],
        ["log", "--max-count=201", format, &range_b],
    );
    let (only_a, only_b) = tokio::join!(
        checked(git, &repo, &log_a, 512 * 1024),
        checked(git, &repo, &log_b, 512 * 1024)
    );
    only_a?;
    only_b?;
    let in_b = match &base {
        None => Vec::new(),
        Some(base) => {
            let (a_files, b_files) = tokio::join!(
                name_only(git, &repo, base, &head_a),
                name_only(git, &repo, base, &head_b)
            );
            let (_, b_files) = (a_files?, b_files?);
            let mut in_b: Vec<String> = b_files.into_iter().collect();
            in_b.sort();
            in_b
        }
    };
    let clean = merge_clean(git, &repo, &head_a, &head_b).await?;
    Ok(Compared {
        head_a,
        head_b,
        in_b,
        clean,
    })
}

#[derive(Clone)]
struct Candidate {
    id: String,
    repo_key: String,
    repo: Value,
    repo_path: String,
    branch: String,
    head: Option<String>,
    origin_main: Option<String>,
    dirty: Vec<String>,
    ahead: f64,
    unpushed: Option<f64>,
    checkout: Option<String>,
    machine: Option<String>,
    path: Option<String>,
    git: Option<Git>,
}

#[derive(Clone)]
struct BranchFiles {
    head: String,
    base: String,
    committed: Vec<String>,
}

struct Analyzed {
    candidate: Candidate,
    files: BranchFiles,
    changed: Vec<String>,
}

struct Pair {
    left_id: String,
    right_id: String,
    left_branch: String,
    right_branch: String,
    files: Vec<String>,
    merge_clean: Option<bool>,
}

/// An insertion-ordered cache that forgets its oldest entry past 128 (`remember`).
struct Lru<T> {
    order: VecDeque<String>,
    values: HashMap<String, T>,
}

impl<T: Clone> Lru<T> {
    fn new() -> Self {
        Self {
            order: VecDeque::new(),
            values: HashMap::new(),
        }
    }

    fn get(&self, key: &str) -> Option<T> {
        self.values.get(key).cloned()
    }

    fn remember(&mut self, key: String, value: T) {
        self.order.retain(|known| *known != key);
        self.order.push_back(key.clone());
        self.values.insert(key, value);
        while self.values.len() > MAX_CACHED_ANALYSES {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.values.remove(&oldest);
        }
    }
}

type Callback = Box<dyn FnOnce() + Send>;

struct State {
    snapshot: Value,
    pending: Option<String>,
    completed: Option<String>,
    callbacks: Vec<Callback>,
}

/// `createFleetBranchAnalysisService`: one per Rust host process.
pub(crate) struct Analysis {
    state: Mutex<State>,
    branches: Mutex<Lru<BranchFiles>>,
    pairs: Mutex<Lru<Option<bool>>>,
    runners: Mutex<HashMap<String, Arc<OnceCell<Option<RemoteGit>>>>>,
}

impl Analysis {
    pub(crate) fn new() -> Self {
        Self {
            state: Mutex::new(State {
                snapshot: json!({ "analyses": [], "pending": false, "pairs": 0, "conflicts": 0 }),
                pending: None,
                completed: None,
                callbacks: Vec::new(),
            }),
            branches: Mutex::new(Lru::new()),
            pairs: Mutex::new(Lru::new()),
            runners: Mutex::new(HashMap::new()),
        }
    }

    /// `getSnapshot`.
    pub(crate) fn snapshot(&self) -> Value {
        lock(&self.state).snapshot.clone()
    }

    /// `schedule`: one analysis per input; `on_complete` runs when the pending one ends.
    /// Whether `on_complete` was kept (it runs once, when this input's analysis ends).
    pub(crate) fn schedule(
        self: &Arc<Self>,
        view: Option<Value>,
        response: Arc<Value>,
        cloud: Arc<CloudControl>,
        on_complete: Option<Callback>,
    ) -> bool {
        let key = input_key(view.as_ref(), &response);
        let kept = on_complete.is_some();
        {
            let mut state = lock(&self.state);
            if state.pending.as_deref() == Some(key.as_str()) {
                state.callbacks.extend(on_complete);
                return kept;
            }
            if state.pending.is_some() || state.completed.as_deref() == Some(key.as_str()) {
                return false;
            }
            state.pending = Some(key.clone());
            state.callbacks = on_complete.into_iter().collect();
            let (pairs, conflicts) = (
                state.snapshot["pairs"].clone(),
                state.snapshot["conflicts"].clone(),
            );
            state.snapshot =
                json!({ "analyses": [], "pending": true, "pairs": pairs, "conflicts": conflicts });
        }
        let me = Arc::clone(self);
        tokio::spawn(async move {
            let result = me.analyze(view.as_ref(), &response, &cloud).await;
            let notify = {
                let mut state = lock(&me.state);
                if state.pending.as_deref() != Some(key.as_str()) {
                    return;
                }
                state.completed = Some(key);
                state.snapshot = result;
                state.pending = None;
                std::mem::take(&mut state.callbacks)
            };
            for callback in notify {
                callback();
            }
        });
        kept
    }

    async fn remote(&self, cloud: &Arc<CloudControl>, machine: &str) -> Option<Git> {
        let cell = Arc::clone(lock(&self.runners).entry(machine.to_owned()).or_default());
        let runner = cell
            .get_or_init(|| async { cloud.git_runner(machine).await.ok() })
            .await
            .clone();
        if runner.is_none() {
            let mut runners = lock(&self.runners);
            if runners
                .get(machine)
                .is_some_and(|current| Arc::ptr_eq(current, &cell))
            {
                runners.remove(machine);
            }
        }
        runner.map(Git::Remote)
    }

    fn cached_summary(&self, candidate: &Candidate) -> Option<BranchFiles> {
        let (head, base) = (candidate.head.as_ref()?, candidate.origin_main.as_ref()?);
        lock(&self.branches).get(&format!("{head}\u{0}{base}"))
    }

    async fn against_main(&self, candidate: &Candidate, git: Option<&Git>) -> Option<BranchFiles> {
        if let Some(cached) = self.cached_summary(candidate) {
            return Some(cached);
        }
        let git = git?;
        let (head, base) = tokio::join!(
            resolve_sha(
                git,
                &candidate.repo_path,
                &candidate.branch,
                candidate.head.as_deref()
            ),
            resolve_sha(
                git,
                &candidate.repo_path,
                BASE_REF,
                candidate.origin_main.as_deref()
            )
        );
        let (head, base) = (head?, base?);
        if let Some(cached) = lock(&self.branches).get(&format!("{head}\u{0}{base}")) {
            return Some(cached);
        }
        let compared = compare(git, &candidate.repo_path, BASE_REF, &candidate.branch)
            .await
            .ok()?;
        let actual = BranchFiles {
            head: compared.head_b,
            base: compared.head_a,
            committed: compared.in_b,
        };
        lock(&self.branches).remember(
            format!("{}\u{0}{}", actual.head, actual.base),
            actual.clone(),
        );
        Some(actual)
    }

    async fn compare_pair(
        &self,
        left: &Analyzed,
        right: &Analyzed,
        cloud: &Arc<CloudControl>,
    ) -> Option<bool> {
        let mut heads = [left.files.head.clone(), right.files.head.clone()];
        heads.sort();
        let key = format!(
            "{}\u{0}{}\u{0}{}",
            left.candidate.repo_key, heads[0], heads[1]
        );
        if let Some(known) = lock(&self.pairs).get(&key) {
            return known;
        }
        for candidate in [&left.candidate, &right.candidate] {
            let git = match (&candidate.git, &candidate.machine) {
                (Some(git), _) => Some(git.clone()),
                (None, Some(machine)) => self.remote(cloud, machine).await,
                (None, None) => None,
            };
            let Some(git) = git else { continue };
            // A branch may not be fetched in the first clone: the other side's repository is tried next.
            if let Ok(compared) = compare(
                &git,
                &candidate.repo_path,
                &left.candidate.branch,
                &right.candidate.branch,
            )
            .await
            {
                lock(&self.pairs).remember(key, Some(compared.clean));
                return Some(compared.clean);
            }
        }
        lock(&self.pairs).remember(key, None);
        None
    }

    async fn analyze(
        &self,
        view: Option<&Value>,
        response: &Value,
        cloud: &Arc<CloudControl>,
    ) -> Value {
        let candidates = select(collect(view, response).await);
        let analyzed: Mutex<Vec<Analyzed>> = Mutex::new(Vec::new());
        run_limited(&candidates, |candidate| async {
            let mut git = candidate.git.clone();
            if self.cached_summary(candidate).is_none()
                && git.is_none()
                && let Some(machine) = &candidate.machine
            {
                git = self.remote(cloud, machine).await;
            }
            let Some(files) = self.against_main(candidate, git.as_ref()).await else {
                return;
            };
            let mut changed: Vec<String> = files
                .committed
                .iter()
                .chain(&candidate.dirty)
                .cloned()
                .collect::<HashSet<_>>()
                .into_iter()
                .collect();
            changed.sort();
            let mut candidate = candidate.clone();
            if git.is_some() {
                candidate.git = git;
            }
            lock(&analyzed).push(Analyzed {
                candidate,
                files,
                changed,
            });
        })
        .await;
        let mut analyzed = analyzed
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner);
        analyzed.sort_by(|a, b| locale_compare(&a.candidate.id, &b.candidate.id));
        let mut inputs: Vec<(usize, usize, Vec<String>)> = Vec::new();
        'outer: for (li, left) in analyzed.iter().enumerate() {
            for (ri, right) in analyzed.iter().enumerate().skip(li + 1) {
                if left.candidate.repo_key != right.candidate.repo_key {
                    continue;
                }
                let right_files: HashSet<&String> = right.changed.iter().collect();
                let files: Vec<String> = left
                    .changed
                    .iter()
                    .filter(|file| right_files.contains(file))
                    .cloned()
                    .collect();
                if files.is_empty() {
                    continue;
                }
                inputs.push((li, ri, files));
                if inputs.len() >= MAX_PAIR_COMPARISONS {
                    break 'outer;
                }
            }
        }
        let pairs: Mutex<Vec<Pair>> = Mutex::new(Vec::new());
        run_limited(&inputs, |(li, ri, files)| {
            let (left, right) = (&analyzed[*li], &analyzed[*ri]);
            async {
                let committed = files.iter().any(|file| {
                    left.files.committed.contains(file) && right.files.committed.contains(file)
                });
                let merge_clean = if committed {
                    self.compare_pair(left, right, cloud).await
                } else {
                    None
                };
                lock(&pairs).push(Pair {
                    left_id: left.candidate.id.clone(),
                    right_id: right.candidate.id.clone(),
                    left_branch: left.candidate.branch.clone(),
                    right_branch: right.candidate.branch.clone(),
                    files: files.clone(),
                    merge_clean,
                });
            }
        })
        .await;
        let mut pairs = pairs.into_inner().unwrap_or_else(PoisonError::into_inner);
        pairs.sort_by(|a, b| {
            locale_compare(&a.left_id, &b.left_id)
                .then_with(|| locale_compare(&a.right_id, &b.right_id))
        });
        let analyses: Vec<Value> = analyzed.iter().map(|entry| card(entry, &pairs)).collect();
        let conflicts = pairs
            .iter()
            .filter(|pair| pair.merge_clean == Some(false))
            .count();
        json!({ "analyses": analyses, "pending": false, "pairs": pairs.len(), "conflicts": conflicts })
    }
}

fn card(entry: &Analyzed, pairs: &[Pair]) -> Value {
    let candidate = &entry.candidate;
    let overlaps: Vec<Value> = pairs.iter().filter_map(|pair| {
        let other = if pair.left_id == candidate.id { &pair.right_branch } else if pair.right_id == candidate.id { &pair.left_branch } else { return None };
        Some(json!({ "branch": other, "files": pair.files.iter().take(20).collect::<Vec<_>>(), "mergeClean": pair.merge_clean }))
    }).collect();
    let conflict = overlaps
        .iter()
        .find(|overlap| overlap["mergeClean"] == Value::Bool(false));
    let unverified = overlaps
        .iter()
        .find(|overlap| overlap["mergeClean"].is_null());
    let suggestion = if let Some(conflict) = conflict {
        format!("Xử lý xung đột với nhánh {}", text(conflict, "branch"))
    } else if let Some(open) = unverified {
        format!("Kiểm tra xung đột với nhánh {}", text(open, "branch"))
    } else if !candidate.dirty.is_empty() {
        "Commit thay đổi trước khi push".to_owned()
    } else if candidate.unpushed.unwrap_or(candidate.ahead) > 0.0 {
        "Push nhánh".to_owned()
    } else if entry.changed.is_empty() {
        "Chưa có thay đổi so với origin/main".to_owned()
    } else {
        "Gộp qua merge-lane".to_owned()
    };
    let mut out = json!({
        "id": candidate.id, "repo": candidate.repo, "branch": candidate.branch,
        "changedFileCount": entry.changed.len(), "modules": main_modules(&entry.changed),
        "changedFiles": entry.changed.iter().take(40).collect::<Vec<_>>(), "overlaps": overlaps, "suggestion": suggestion,
    });
    for (key, value) in [
        ("checkout", &candidate.checkout),
        ("machine", &candidate.machine),
        ("path", &candidate.path),
    ] {
        if let Some(value) = value {
            out[key] = Value::from(value.as_str());
        }
    }
    out
}

fn main_modules(files: &[String]) -> Vec<Value> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for file in files {
        let segments: Vec<&str> = file.split('/').filter(|part| !part.is_empty()).collect();
        let name = if segments.len() == 1 {
            "(gốc)".to_owned()
        } else {
            segments[..2.min(segments.len().saturating_sub(1))].join("/")
        };
        match counts.iter_mut().find(|(known, _)| *known == name) {
            Some((_, count)) => *count += 1,
            None => counts.push((name, 1)),
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| locale_compare(&a.0, &b.0)));
    counts
        .into_iter()
        .take(3)
        .map(|(name, count)| json!({ "name": name, "count": count }))
        .collect()
}

async fn resolve_sha(
    git: &Git,
    repo: &str,
    reference: &str,
    reported: Option<&str>,
) -> Option<String> {
    if let Some(reported) = reported.filter(|sha| SHA.is_match(sha)) {
        return Some(reported.to_owned());
    }
    let target = format!("{reference}^{{commit}}");
    let result = git
        .run(
            repo,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                "--end-of-options",
                &target,
            ],
            5_000,
            &[0],
            4_096,
        )
        .await;
    let sha = result.stdout.trim();
    (result.ok && !result.truncated && SHA.is_match(sha)).then(|| sha.to_owned())
}

#[expect(clippy::too_many_lines, reason = "collectCandidates, step for step")]
async fn collect(view: Option<&Value>, response: &Value) -> Vec<Candidate> {
    let mut out = Vec::new();
    for repo in view.map_or_default(|view| items(view, "repos")) {
        let path = text(&repo, "repo").to_owned();
        let origin = local_git(
            &path,
            &[
                "remote".to_owned(),
                "get-url".to_owned(),
                "origin".to_owned(),
            ],
            5_000,
            &[0],
            4_096,
        )
        .await;
        let github = github_repository(if origin.ok && !origin.truncated {
            origin.stdout.trim()
        } else {
            ""
        });
        let repo_key = github.unwrap_or_else(|| format!("local:{path}"));
        for worktree in items(&repo, "worktrees") {
            let branch = text(&worktree, "branch");
            if worktree.get("isMain") == Some(&Value::Bool(true))
                || branch.is_empty()
                || worktree
                    .get("gitError")
                    .is_some_and(|error| !error.is_null())
            {
                continue;
            }
            out.push(Candidate {
                id: format!("local:{}:{branch}", text(&worktree, "path")),
                repo_key: repo_key.clone(),
                repo: repo.get("name").cloned().unwrap_or(Value::Null),
                repo_path: path.clone(),
                branch: branch.to_owned(),
                head: worktree
                    .get("head")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                origin_main: None,
                dirty: items(&worktree, "dirtyFiles")
                    .iter()
                    .map(|file| text(file, "path").to_owned())
                    .collect(),
                ahead: number(&worktree, "ahead"),
                unpushed: worktree.get("unpushed").and_then(Value::as_f64),
                checkout: Some(text(&worktree, "path").to_owned()),
                machine: None,
                path: None,
                git: Some(Git::Local),
            });
        }
    }
    let now = number(response, "now");
    for machine in items(response, "machines") {
        if now - number(&machine, "received_at") > STALE_AFTER_MS {
            continue;
        }
        let id = text(&machine, "agent_id");
        for repo in items(&machine, "repos") {
            let (Some(path), branch) = (
                repo.get("path").and_then(Value::as_str),
                text(&repo, "branch"),
            ) else {
                continue;
            };
            if branch.trim().is_empty() {
                continue;
            }
            let github = text(&repo, "github_repo");
            let sha = |key: &str| {
                repo.get(key)
                    .and_then(Value::as_str)
                    .filter(|sha| SHA.is_match(sha))
                    .map(str::to_owned)
            };
            out.push(Candidate {
                id: format!("cloud:{id}:{path}:{branch}"),
                repo_key: if github.is_empty() {
                    format!("cloud:{id}:{path}")
                } else {
                    github.to_owned()
                },
                repo: repo
                    .get("repo")
                    .filter(|name| !name.is_null())
                    .cloned()
                    .unwrap_or_else(|| Value::from(path)),
                repo_path: path.to_owned(),
                branch: branch.to_owned(),
                head: sha("head"),
                origin_main: sha("origin_main"),
                dirty: items(&repo, "dirty_files")
                    .iter()
                    .take(200)
                    .map(|file| file.as_str().unwrap_or_default().to_owned())
                    .collect(),
                ahead: number(&repo, "ahead"),
                unpushed: Some(number(&repo, "ahead")),
                checkout: None,
                machine: Some(id.to_owned()),
                path: Some(path.to_owned()),
                git: None,
            });
        }
    }
    out
}

fn select(candidates: Vec<Candidate>) -> Vec<Candidate> {
    let (local, cloud): (Vec<Candidate>, Vec<Candidate>) = candidates
        .into_iter()
        .partition(|candidate| candidate.checkout.is_some());
    let mut selected = Vec::new();
    for index in 0..6 {
        selected.extend(local.get(index).cloned());
        selected.extend(cloud.get(index).cloned());
    }
    let rest = local.iter().skip(6).chain(cloud.iter().skip(6));
    for candidate in rest {
        if selected.len() >= MAX_BRANCHES_PER_CYCLE {
            break;
        }
        selected.push(candidate.clone());
    }
    selected
}

/// `inputKey`: what makes two analyses the same.
fn input_key(view: Option<&Value>, response: &Value) -> String {
    let local: Vec<Value> = view
        .map_or_default(|view| items(view, "repos"))
        .iter()
        .flat_map(|repo| {
            items(repo, "worktrees").into_iter().map(move |worktree| {
                json!([
                    repo.get("repo"),
                    worktree.get("path"),
                    worktree.get("branch"),
                    worktree.get("head"),
                    worktree.get("dirtyCount")
                ])
            })
        })
        .collect();
    let machines: Vec<Value> = items(response, "machines")
        .iter()
        .map(|machine| {
            json!([
                machine.get("agent_id"),
                machine.get("received_at"),
                items(machine, "repos")
                    .iter()
                    .map(|repo| json!([
                        repo.get("path"),
                        repo.get("branch"),
                        text(repo, "head"),
                        text(repo, "origin_main"),
                        repo.get("ahead"),
                        repo.get("dirty_files")
                    ]))
                    .collect::<Vec<_>>(),
            ])
        })
        .collect();
    json!([
        view.and_then(|view| view.get("generatedAt")),
        local,
        response.get("now"),
        machines
    ])
    .to_string()
}

/// `runLimited`: three workers take the items in order.
async fn run_limited<'a, T, F, Fut>(list: &'a [T], action: F)
where
    F: Fn(&'a T) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let next = Mutex::new(0_usize);
    let take = || {
        let mut next = lock(&next);
        let item = list.get(*next);
        *next += 1;
        item
    };
    let worker = || async {
        while let Some(item) = take() {
            action(item).await;
        }
    };
    futures_join((0..BRANCH_CONCURRENCY.min(list.len())).map(|_| worker())).await;
}
