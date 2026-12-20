//! Port of `branchCompare.ts` + `branchCompareEngine.ts`: two branches of a repo side by side
//! (heads, last commits, checkouts and their dirty files, commits only on each side, files each
//! side changed since the merge base, and the in-memory merge's conflicts with their hunks).

use std::collections::{BTreeSet, HashSet};
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::ledger::process::{RunOptions, RunResult};
use crate::ledger::text::normalize_path;

use super::diff::is_sha;
use super::error::ProjectError;
use super::merge::{branch, known_repo};
use super::text::js_trim;
use super::tree::{TreeNode, TreeSource};

const COMPARE_TIMEOUT: Duration = Duration::from_secs(30);
const COMPARE_MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_COMMITS: usize = 200;
const MAX_CONFLICT_HUNKS: usize = 20;
const MAX_HUNK_LINES: usize = 40;
const MAX_CONFLICT_FILES: usize = 100;

const BAD_BRANCH: &str = "Tên nhánh không hợp lệ.";
const TIMEOUT: &str = "So sánh nhánh quá lâu, đã dừng. Thử lại sau.";
const FAILED: &str = "Không đọc được thông tin so sánh nhánh từ Git.";

fn options(ok_codes: &'static [i64], max_bytes: usize) -> RunOptions<'static> {
    RunOptions {
        cwd: None,
        timeout: COMPARE_TIMEOUT,
        ok_codes,
        max_bytes,
        env: &[],
    }
}

/// `compareProjectBranches`: the reply without its request id.
pub(crate) async fn compare_branches(
    git: &dyn TreeSource,
    msg: &Value,
    nodes: &[TreeNode],
) -> Result<Value, ProjectError> {
    let repo = known_repo(msg, nodes)?;
    let branch_a = branch(msg, "branchA", BAD_BRANCH)?;
    let branch_b = branch(msg, "branchB", BAD_BRANCH)?;
    let head_a = resolve_branch(git, &repo, &branch_a).await?;
    let head_b = resolve_branch(git, &repo, &branch_b).await?;
    let side_a = branch_side(git, &repo, &branch_a, &head_a).await?;
    let side_b = branch_side(git, &repo, &branch_b, &head_b).await?;
    let merge_base = merge_base(git, &repo, &head_a, &head_b).await?;
    let (only_a, cut_a) = commits(git, &repo, &format!("{head_b}..{head_a}")).await?;
    let (only_b, cut_b) = commits(git, &repo, &format!("{head_a}..{head_b}")).await?;
    let files = match &merge_base {
        Some(base) => changed_files(git, &repo, base, &head_a, &head_b).await?,
        None => Vec::new(),
    };
    let (merge_clean, conflicts) = merge_tree(git, &repo, &head_a, &head_b).await?;
    let conflicted: HashSet<&str> = conflicts
        .iter()
        .filter_map(|conflict| conflict.get("file").and_then(Value::as_str))
        .collect();
    let files: Vec<Value> = files
        .into_iter()
        .map(|(path, in_a, in_b)| {
            let conflict = conflicted.contains(path.as_str());
            json!({ "path": path, "inA": in_a, "inB": in_b, "conflict": conflict })
        })
        .collect();
    Ok(json!({
        "type": "projectBranchCompare",
        "repo": repo,
        "branchA": branch_a,
        "branchB": branch_b,
        "a": side_a,
        "b": side_b,
        "mergeBase": merge_base,
        "onlyA": only_a,
        "onlyB": only_b,
        "commitsTruncated": cut_a || cut_b,
        "files": files,
        "mergeClean": merge_clean,
        "conflicts": conflicts,
    }))
}

/// A git read that must succeed in full: a timeout or a cut output fails the comparison.
async fn run(
    git: &dyn TreeSource,
    cwd: &str,
    args: &[&str],
    max_bytes: usize,
) -> Result<String, ProjectError> {
    let result = git.git(cwd, args, &options(&[0], max_bytes)).await;
    checked(&result)?;
    Ok(result.stdout)
}

fn checked(result: &RunResult) -> Result<(), ProjectError> {
    if result.timed_out {
        return Err(ProjectError::user(TIMEOUT));
    }
    if !result.ok || result.truncated {
        return Err(ProjectError::user(FAILED));
    }
    Ok(())
}

async fn resolve_branch(
    git: &dyn TreeSource,
    repo: &str,
    name: &str,
) -> Result<String, ProjectError> {
    let spec = format!("{name}^{{commit}}");
    let args = ["rev-parse", "--verify", "--quiet", spec.as_str()];
    let result = git.git(repo, &args, &options(&[0, 1], 4096)).await;
    if result.timed_out {
        return Err(ProjectError::user(TIMEOUT));
    }
    let sha = js_trim(&result.stdout);
    if result.truncated || result.code != Some(0) || !is_sha(sha, 40) {
        return Err(ProjectError::User(format!(
            "Không tìm thấy nhánh {name} trong repo."
        )));
    }
    Ok(sha.to_owned())
}

/// The checkout that has `name` checked out, if any.
async fn checkout_of(
    git: &dyn TreeSource,
    repo: &str,
    name: &str,
) -> Result<Option<String>, ProjectError> {
    let listed = run(git, repo, &["worktree", "list", "--porcelain"], 256 * 1024).await?;
    let mut checkout = None;
    let mut current = String::new();
    for line in listed.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if let Some(path) = line.strip_prefix("worktree ") {
            current = normalize_path(path);
        } else if line.strip_prefix("branch refs/heads/") == Some(name) {
            checkout = Some(current.clone());
        }
    }
    if checkout.is_some() {
        return Ok(checkout);
    }
    let top = run(git, repo, &["rev-parse", "--show-toplevel"], 4096).await?;
    let current_branch = run(git, repo, &["branch", "--show-current"], 4096).await?;
    Ok((js_trim(&current_branch) == name).then(|| normalize_path(js_trim(&top))))
}

async fn branch_side(
    git: &dyn TreeSource,
    repo: &str,
    name: &str,
    head: &str,
) -> Result<Value, ProjectError> {
    let checkout = checkout_of(git, repo, name).await?;
    let log = run(
        git,
        repo,
        &["log", "-1", "--format=%aI%x00%s", head],
        16 * 1024,
    )
    .await?;
    let metadata = js_trim(&log);
    let mut parts = metadata.split('\0');
    let at = parts.next().unwrap_or_default();
    let subject = parts.next().unwrap_or_default();
    let dirty = match &checkout {
        Some(path) => {
            let args = ["status", "--porcelain", "-z", "--untracked-files=all"];
            parse_status(&run(git, path, &args, 256 * 1024).await?)
        }
        None => Vec::new(),
    };
    let mut side = Map::new();
    side.insert("branch".to_owned(), json!(name));
    side.insert("head".to_owned(), json!(head));
    side.insert("lastCommitAt".to_owned(), non_empty(at));
    side.insert("lastCommitSubject".to_owned(), non_empty(subject));
    if let Some(path) = checkout {
        side.insert("checkout".to_owned(), json!(path));
    }
    side.insert("dirtyFiles".to_owned(), Value::Array(dirty));
    Ok(Value::Object(side))
}

fn non_empty(text: &str) -> Value {
    if text.is_empty() {
        Value::Null
    } else {
        json!(text)
    }
}

/// `git status --porcelain -z`: one entry per path; a rename or copy carries its source next.
fn parse_status(output: &str) -> Vec<Value> {
    let entries: Vec<&str> = output
        .split('\0')
        .filter(|entry| !entry.is_empty())
        .collect();
    let mut files = Vec::new();
    let mut index = 0;
    while index < entries.len() {
        let entry = entries[index];
        index += 1;
        let units: Vec<u16> = entry.encode_utf16().collect();
        if units.len() < 4 {
            continue;
        }
        let code = String::from_utf16_lossy(&units[..2]);
        let status = match js_trim(&code) {
            "" => "??".to_owned(),
            trimmed => trimmed.to_owned(),
        };
        let path = String::from_utf16_lossy(&units[3..]);
        if status.contains('R') || status.contains('C') {
            index += 1;
        }
        files.push(json!({ "path": normalize_path(&path), "status": status }));
    }
    files
}

async fn commits(
    git: &dyn TreeSource,
    repo: &str,
    range: &str,
) -> Result<(Vec<Value>, bool), ProjectError> {
    let count = format!("--max-count={}", MAX_COMMITS + 1);
    let args = [
        "log",
        count.as_str(),
        "--format=%H%x00%s%x00%an%x00%aI",
        range,
    ];
    let stdout = run(git, repo, &args, 512 * 1024).await?;
    let rows: Vec<Value> = js_trim(&stdout)
        .split('\n')
        .filter(|row| !row.is_empty())
        .map(|row| {
            let mut parts = row.split('\0');
            let mut next = || parts.next().unwrap_or_default();
            json!({ "sha": next(), "subject": next(), "author": next(), "at": next() })
        })
        .collect();
    let truncated = rows.len() > MAX_COMMITS;
    Ok((rows.into_iter().take(MAX_COMMITS).collect(), truncated))
}

async fn merge_base(
    git: &dyn TreeSource,
    repo: &str,
    a: &str,
    b: &str,
) -> Result<Option<String>, ProjectError> {
    let result = git
        .git(repo, &["merge-base", a, b], &options(&[0, 1], 4096))
        .await;
    if result.timed_out {
        return Err(ProjectError::user(TIMEOUT));
    }
    let sha = js_trim(&result.stdout);
    Ok((result.code == Some(0) && is_sha(sha, 40)).then(|| sha.to_owned()))
}

/// Every path either side changed since the merge base, sorted, with the sides that changed it.
async fn changed_files(
    git: &dyn TreeSource,
    repo: &str,
    base: &str,
    a: &str,
    b: &str,
) -> Result<Vec<(String, bool, bool)>, ProjectError> {
    let a_files = name_only(git, repo, base, a).await?;
    let b_files = name_only(git, repo, base, b).await?;
    let mut paths: Vec<&String> = a_files.union(&b_files).collect();
    paths.sort_by(|x, y| super::paths::js_cmp(x, y));
    Ok(paths
        .into_iter()
        .map(|path| (path.clone(), a_files.contains(path), b_files.contains(path)))
        .collect())
}

async fn name_only(
    git: &dyn TreeSource,
    repo: &str,
    base: &str,
    head: &str,
) -> Result<BTreeSet<String>, ProjectError> {
    let output = run(
        git,
        repo,
        &["diff", "--name-only", "-z", base, head, "--"],
        512 * 1024,
    )
    .await?;
    Ok(output
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect())
}

async fn merge_tree(
    git: &dyn TreeSource,
    repo: &str,
    a: &str,
    b: &str,
) -> Result<(bool, Vec<Value>), ProjectError> {
    // Without --no-messages, -z output goes on past the file names with git's merge messages.
    let args = [
        "merge-tree",
        "--write-tree",
        "--name-only",
        "--no-messages",
        "-z",
        a,
        b,
    ];
    let result = git
        .git(repo, &args, &options(&[0, 1], COMPARE_MAX_BYTES))
        .await;
    checked(&result)?;
    if result.code == Some(0) {
        return Ok((true, Vec::new()));
    }
    let mut parts = result.stdout.split('\0').filter(|part| !part.is_empty());
    let tree = parts.next().unwrap_or_default();
    if !is_sha(tree, 40) {
        return Err(ProjectError::user(FAILED));
    }
    let mut seen = HashSet::new();
    let mut conflicts = Vec::new();
    for file in parts
        .filter(|file| seen.insert(*file))
        .take(MAX_CONFLICT_FILES)
    {
        let spec = format!("{tree}:{file}");
        let blob = run(git, repo, &["cat-file", "-p", &spec], 256 * 1024).await?;
        conflicts.push(json!({ "file": file, "hunks": conflict_hunks(&blob) }));
    }
    Ok((false, conflicts))
}

/// The conflict blocks of a merged file: the line of each `<<<<<<<`, our side and theirs.
pub(crate) fn conflict_hunks(content: &str) -> Vec<Value> {
    let lines: Vec<&str> = content
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    let mut hunks = Vec::new();
    let mut index = 0;
    while index < lines.len() && hunks.len() < MAX_CONFLICT_HUNKS {
        if !lines[index].starts_with("<<<<<<<") {
            index += 1;
            continue;
        }
        let Some(separator) = (index + 1..lines.len()).find(|at| lines[*at] == "=======") else {
            index += 1;
            continue;
        };
        let Some(end) = (separator + 1..lines.len()).find(|at| lines[*at].starts_with(">>>>>>>"))
        else {
            index += 1;
            continue;
        };
        // With merge.conflictStyle diff3/zdiff3 the ours side is followed by `||||||| base`: only ours is kept.
        let ours_end = (index + 1..separator)
            .find(|at| lines[*at].starts_with("|||||||"))
            .unwrap_or(separator);
        let take = |from: usize, to: usize| {
            lines[from..to]
                .iter()
                .take(MAX_HUNK_LINES)
                .copied()
                .collect::<Vec<_>>()
                .join("\n")
        };
        hunks.push(json!({
            "line": index + 1,
            "ours": take(index + 1, ours_end),
            "theirs": take(separator + 1, end),
        }));
        index = end + 1;
    }
    hunks
}
