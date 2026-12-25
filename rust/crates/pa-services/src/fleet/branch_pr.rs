//! `branchPullRequests.ts` and `fleetBranchStatus.ts`: GitHub PR state per branch through
//! `gh` (one cached list for each repository) and the local branch actions, argv only.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use regex::Regex;
use serde_json::{Value, json};

use super::cloud::futures_join;
use super::js::slice_utf16;
use super::snapshot::{items, text};
use crate::ledger::process::{RunOptions, RunResult, run};
use crate::library::jsre::re;

const PR_CACHE: Duration = Duration::from_mins(5);
const PR_LIST_LIMIT: &str = "100";
const GH_TIMEOUT: Duration = Duration::from_secs(10);
const GH_MAX_BYTES: usize = 64 * 1024;
const GH_FIELDS: &str = "headRefName,number,state,isDraft,reviewDecision,url,statusCheckRollup";
const GH_LIST_MAX_BYTES: usize = 4 * 1024 * 1024;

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

/// The PR of each branch a list names.
struct Listed {
    at: Instant,
    branches: HashMap<String, Option<Value>>,
    /// The list was full: a branch it does not name may still have an older PR.
    cut: bool,
    /// Branches asked by name for this list; a failure ends the asking.
    asked: u32,
    /// Answers by name, kept past a new list so that each list asks for further branches.
    named: HashMap<String, (Instant, Option<Value>)>,
}
/// Branches asked by name for one list: each is a call, and the page waits for them.
const PR_ASKED_MAX: u32 = 12;
/// How many lists an answer by name outlives.
const NAMED_KEPT: u32 = 6;
type RepoCache = Arc<tokio::sync::Mutex<Option<Listed>>>;

/// `createFleetPullRequestLookup`: per Rust host process. One list for each repository, however
/// many branches and worktrees ask about it.
pub(crate) struct PullRequests {
    program: String,
    repos: Mutex<HashMap<String, RepoCache>>,
    /// Each local repository's `origin`, asked of git as seldom as GitHub is asked.
    origins: Mutex<HashMap<String, (Instant, Option<String>)>>,
    ttl: Duration,
}

impl Default for PullRequests {
    fn default() -> Self {
        Self::with_program("gh".to_owned())
    }
}

impl PullRequests {
    fn with_program(program: String) -> Self {
        Self {
            program,
            repos: Mutex::default(),
            origins: Mutex::default(),
            ttl: PR_CACHE,
        }
    }

    /// The repository's PRs, or those of one branch; `None` when `gh` did not answer.
    async fn query_gh(&self, repo: &str, head: Option<&str>) -> Option<String> {
        let mut words = vec!["pr", "list", "--state", "all", "--limit", PR_LIST_LIMIT];
        words.extend(["--json", GH_FIELDS, "--repo", repo]);
        if let Some(branch) = head {
            words.extend(["--head", branch]);
        }
        let argv: Vec<String> = words.iter().map(|word| (*word).to_owned()).collect();
        let result = run_local(
            &self.program,
            &argv,
            None,
            GH_TIMEOUT,
            GH_LIST_MAX_BYTES,
            &[0],
        )
        .await;
        (result.ok && !result.timed_out && !result.truncated).then_some(result.stdout)
    }

    /// The repository's list, read again only past `ttl`; a failure keeps the one before and
    /// waits as long.
    async fn list_again(&self, repo: &str, before: Option<Listed>) -> Listed {
        let said = self.query_gh(repo, None).await;
        let at = Instant::now();
        let mut listed = before.unwrap_or_else(|| Listed {
            at,
            branches: HashMap::new(),
            cut: false,
            asked: 0,
            named: HashMap::new(),
        });
        (listed.at, listed.asked) = (at, 0);
        listed
            .named
            .retain(|_, (asked_at, _)| asked_at.elapsed() < self.ttl * NAMED_KEPT);
        if let Some(said) = said {
            let found = by_branch(&said).into_iter();
            listed.branches = found.map(|(branch, pull)| (branch, Some(pull))).collect();
            listed.cut = rows(&said).len().to_string() == PR_LIST_LIMIT;
        }
        listed
    }

    async fn pull_of(&self, repo: &str, branch: &str) -> Option<Value> {
        let cache = Arc::clone(lock(&self.repos).entry(repo.to_lowercase()).or_default());
        // Held while `gh` runs: whoever asks meanwhile gets the same answer.
        let mut held = cache.lock().await;
        let listed = match held.take() {
            Some(listed) if listed.at.elapsed() < self.ttl => listed,
            before => self.list_again(repo, before).await,
        };
        let listed = held.insert(listed);
        if let Some(found) = listed.branches.get(branch) {
            return found.clone();
        }
        if let Some((_, found)) = listed.named.get(branch) {
            return found.clone();
        }
        if !listed.cut || listed.asked >= PR_ASKED_MAX {
            return None;
        }
        listed.asked += 1;
        let Some(said) = self.query_gh(repo, Some(branch)).await else {
            listed.asked = PR_ASKED_MAX;
            return None;
        };
        let pull = by_branch(&said).remove(branch);
        listed
            .named
            .insert(branch.to_owned(), (Instant::now(), pull.clone()));
        pull
    }

    async fn origin(&self, repo: &str) -> Option<String> {
        let held = lock(&self.origins)
            .get(repo)
            .filter(|(at, _)| at.elapsed() < self.ttl)
            .map(|(_, origin)| origin.clone());
        if let Some(origin) = held {
            return origin;
        }
        let origin = read_origin(repo).await;
        lock(&self.origins).insert(repo.to_owned(), (Instant::now(), origin.clone()));
        origin
    }

    /// `lookupMany`: one answer for each query, in order.
    pub(crate) async fn lookup_many(
        self: &Arc<Self>,
        queries: &[(String, String)],
    ) -> Vec<Option<Value>> {
        futures_join(queries.iter().map(|(repo, branch)| async move {
            let (repo, branch) = checked_query(repo, branch)?;
            self.pull_of(&repo, &branch).await
        }))
        .await
    }
}

fn rows(stdout: &str) -> Vec<Value> {
    serde_json::from_str(stdout).unwrap_or_default()
}

/// The newest PR of each head branch in a `gh pr list`.
fn by_branch(stdout: &str) -> HashMap<String, Value> {
    let mut found = HashMap::new();
    for row in rows(stdout) {
        let Some(branch) = row.get("headRefName").and_then(Value::as_str) else {
            continue;
        };
        if let Some(pull) = parse_pull_request(&json!([row]).to_string()) {
            found.entry(branch.to_owned()).or_insert(pull);
        }
    }
    found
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
    let mut local_rows: Vec<(Value, Option<(String, String)>)> = Vec::new();
    let mut queries: Vec<(String, String)> = Vec::new();
    for repo in local_view.map_or_default(|view| items(view, "repos")) {
        let name = text(&repo, "repo").to_owned();
        let origin = lookup.origin(&name).await;
        let github = github_repository(origin.as_deref().unwrap_or_default());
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

#[cfg(all(test, unix))]
mod pr_tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    /// TC-IO-07: a repository's origin is asked of git once in a while, not each cycle.
    #[tokio::test]
    async fn an_origin_should_be_read_once() {
        let dir = std::env::temp_dir().join(format!(
            "pa-fleet-origin-{}",
            pa_os::system::random_uuid().unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let git = |args: &[&str]| {
            let status = std::process::Command::new("git")
                .arg("-C")
                .arg(&dir)
                .args(args)
                .status();
            assert!(status.unwrap().success());
        };
        git(&["init", "-q"]);
        git(&["remote", "add", "origin", "https://github.com/o/r"]);
        let lookup = PullRequests::default();
        let repo = dir.to_string_lossy().into_owned();
        let first = lookup.origin(&repo).await;
        git(&["remote", "set-url", "origin", "https://github.com/o/other"]);
        assert_eq!(lookup.origin(&repo).await, first);
        assert_eq!(first.as_deref(), Some("https://github.com/o/r"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// TC-IO-06: one `gh pr list` for a repository however many branches, then none for a while.
    #[tokio::test]
    async fn branches_of_one_repository_should_be_read_with_one_call() {
        let dir = std::env::temp_dir().join(format!(
            "pa-fleet-gh-{}",
            pa_os::system::random_uuid().unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let gh = dir.join("gh");
        let log = dir.join("calls");
        let script = format!(
            "#!/bin/sh\necho \"$@\" >> {}\necho '[{{\"headRefName\":\"one\",\"number\":7,\"state\":\"OPEN\",\"url\":\"https://github.com/o/r/pull/7\"}}]'\n",
            log.display()
        );
        std::fs::write(&gh, script).unwrap();
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
        let lookup = Arc::new(PullRequests::with_program(
            gh.to_string_lossy().into_owned(),
        ));
        let queries: Vec<(String, String)> = (0..30)
            .map(|n| ("o/r".to_owned(), format!("b{n}")))
            .chain([("o/r".to_owned(), "one".to_owned())])
            .collect();
        let found = lookup.lookup_many(&queries).await;
        assert_eq!(
            found[30].as_ref().map(|pr| pr["number"].clone()),
            Some(json!(7))
        );
        assert_eq!(found[0], None);
        lookup.lookup_many(&queries).await;
        let calls = std::fs::read_to_string(&log).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(calls.lines().count(), 1, "{calls}");
    }

    #[expect(clippy::unwrap_used, reason = "a test helper")]
    fn fake_gh(body: &str) -> (std::path::PathBuf, PullRequests) {
        let dir = std::env::temp_dir().join(format!(
            "pa-fleet-gh-{}",
            pa_os::system::random_uuid().unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let gh = dir.join("gh");
        std::fs::write(
            &gh,
            format!(
                "#!/bin/sh\ncd '{}'\necho \"$@\" >> calls\n{body}\n",
                dir.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
        let lookup = PullRequests::with_program(gh.to_string_lossy().into_owned());
        (dir, lookup)
    }

    /// TC-IO-10: a full list may have left older PRs out: such a branch is asked for by name, once.
    #[tokio::test]
    async fn a_branch_missing_from_a_full_list_should_be_asked_for_by_name() {
        let row = |branch: &str, n: u32| json!({ "headRefName": branch, "number": n, "state": "OPEN", "url": format!("https://github.com/o/r/pull/{n}") });
        let full: Vec<Value> = (1..=100).map(|n| row(&format!("new{n}"), n)).collect();
        let (dir, lookup) = fake_gh(
            "case \"$*\" in *'--head old'*) cat old;; *'--head'*) echo '[]';; *) cat full;; esac",
        );
        std::fs::write(dir.join("full"), Value::from(full).to_string()).unwrap();
        std::fs::write(dir.join("old"), json!([row("old", 500)]).to_string()).unwrap();
        let lookup = Arc::new(lookup);
        let queries = ["old", "none", "new3"].map(|b| ("o/r".to_owned(), b.to_owned()));
        let found = lookup.lookup_many(&queries).await;
        lookup.lookup_many(&queries).await;
        let numbers: Vec<_> = found
            .iter()
            .map(|pr| pr.as_ref().and_then(|pr| pr["number"].as_u64()))
            .collect();
        let calls = std::fs::read_to_string(dir.join("calls")).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(numbers, [Some(500), None, Some(3)]);
        assert_eq!(calls.lines().count(), 3, "{calls}");
    }

    /// TC-IO-11: `gh` failing once does not take the badges away.
    #[tokio::test]
    async fn a_failed_list_should_keep_the_one_before() {
        let (dir, mut lookup) = fake_gh(
            "[ -e broken ] && exit 1\necho '[{\"headRefName\":\"one\",\"number\":7,\"state\":\"OPEN\",\"url\":\"https://github.com/o/r/pull/7\"}]'",
        );
        lookup.ttl = Duration::ZERO;
        let lookup = Arc::new(lookup);
        let queries = [("o/r".to_owned(), "one".to_owned())];
        lookup.lookup_many(&queries).await;
        std::fs::write(dir.join("broken"), "").unwrap();
        let found = lookup.lookup_many(&queries).await;
        std::fs::remove_dir_all(dir).unwrap();
        assert!(found[0].is_some());
    }

    /// TC-IO-12: asking by name is bounded for each list, and stops at the first failure.
    #[tokio::test]
    async fn branches_asked_by_name_should_not_pile_up() {
        let row = |n: u32| json!({ "headRefName": format!("new{n}"), "number": n, "state": "OPEN", "url": "https://github.com/o/r/pull/1" });
        let full: Vec<Value> = (1..=100).map(row).collect();
        let (dir, lookup) = fake_gh(
            "case \"$*\" in *'--head'*) [ -e broken ] && exit 1; echo '[]';; *) cat full;; esac",
        );
        std::fs::write(dir.join("full"), Value::from(full).to_string()).unwrap();
        let lookup = Arc::new(lookup);
        let ask = |repo: &str| {
            (0..40)
                .map(|n| (repo.to_owned(), format!("b{n}")))
                .collect::<Vec<_>>()
        };
        lookup.lookup_many(&ask("o/r")).await;
        let calls = || {
            std::fs::read_to_string(dir.join("calls"))
                .unwrap()
                .lines()
                .count()
        };
        let bounded = calls();
        std::fs::write(dir.join("broken"), "").unwrap();
        lookup.lookup_many(&ask("o/other")).await;
        let after_failure = calls() - bounded;
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!((bounded, after_failure), (13, 2));
    }
}
