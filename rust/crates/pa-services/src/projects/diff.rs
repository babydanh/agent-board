//! Port of `diff.ts` + `projectDiffEngine.ts`: the read-only diff of one checkout the Project tree
//! shows (uncommitted work, the whole branch, one commit, or HEAD against a named branch). Every
//! git call goes through the bounded runner and never writes; each changed file is attributed to
//! the sessions that edited it, from the activity ledger.

use std::collections::HashMap;
use std::time::Duration;

use serde_json::{Value, json};

use crate::ledger::constants::DEV_NULL;
use crate::ledger::db::{EventRow, SessionRow};
use crate::ledger::process::{RunOptions, RunResult};
use crate::ledger::text::{locale_cmp, normalize_path, path_key};

use super::error::ProjectError;
use super::patch::safe_relative;
pub(crate) use super::patch::{DiffFile, parse_patch};
use super::replies::text;
use super::tree::{TreeNode, TreeSource};

/// Total patch text one diff may return.
pub(crate) const DIFF_MAX_BYTES: usize = 2 * 1024 * 1024;
const DIFF_TIMEOUT: Duration = Duration::from_secs(15);
/// Untracked files diffed one by one; the rest are reported through `truncated`.
const MAX_UNTRACKED: usize = 100;
/// Git's empty tree: the base for a repo with no commit yet and for a root commit.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
const BASE_BRANCHES: [&str; 2] = ["main", "master"];

const UNKNOWN_CHECKOUT: &str = "Worktree này không có trong cây Project, không xem được thay đổi.";
const BAD_SHA: &str = "Mã commit không hợp lệ.";
const MISSING_COMMIT: &str = "Không tìm thấy commit này trong worktree.";
const MISSING_BRANCH: &str = "Không tìm thấy nhánh cần so sánh trong worktree.";
const NO_BASE: &str = "Không tìm thấy nhánh main (origin/main hoặc main) để so sánh cả nhánh.";
const TIMEOUT: &str = "Đọc thay đổi quá lâu, đã dừng. Thử lại hoặc xem từng file.";
const FAILED: &str = "Không đọc được thay đổi của worktree này.";
const TRUNCATED: &str = "Thay đổi quá lớn, chỉ hiện phần đầu.";
const UNTRACKED_CAPPED: &str = "Có hơn 100 file mới chưa track, chỉ hiện 100 file đầu.";

/// Flags shared by every patch read: plain text, no external drivers, renames detected.
const PATCH_FLAGS: [&str; 6] = [
    "--no-color",
    "--no-ext-diff",
    "--no-textconv",
    "--find-renames",
    "--patch",
    "-U3",
];
/// Non-ASCII paths (Vietnamese file names) printed as-is instead of octal escapes.
const CONFIG_FLAGS: [&str; 2] = ["-c", "core.quotePath=false"];

/// What a diff reads besides git: the checkouts the tree shows and the ledger's rows.
pub(crate) struct DiffInput<'a> {
    pub(crate) nodes: &'a [TreeNode],
    pub(crate) events: &'a [EventRow],
    pub(crate) sessions: &'a [SessionRow],
    /// Test seam: byte budget for the whole patch.
    pub(crate) max_bytes: usize,
}

fn options(ok_codes: &'static [i64], max_bytes: usize) -> RunOptions<'static> {
    RunOptions {
        cwd: None,
        timeout: DIFF_TIMEOUT,
        ok_codes,
        max_bytes,
        env: &[],
    }
}

/// `getProjectDiff` / `readCheckoutDiff`: the reply without its request id.
pub(crate) async fn read_checkout_diff(
    git: &dyn TreeSource,
    msg: &Value,
    input: &DiffInput<'_>,
) -> Result<Value, ProjectError> {
    // A checkout that is not text fails as Node's `ledgerPathKey(undefined)` does: a plain error.
    let raw =
        text(msg, "checkout").ok_or_else(|| ProjectError::plain("checkout is not a string"))?;
    let checkout = known_path(raw, input.nodes, "checkout")
        .ok_or_else(|| ProjectError::user(UNKNOWN_CHECKOUT))?;
    let scope = text(msg, "scope").unwrap_or_default();
    let (base, target, with_untracked) = diff_range(git, &checkout, scope, msg).await?;
    let mut range = vec![base.as_str()];
    range.extend(target.as_deref());
    let mut args: Vec<&str> = CONFIG_FLAGS.to_vec();
    args.push("diff");
    args.extend(PATCH_FLAGS);
    args.extend(&range);
    args.push("--");
    let tracked = git
        .git(&checkout, &args, &options(&[0], input.max_bytes))
        .await;
    fail_on(&tracked)?;
    let mut files = parse_patch(&tracked.stdout, tracked.truncated);
    let mut truncated = tracked.truncated;
    let mut reason = truncated.then_some(TRUNCATED);
    if with_untracked && !truncated {
        let budget = input.max_bytes.saturating_sub(tracked.stdout.len());
        let extra = untracked_files(git, &checkout, budget).await?;
        files.extend(extra.files);
        if let Some(extra_reason) = extra.reason {
            truncated = true;
            reason = Some(extra_reason);
        }
    }
    let authors = authors_by_file(&checkout, input.events, input.sessions);
    for file in &mut files {
        let key = path_key(&format!("{checkout}/{}", file.path));
        file.author = authors.get(&key).cloned().unwrap_or_default();
    }
    let sha = if scope == "compare" {
        text(msg, "sha").unwrap_or_default().to_owned()
    } else {
        target.unwrap_or(base)
    };
    let mut reply = json!({
        "type": "projectDiff",
        "checkout": checkout,
        "scope": msg.get("scope").cloned().unwrap_or(Value::Null),
        "sha": sha,
        "files": files,
        "truncated": truncated,
    });
    if let (Some(reason), Some(object)) = (reason, reply.as_object_mut()) {
        object.insert("reason".to_owned(), json!(reason));
    }
    Ok(reply)
}

/// The base, the target (none = the working tree) and whether untracked files count.
async fn diff_range(
    git: &dyn TreeSource,
    checkout: &str,
    scope: &str,
    msg: &Value,
) -> Result<(String, Option<String>, bool), ProjectError> {
    match scope {
        "commit" => {
            let sha = commit_sha(git, checkout, text(msg, "sha").unwrap_or_default()).await?;
            let parent = rev_parse(git, checkout, &format!("{sha}^")).await?;
            Ok((
                parent.unwrap_or_else(|| EMPTY_TREE.to_owned()),
                Some(sha),
                false,
            ))
        }
        "branch" => Ok((merge_base(git, checkout).await?, None, true)),
        "compare" => {
            let sha = text(msg, "sha").ok_or_else(|| ProjectError::plain("sha is not a string"))?;
            let branch = compare_branch(git, checkout, sha).await?;
            Ok((head_or_empty(git, checkout).await?, Some(branch), false))
        }
        _ => Ok((head_or_empty(git, checkout).await?, None, true)),
    }
}

/// HEAD, or the empty tree in a repo with no commit yet.
async fn head_or_empty(git: &dyn TreeSource, checkout: &str) -> Result<String, ProjectError> {
    Ok(rev_parse(git, checkout, "HEAD")
        .await?
        .unwrap_or_else(|| EMPTY_TREE.to_owned()))
}

async fn compare_branch(
    git: &dyn TreeSource,
    checkout: &str,
    raw: &str,
) -> Result<String, ProjectError> {
    let units = raw.encode_utf16().count();
    let unsafe_ref = raw.starts_with('-')
        || raw.contains(|ch: char| super::text::is_js_space(ch) || "\0~^:?*[\\".contains(ch));
    if units == 0 || units > 255 || unsafe_ref {
        return Err(ProjectError::user(MISSING_BRANCH));
    }
    rev_parse(git, checkout, raw)
        .await?
        .ok_or_else(|| ProjectError::user(MISSING_BRANCH))
}

/// The entry of `nodes` of `kind` whose path has the same key as `raw`, normalized.
pub(crate) fn known_path(raw: &str, nodes: &[TreeNode], kind: &str) -> Option<String> {
    let key = path_key(raw);
    nodes
        .iter()
        .filter(|node| node.text("kind") == Some(kind))
        .filter_map(|node| node.text("path"))
        .find(|path| path_key(path) == key)
        .map(normalize_path)
}

fn fail_on(result: &RunResult) -> Result<(), ProjectError> {
    if result.timed_out {
        return Err(ProjectError::user(TIMEOUT));
    }
    if !result.ok {
        return Err(ProjectError::user(FAILED));
    }
    Ok(())
}

/// `/^[0-9a-f]{4,64}$/i`.
pub(crate) fn is_sha(text: &str, min: usize) -> bool {
    (min..=64).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The commit a revision names, or `None` when it names none (e.g. HEAD in an empty repo).
async fn rev_parse(
    git: &dyn TreeSource,
    checkout: &str,
    rev: &str,
) -> Result<Option<String>, ProjectError> {
    let spec = format!("{rev}^{{commit}}");
    let args = ["rev-parse", "--verify", "--quiet", spec.as_str()];
    let result = git.git(checkout, &args, &options(&[0, 1], 4096)).await;
    if result.timed_out {
        return Err(ProjectError::user(TIMEOUT));
    }
    let sha = super::text::js_trim(&result.stdout);
    Ok((result.code == Some(0) && is_sha(sha, 4)).then(|| sha.to_owned()))
}

async fn commit_sha(
    git: &dyn TreeSource,
    checkout: &str,
    raw: &str,
) -> Result<String, ProjectError> {
    if !is_sha(raw, 4) {
        return Err(ProjectError::user(BAD_SHA));
    }
    rev_parse(git, checkout, raw)
        .await?
        .ok_or_else(|| ProjectError::user(MISSING_COMMIT))
}

/// Branch point of HEAD against main: of local `main` and `origin/main`, the merge base closer to
/// HEAD; when the two have diverged, local wins (origin may carry work the user has not pulled).
async fn merge_base(git: &dyn TreeSource, checkout: &str) -> Result<String, ProjectError> {
    for branch in BASE_BRANCHES {
        let local = merge_base_with(git, checkout, branch).await?;
        let origin = merge_base_with(git, checkout, &format!("origin/{branch}")).await?;
        match (local, origin) {
            (None, None) => {}
            (Some(one), None) | (None, Some(one)) => return Ok(one),
            (Some(local), Some(origin)) if local == origin => return Ok(local),
            (Some(local), Some(origin)) => {
                let newer = is_ancestor(git, checkout, &local, &origin).await?;
                return Ok(if newer { origin } else { local });
            }
        }
    }
    Err(ProjectError::user(NO_BASE))
}

async fn merge_base_with(
    git: &dyn TreeSource,
    checkout: &str,
    rev: &str,
) -> Result<Option<String>, ProjectError> {
    if rev_parse(git, checkout, rev).await?.is_none() {
        return Ok(None);
    }
    let args = ["merge-base", "HEAD", rev];
    let result = git.git(checkout, &args, &options(&[0, 1], 4096)).await;
    if result.timed_out {
        return Err(ProjectError::user(TIMEOUT));
    }
    let sha = super::text::js_trim(&result.stdout);
    Ok((result.code == Some(0) && is_sha(sha, 4)).then(|| sha.to_owned()))
}

async fn is_ancestor(
    git: &dyn TreeSource,
    checkout: &str,
    ancestor: &str,
    descendant: &str,
) -> Result<bool, ProjectError> {
    // Exit 1 is the "not an ancestor" answer.
    let args = ["merge-base", "--is-ancestor", ancestor, descendant];
    let result = git.git(checkout, &args, &options(&[0, 1], 4096)).await;
    if result.timed_out {
        return Err(ProjectError::user(TIMEOUT));
    }
    Ok(result.code == Some(0))
}

struct Untracked {
    files: Vec<DiffFile>,
    reason: Option<&'static str>,
}

async fn untracked_files(
    git: &dyn TreeSource,
    checkout: &str,
    budget: usize,
) -> Result<Untracked, ProjectError> {
    let args = ["ls-files", "--others", "--exclude-standard", "-z"];
    let listed = git
        .git(checkout, &args, &options(&[0], DIFF_MAX_BYTES))
        .await;
    fail_on(&listed)?;
    let mut entries: Vec<&str> = listed.stdout.split('\0').collect();
    // Output past the byte cap is cut: the last entry may be half a path, and more files exist.
    if listed.truncated {
        entries.pop();
    }
    let paths: Vec<&str> = entries
        .into_iter()
        .filter(|path| safe_relative(path))
        .collect();
    let mut files = Vec::new();
    let mut left = budget;
    for path in paths.iter().take(MAX_UNTRACKED) {
        if left == 0 {
            return Ok(Untracked {
                files,
                reason: Some(TRUNCATED),
            });
        }
        let (file, cut) = untracked_file(git, checkout, path, &mut left).await?;
        files.extend(file);
        if cut {
            return Ok(Untracked {
                files,
                reason: Some(TRUNCATED),
            });
        }
    }
    // Cut by bytes: how many files exist is unknown, so say "too large", not "more than 100".
    let reason = if listed.truncated {
        Some(TRUNCATED)
    } else {
        (paths.len() > MAX_UNTRACKED).then_some(UNTRACKED_CAPPED)
    };
    Ok(Untracked { files, reason })
}

/// One untracked file as an added one; `true` when its patch was cut at the budget.
async fn untracked_file(
    git: &dyn TreeSource,
    checkout: &str,
    path: &str,
    left: &mut usize,
) -> Result<(Option<DiffFile>, bool), ProjectError> {
    let mut args: Vec<&str> = CONFIG_FLAGS.to_vec();
    args.extend(["diff", "--no-index"]);
    args.extend(PATCH_FLAGS);
    args.extend(["--", DEV_NULL, path]);
    // `diff --no-index` exits 1 when the two sides differ, which is always the case here.
    let result = git.git(checkout, &args, &options(&[0, 1], *left)).await;
    if result.timed_out {
        return Err(ProjectError::user(TIMEOUT));
    }
    if !result.ok {
        return Ok((None, false));
    }
    *left = left.saturating_sub(result.stdout.len());
    let file = parse_patch(&result.stdout, result.truncated)
        .into_iter()
        .next()
        .map(|file| DiffFile {
            path: path.to_owned(),
            status: if file.status == "binary" {
                "binary"
            } else {
                "added"
            }
            .to_owned(),
            ..file
        });
    Ok((file, result.truncated))
}

/// `EDIT_KINDS`.
fn is_edit(kind: &str) -> bool {
    kind == "edit" || kind == "write"
}

/// "claude …8bec9, omp …45b5375c" per file key, newest editor first.
fn authors_by_file(
    checkout: &str,
    events: &[EventRow],
    sessions: &[SessionRow],
) -> HashMap<String, String> {
    let kind_of: HashMap<&str, &'static str> = sessions
        .iter()
        .map(|row| {
            (
                row.session_id.as_str(),
                tool_name(row.agent_kind.as_deref()),
            )
        })
        .collect();
    let checkout_key = path_key(checkout);
    let mut sorted: Vec<&EventRow> = events.iter().collect();
    sorted.sort_by(|a, b| locale_cmp(&b.ts, &a.ts));
    let mut by_file: HashMap<String, Vec<String>> = HashMap::new();
    for event in sorted {
        let Some(path) = event.path.as_deref().filter(|_| is_edit(&event.kind)) else {
            continue;
        };
        if event
            .checkout
            .as_deref()
            .is_some_and(|c| path_key(c) != checkout_key)
        {
            continue;
        }
        let kind = kind_of
            .get(event.session_id.as_str())
            .copied()
            .unwrap_or("omp");
        let label = format!("{kind} …{}", super::text::js_suffix(&event.session_id, 8));
        let list = by_file.entry(path_key(path)).or_default();
        if !list.contains(&label) {
            list.push(label);
        }
    }
    by_file
        .into_iter()
        .map(|(key, list)| (key, list.join(", ")))
        .collect()
}

fn tool_name(agent_kind: Option<&str>) -> &'static str {
    let kind = agent_kind.unwrap_or_default().to_lowercase();
    if kind.contains("claude") {
        "claude"
    } else if kind.contains("agy") {
        "agy"
    } else if kind == "sub" {
        "omp-sub"
    } else {
        "omp"
    }
}
