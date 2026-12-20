//! `branchPullRequests.ts` and `fleetBranchStatus.ts`: GitHub PR state per branch through
//! `gh` (cached, a few calls per cycle) and the local branch actions, argv only.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use regex::Regex;
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use super::cloud::futures_join;
use super::js::slice_utf16;
use super::snapshot::{items, text};
use crate::ledger::process::{RunOptions, RunResult, run};
use crate::library::jsre::re;

const PR_CACHE: Duration = Duration::from_secs(75);
const PR_MAX_CALLS_PER_CYCLE: usize = 12;
const GH_TIMEOUT: Duration = Duration::from_secs(10);
const GH_MAX_BYTES: usize = 64 * 1024;
const GH_FIELDS: &str = "number,state,isDraft,reviewDecision,url,statusCheckRollup";

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs a local program (`runProcess`): `git` and `gh` from PATH, as Node runs them.
pub(crate) async fn run_local(
    program: &str,
    argv: &[String],
    cwd: Option<&Path>,
    timeout: Duration,
    max_bytes: usize,
    ok_codes: &[i64],
) -> RunResult {
    let options = RunOptions {
        cwd,
        timeout,
        ok_codes,
        max_bytes,
        env: &[],
    };
    run(&[program.to_owned()], argv, &options).await
}

/// `createGitRunner(runProcess).run`.
pub(crate) async fn local_git(
    cwd: &str,
    argv: &[String],
    timeout_ms: u64,
    ok_codes: &[i64],
    max_bytes: usize,
) -> RunResult {
    let mut full = vec![
        "--no-optional-locks".to_owned(),
        "-C".to_owned(),
        cwd.to_owned(),
    ];
    full.extend_from_slice(argv);
    run_local(
        "git",
        &full,
        None,
        Duration::from_millis(timeout_ms),
        max_bytes,
        ok_codes,
    )
    .await
}

static SCP: LazyLock<Regex> =
    LazyLock::new(|| re(r"^(?:[^@/:]+@)?([^/:]+):([^/]+)/([^/]+?)(?:\.git)?$"));
static HOST: LazyLock<Regex> = LazyLock::new(|| re(r"^[A-Za-z0-9.-]+$"));
static PART: LazyLock<Regex> = LazyLock::new(|| re(r"^[A-Za-z0-9_.-]+$"));
static QUERY_REPO: LazyLock<Regex> =
    LazyLock::new(|| re(r"^(?:[A-Za-z0-9.-]+/)?[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$"));

fn origin_url(origin: &str) -> Option<(String, String, String)> {
    let url = url::Url::parse(origin).ok()?;
    if url.scheme() != "https" && url.scheme() != "ssh" {
        return None;
    }
    let host = match (url.host_str(), url.port()) {
        (Some(host), Some(port)) => format!("{host}:{port}"),
        (Some(host), None) => host.to_owned(),
        _ => String::new(),
    };
    let path = url.path().trim_start_matches('/');
    let parts: Vec<&str> = path.split('/').collect();
    let [owner, repository] = parts.as_slice() else {
        return None;
    };
    let repository = repository.strip_suffix(".git").unwrap_or(repository);
    Some((host, (*owner).to_owned(), repository.to_owned()))
}

/// `githubRepositoryFromOrigin`: gh's HOST/OWNER/REPO form (OWNER/REPO on github.com).
pub(crate) fn github_repository(origin: &str) -> Option<String> {
    let text = origin.trim();
    let (host, owner, repository) = match SCP.captures(text) {
        Some(found) => (
            found[1].to_owned(),
            found[2].to_owned(),
            found[3].to_owned(),
        ),
        None => origin_url(text)?,
    };
    if !HOST.is_match(&host) || !PART.is_match(&owner) || !PART.is_match(&repository) {
        return None;
    }
    Some(if host.eq_ignore_ascii_case("github.com") {
        format!("{owner}/{repository}")
    } else {
        format!("{host}/{owner}/{repository}")
    })
}

fn checked_query(repo: &str, branch: &str) -> Option<(String, String)> {
    let branch = branch.trim();
    let bad_char = branch
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '\0' | '~' | '^' | ':' | '?' | '*' | '[' | '\\'));
    if !QUERY_REPO.is_match(repo)
        || branch.is_empty()
        || branch.encode_utf16().count() > 255
        || branch.starts_with('-')
        || branch.contains("..")
        || bad_char
        || branch.ends_with('/')
        || branch.ends_with('.')
    {
        return None;
    }
    Some((repo.to_owned(), branch.to_owned()))
}

fn check_state(check: &Value) -> &'static str {
    const FAILURES: [&str; 5] = [
        "ACTION_REQUIRED",
        "CANCELLED",
        "FAILURE",
        "STARTUP_FAILURE",
        "TIMED_OUT",
    ];
    const RUNNING: [&str; 6] = [
        "EXPECTED",
        "IN_PROGRESS",
        "PENDING",
        "QUEUED",
        "REQUESTED",
        "WAITING",
    ];
    let upper = |key: &str| {
        check
            .get(key)
            .and_then(Value::as_str)
            .map_or_default(str::to_uppercase)
    };
    let (conclusion, state, status) = (upper("conclusion"), upper("state"), upper("status"));
    if FAILURES.contains(&conclusion.as_str()) || state == "FAILURE" || state == "ERROR" {
        return "red";
    }
    if RUNNING.contains(&status.as_str()) || RUNNING.contains(&state.as_str()) {
        return "running";
    }
    if ["NEUTRAL", "SKIPPED", "SUCCESS"].contains(&conclusion.as_str()) || state == "SUCCESS" {
        return "green";
    }
    "none"
}

/// `parseGitHubPullRequest`.
pub(crate) fn parse_pull_request(stdout: &str) -> Option<Value> {
    let payload: Value = serde_json::from_str(stdout).ok()?;
    let first = payload.as_array()?.first()?.as_object()?;
    let number = first.get("number")?;
    let whole = number
        .as_i64()
        .filter(|n| *n >= 1 && *n <= 9_007_199_254_740_991)
        .or_else(|| {
            number
                .as_f64()
                .filter(|n| n.fract() == 0.0 && *n >= 1.0 && *n <= 9_007_199_254_740_991.0)
                .map(|n| {
                    #[expect(clippy::cast_possible_truncation, reason = "a safe integer")]
                    let n = n as i64;
                    n
                })
        })?;
    let state = match first.get("state").and_then(Value::as_str) {
        Some("OPEN") => "open",
        Some("MERGED") => "merged",
        Some("CLOSED") => "closed",
        _ => return None,
    };
    let url = first
        .get("url")
        .and_then(Value::as_str)
        .and_then(|url| url::Url::parse(url).ok())
        .filter(|url| url.scheme() == "https")?;
    let checks: Vec<&Value> = first
        .get("statusCheckRollup")
        .and_then(Value::as_array)
        .map_or_default(|list| list.iter().filter(|check| check.is_object()).collect());
    let failed: Vec<String> = checks
        .iter()
        .filter(|check| check_state(check) == "red")
        .map(|check| {
            let name = check
                .get("name")
                .and_then(Value::as_str)
                .or_else(|| check.get("context").and_then(Value::as_str))
                .unwrap_or("Kiểm tra CI");
            slice_utf16(name, 160).to_owned()
        })
        .take(20)
        .collect();
    let ci = if !failed.is_empty() {
        "red"
    } else if checks.iter().any(|check| check_state(check) == "running") {
        "running"
    } else if !checks.is_empty() && checks.iter().all(|check| check_state(check) == "green") {
        "green"
    } else {
        "none"
    };
    let review = first
        .get("reviewDecision")
        .and_then(Value::as_str)
        .filter(|decision| ["APPROVED", "CHANGES_REQUESTED", "REVIEW_REQUIRED"].contains(decision));
    Some(json!({
        "number": whole, "state": state, "isDraft": first.get("isDraft") == Some(&Value::Bool(true)),
        "reviewDecision": review, "url": url.as_str(), "ci": ci, "failedChecks": failed,
    }))
}

type Lookup = Arc<OnceCell<Option<Value>>>;

/// `createFleetPullRequestLookup`: per Rust host process.
#[derive(Default)]
pub(crate) struct PullRequests {
    cache: Mutex<HashMap<String, (Instant, Option<Value>)>>,
    in_flight: Mutex<HashMap<String, Lookup>>,
}

impl PullRequests {
    async fn query_gh(repo: &str, branch: &str) -> Option<Value> {
        let argv: Vec<String> = [
            "pr", "list", "--head", branch, "--state", "all", "--limit", "1", "--json", GH_FIELDS,
            "--repo", repo,
        ]
        .iter()
        .map(|word| (*word).to_owned())
        .collect();
        let result = run_local("gh", &argv, None, GH_TIMEOUT, GH_MAX_BYTES, &[0]).await;
        if !result.ok || result.timed_out || result.truncated {
            return None;
        }
        parse_pull_request(&result.stdout)
    }

    /// `lookupMany`: at most 12 new gh calls; the rest of the cycle reads as no PR.
    pub(crate) async fn lookup_many(
        self: &Arc<Self>,
        queries: &[(String, String)],
    ) -> Vec<Option<Value>> {
        let mut launched = 0;
        let mut by_key: HashMap<String, Lookup> = HashMap::new();
        for (repo, branch) in queries {
            let Some((repo, branch)) = checked_query(repo, branch) else {
                continue;
            };
            let key = format!("{}\u{0}{branch}", repo.to_lowercase());
            if by_key.contains_key(&key) {
                continue;
            }
            let cached = lock(&self.cache)
                .get(&key)
                .filter(|(at, _)| at.elapsed() < PR_CACHE)
                .map(|(_, value)| value.clone());
            if let Some(value) = cached {
                by_key.insert(key, Arc::new(OnceCell::new_with(Some(value))));
                continue;
            }
            if let Some(current) = lock(&self.in_flight).get(&key).cloned() {
                by_key.insert(key, current);
                continue;
            }
            if launched >= PR_MAX_CALLS_PER_CYCLE {
                by_key.insert(key, Arc::new(OnceCell::new_with(Some(None))));
                continue;
            }
            launched += 1;
            let cell: Lookup = Arc::new(OnceCell::new());
            lock(&self.in_flight).insert(key.clone(), Arc::clone(&cell));
            let (me, task_cell, task_key) = (Arc::clone(self), Arc::clone(&cell), key.clone());
            // Detached, so a caller that goes away cannot leave the key in flight forever.
            tokio::spawn(async move {
                let value = Self::query_gh(&repo, &branch).await;
                lock(&me.cache).insert(task_key.clone(), (Instant::now(), value.clone()));
                let _ = task_cell.set(value);
                let mut in_flight = lock(&me.in_flight);
                if in_flight
                    .get(&task_key)
                    .is_some_and(|current| Arc::ptr_eq(current, &task_cell))
                {
                    in_flight.remove(&task_key);
                }
            });
            by_key.insert(key, cell);
        }
        let waits = queries.iter().map(|(repo, branch)| {
            let cell = checked_query(repo, branch).and_then(|(repo, branch)| {
                by_key
                    .get(&format!("{}\u{0}{branch}", repo.to_lowercase()))
                    .cloned()
            });
            async move {
                match cell {
                    Some(cell) => wait_cell(&cell).await,
                    None => None,
                }
            }
        });
        futures_join(waits).await
    }
}

async fn wait_cell(cell: &OnceCell<Option<Value>>) -> Option<Value> {
    loop {
        if let Some(value) = cell.get() {
            return value.clone();
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

/// `collectFleetBranchPullRequests`: local branches (with their PR) and cloud branches with a PR.
pub(crate) async fn collect(
    local_view: Option<&Value>,
    response: &Value,
    lookup: &Arc<PullRequests>,
) -> (Vec<Value>, Vec<(String, String, String, Value)>) {
    let open: std::collections::HashSet<String> = local_view
        .map_or_default(|view| items(view, "sessions"))
        .iter()
        .filter(|session| session.get("open") == Some(&Value::Bool(true)))
        .map(|session| text(session, "sessionId").to_owned())
        .collect();
    let mut origins: HashMap<String, Option<String>> = HashMap::new();
    let mut local_rows: Vec<(Value, Option<(String, String)>)> = Vec::new();
    let mut queries: Vec<(String, String)> = Vec::new();
    for repo in local_view.map_or_default(|view| items(view, "repos")) {
        let name = text(&repo, "repo").to_owned();
        if !origins.contains_key(&name) {
            let origin = read_origin(&name).await;
            origins.insert(name.clone(), origin);
        }
        let github = github_repository(
            origins
                .get(&name)
                .cloned()
                .flatten()
                .as_deref()
                .unwrap_or_default(),
        );
        for worktree in items(&repo, "worktrees") {
            let branch = text(&worktree, "branch");
            if branch.is_empty() {
                continue;
            }
            let sessions: Vec<Value> = items(&worktree, "sessionIds")
                .into_iter()
                .filter(|id| id.as_str().is_some_and(|id| open.contains(id)))
                .collect();
            let snapshot = json!({
                "repo": repo.get("name").cloned().unwrap_or(Value::Null), "checkout": worktree.get("path").cloned().unwrap_or(Value::Null),
                "branch": branch, "ahead": worktree.get("ahead").cloned().unwrap_or(Value::Null),
                "behind": worktree.get("behind").cloned().unwrap_or(Value::Null), "sessionIds": sessions,
            });
            let query = github.clone().map(|github| (github, branch.to_owned()));
            if let Some(query) = &query {
                queries.push(query.clone());
            }
            local_rows.push((snapshot, query));
        }
    }
    let mut cloud_rows = Vec::new();
    for machine in items(response, "machines") {
        for repo in items(&machine, "repos") {
            let branch = text(&repo, "branch");
            if branch.trim().is_empty() {
                continue;
            }
            let github = text(&repo, "github_repo");
            let query = (!github.is_empty()).then(|| (github.to_owned(), branch.to_owned()));
            if let Some(query) = &query {
                queries.push(query.clone());
            }
            cloud_rows.push((
                text(&machine, "agent_id").to_owned(),
                text(&repo, "path").to_owned(),
                branch.to_owned(),
                query,
            ));
        }
    }
    let mut results = lookup.lookup_many(&queries).await.into_iter();
    let local = local_rows
        .into_iter()
        .map(|(mut snapshot, query)| {
            if query.is_some()
                && let Some(Some(pull)) = results.next()
            {
                snapshot["pullRequest"] = pull;
            }
            snapshot
        })
        .collect();
    let cloud = cloud_rows
        .into_iter()
        .filter_map(|(machine, path, branch, query)| {
            query?;
            let pull = results.next().flatten()?;
            Some((machine, path, branch, pull))
        })
        .collect();
    (local, cloud)
}

async fn read_origin(repo: &str) -> Option<String> {
    let result = local_git(
        repo,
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
    let origin = result.stdout.trim();
    (result.ok && !result.truncated && !origin.is_empty()).then(|| origin.to_owned())
}

async fn branch_process(
    program: &str,
    argv: &[&str],
    cwd: &str,
    timeout_ms: u64,
) -> Option<RunResult> {
    let argv: Vec<String> = argv.iter().map(|word| (*word).to_owned()).collect();
    let result = run_local(
        program,
        &argv,
        Some(Path::new(cwd)),
        Duration::from_millis(timeout_ms),
        GH_MAX_BYTES,
        &[0],
    )
    .await;
    (result.ok && !result.timed_out && !result.truncated).then_some(result)
}

fn pull_request_states(stdout: &str) -> Option<Vec<String>> {
    let payload: Value = serde_json::from_str(stdout).ok()?;
    payload
        .as_array()?
        .iter()
        .map(|entry| entry.get("state")?.as_str().map(str::to_owned))
        .collect()
}

/// `readBranchProposal`: `Ok(None)` when the change has no proposal.
fn read_proposal(root: &str, branch: &str) -> Result<Option<String>, ()> {
    let change = branch.rsplit('/').next().unwrap_or(branch);
    let file = Path::new(root)
        .join("openspec")
        .join("changes")
        .join(change)
        .join("proposal.md");
    match std::fs::read(&file) {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(()),
    }
}

/// `runFleetBranchAction`: `Err` carries the reader's reason.
#[expect(clippy::too_many_lines, reason = "runFleetBranchAction, step for step")]
pub(crate) async fn branch_action(
    action: &str,
    checkout: &str,
    branch: &str,
) -> Result<(), &'static str> {
    let branch = branch.trim();
    if branch.is_empty() || ["main", "staging"].contains(&branch.to_lowercase().as_str()) {
        return Err("Chỉ thao tác trên nhánh việc; không thể tác động main hoặc staging.");
    }
    let current = branch_process("git", &["branch", "--show-current"], checkout, 10_000).await;
    if current.is_none_or(|current| current.stdout.trim() != branch) {
        return Err("Checkout không còn ở nhánh việc đã chọn.");
    }
    if action == "push" {
        let refspec = format!("refs/heads/{branch}:refs/heads/{branch}");
        return branch_process(
            "git",
            &["push", "-u", "origin", &refspec],
            checkout,
            120_000,
        )
        .await
        .map(drop)
        .ok_or("Không đẩy được nhánh lên origin.");
    }
    let root = branch_process("git", &["rev-parse", "--show-toplevel"], checkout, 10_000).await;
    let origin = branch_process("git", &["remote", "get-url", "origin"], checkout, 10_000).await;
    let (Some(root), Some(origin)) = (root, origin) else {
        return Err("Không đọc được repo hoặc origin của checkout.");
    };
    let Some(github) = github_repository(&origin.stdout) else {
        return Err("Origin không phải repository GitHub được hỗ trợ.");
    };
    match action {
        "create-draft" => {
            let log = branch_process(
                "git",
                &["log", "origin/main..HEAD", "--format=%s"],
                checkout,
                10_000,
            )
            .await
            .ok_or("Không đọc được commit so với origin/main.")?;
            let root = root.stdout.trim().to_owned();
            let branch_owned = branch.to_owned();
            let proposal = tokio::task::spawn_blocking(move || read_proposal(&root, &branch_owned))
                .await
                .map_err(|_| ())
                .and_then(|read| read)
                .map_err(|()| "Không đọc được proposal OpenSpec.")?;
            let commits = match log.stdout.trim() {
                "" => "(chưa có commit so với origin/main)",
                text => text,
            };
            let mut body = vec!["## Commit kể từ origin/main", commits];
            if let Some(proposal) = &proposal {
                body.extend(["## OpenSpec proposal", proposal]);
            }
            let body = body.join("\n\n");
            let title = format!("Draft: {}", branch.rsplit('/').next().unwrap_or(branch));
            branch_process(
                "gh",
                &[
                    "pr", "create", "--draft", "--title", &title, "--body", &body, "--base",
                    "main", "--head", branch, "--repo", &github,
                ],
                checkout,
                60_000,
            )
            .await
            .map(drop)
            .ok_or("Không tạo được PR nháp.")
        }
        "ready" => branch_process(
            "gh",
            &["pr", "ready", branch, "--repo", &github],
            checkout,
            60_000,
        )
        .await
        .map(drop)
        .ok_or("Không chuyển được PR sang trạng thái sẵn sàng."),
        _ => {
            let open = branch_process(
                "gh",
                &[
                    "pr", "list", "--head", branch, "--state", "open", "--limit", "1", "--json",
                    "state", "--repo", &github,
                ],
                checkout,
                60_000,
            )
            .await;
            let open = open.and_then(|open| pull_request_states(&open.stdout));
            if open.is_none_or(|states| states.iter().any(|state| state == "OPEN")) {
                return Err("Chỉ xóa nhánh remote khi không còn PR đang mở.");
            }
            let all = branch_process(
                "gh",
                &[
                    "pr", "list", "--head", branch, "--state", "all", "--limit", "1", "--json",
                    "state", "--repo", &github,
                ],
                checkout,
                60_000,
            )
            .await;
            let all = all.and_then(|all| pull_request_states(&all.stdout));
            if all.is_none_or(|states| {
                !states
                    .iter()
                    .any(|state| state == "MERGED" || state == "CLOSED")
            }) {
                return Err("Chỉ xóa nhánh remote khi PR đã gộp hoặc đóng.");
            }
            branch_process(
                "git",
                &["push", "origin", "--delete", branch],
                checkout,
                120_000,
            )
            .await
            .map(drop)
            .ok_or("Không xóa được nhánh remote.")
        }
    }
}
