//! Port of `mergePreview.ts` + `projectMergePreviewEngine.ts`: would merging branch B into branch A
//! conflict? Answered with `git merge-tree --write-tree`, which merges in memory (no checkout,
//! index, ref or worktree changes). Only committed work is compared.

use std::time::Duration;

use serde_json::{Value, json};

use crate::ledger::process::RunOptions;

use super::diff::{is_sha, known_path};
use super::error::ProjectError;
use super::replies::text;
use super::tree::{TreeNode, TreeSource};

/// Structured merge drivers can take a minute on large files before falling back to git.
const MERGE_TIMEOUT: Duration = Duration::from_secs(120);
const MERGE_OUTPUT_MAX_BYTES: usize = 1024 * 1024;
const REF_MAX_LENGTH: usize = 255;

const UNKNOWN_REPO: &str = "Repo này không có trong cây Project.";
const BAD_BRANCH: &str = "Tên nhánh không hợp lệ.";
const SAME_BRANCH: &str = "Chọn hai nhánh khác nhau để thử gộp.";
const TIMEOUT: &str = "Thử gộp quá lâu, đã dừng. Thử lại sau.";
const FAILED: &str = "Git không thử gộp được hai nhánh này (git cần bản 2.38 trở lên).";
const COMMITTED_ONLY: &str =
    "Chỉ xét phần đã commit; file chưa commit ở hai worktree không được tính.";

/// `checkedRef`: a branch name or sha safe to pass as one argv item, never read as an option.
pub(crate) fn checked_ref(raw: &str) -> Option<String> {
    let name = super::text::js_trim(raw);
    let units = name.encode_utf16().count();
    let unsafe_char =
        name.contains(|ch: char| super::text::is_js_space(ch) || "\0~^:?*[\\".contains(ch));
    let valid = units > 0
        && units <= REF_MAX_LENGTH
        && !name.starts_with('-')
        && !name.contains("..")
        && !unsafe_char;
    valid.then(|| name.to_owned())
}

/// The repo a request names, if the tree shows it.
pub(crate) fn known_repo(msg: &Value, nodes: &[TreeNode]) -> Result<String, ProjectError> {
    // A repo that is not text fails as Node's `ledgerPathKey(undefined)` does: a plain error.
    let raw = text(msg, "repo").ok_or_else(|| ProjectError::plain("repo is not a string"))?;
    known_path(raw, nodes, "repository").ok_or_else(|| ProjectError::user(UNKNOWN_REPO))
}

/// The branch a request names under `key`; a missing one fails as Node's `.trim()` would.
pub(crate) fn branch(msg: &Value, key: &str, refusal: &str) -> Result<String, ProjectError> {
    let raw = text(msg, key).ok_or_else(|| ProjectError::plain("branch is not a string"))?;
    checked_ref(raw).ok_or_else(|| ProjectError::user(refusal))
}

/// `previewBranchMerge`: the reply without its request id.
pub(crate) async fn preview_merge(
    git: &dyn TreeSource,
    msg: &Value,
    nodes: &[TreeNode],
) -> Result<Value, ProjectError> {
    let repo = known_repo(msg, nodes)?;
    let branch_a = branch(msg, "branchA", BAD_BRANCH)?;
    let branch_b = branch(msg, "branchB", BAD_BRANCH)?;
    if branch_a == branch_b {
        return Err(ProjectError::user(SAME_BRANCH));
    }
    let sha_a = commit_of(git, &repo, &branch_a).await?;
    let sha_b = commit_of(git, &repo, &branch_b).await?;
    let args = [
        "merge-tree",
        "--write-tree",
        "--name-only",
        "--no-messages",
        "-z",
        &sha_a,
        &sha_b,
    ];
    // Exit 1 means "merged with conflicts", a normal answer.
    let options = RunOptions {
        cwd: None,
        timeout: MERGE_TIMEOUT,
        ok_codes: &[0, 1],
        max_bytes: MERGE_OUTPUT_MAX_BYTES,
        env: &[],
    };
    let result = git.git(&repo, &args, &options).await;
    if result.timed_out {
        return Err(ProjectError::user(TIMEOUT));
    }
    if !result.ok {
        return Err(ProjectError::user(FAILED));
    }
    let clean = result.code == Some(0);
    let conflicts = if clean {
        Vec::new()
    } else {
        conflict_files(&result.stdout)
    };
    Ok(json!({
        "type": "projectMergePreviewResult",
        "repo": repo,
        "branchA": branch_a,
        "branchB": branch_b,
        "clean": clean,
        "conflicts": conflicts,
        "reason": COMMITTED_ONLY,
    }))
}

async fn commit_of(git: &dyn TreeSource, repo: &str, name: &str) -> Result<String, ProjectError> {
    let spec = format!("{name}^{{commit}}");
    let options = RunOptions {
        cwd: None,
        timeout: Duration::from_secs(10),
        ok_codes: &[0, 1],
        max_bytes: 4096,
        env: &[],
    };
    let result = git
        .git(repo, &["rev-parse", "--verify", "--quiet", &spec], &options)
        .await;
    if result.timed_out {
        return Err(ProjectError::user(TIMEOUT));
    }
    let sha = super::text::js_trim(&result.stdout);
    if result.code != Some(0) || !is_sha(sha, 4) {
        return Err(ProjectError::User(format!(
            "Không tìm thấy nhánh {name} trong repo."
        )));
    }
    Ok(sha.to_owned())
}

/// `-z --name-only` output: the tree id, then each conflicted path, all NUL-terminated.
fn conflict_files(stdout: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    stdout
        .split('\0')
        .skip(1)
        .filter(|entry| !entry.is_empty() && seen.insert(*entry))
        .map(str::to_owned)
        .collect()
}
