//! The git-reading engines against real repos: diff, merge preview, branch compare, and the
//! worktree a session start creates.

use std::time::Duration;

use serde_json::{Value, json};

use crate::ledger::db::{EventRow, SessionRow};
use crate::ledger::text::normalize_path;

use super::compare::{compare_branches, conflict_hunks};
use super::diff::{DIFF_MAX_BYTES, DiffInput, parse_patch, read_checkout_diff};
use super::error::ProjectError;
use super::git_fixture::{GitWorld, node, write_file};
use super::merge::preview_merge;
use super::runner::{ProcessRunner, Runner};
use super::session_start::create_worktree;
use super::tree::TreeNode;

fn input<'a>(
    nodes: &'a [TreeNode],
    events: &'a [EventRow],
    sessions: &'a [SessionRow],
) -> DiffInput<'a> {
    DiffInput {
        nodes,
        events,
        sessions,
        max_bytes: DIFF_MAX_BYTES,
    }
}

fn user(error: ProjectError) -> String {
    match error {
        ProjectError::User(message) => message,
        other => format!("plain: {other}"),
    }
}

fn paths(reply: &Value) -> Vec<(String, String)> {
    reply["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| {
            (
                file["path"].as_str().unwrap().to_owned(),
                file["status"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[tokio::test]
async fn an_uncommitted_diff_should_list_edits_and_new_files_with_their_editor() {
    let world = GitWorld::new("diff-uncommitted");
    let repo = world.repo("app", &[("a.txt", "one\n")]);
    write_file(&repo, "a.txt", "one\ntwo\n");
    write_file(&repo, "new.txt", "fresh\n");
    let nodes = [node("checkout", "c1", &repo)];
    let events = [EventRow {
        session_id: "session-abcdef12".to_owned(),
        kind: "edit".to_owned(),
        ts: "2026-01-01T00:00:00.000Z".to_owned(),
        path: Some(format!("{repo}/a.txt")),
        ..EventRow::default()
    }];
    let sessions = [SessionRow {
        session_id: "session-abcdef12".to_owned(),
        agent_kind: Some("claude".to_owned()),
        ..SessionRow::default()
    }];
    let msg = json!({ "checkout": repo, "scope": "uncommitted" });
    let reply = read_checkout_diff(&world.source(), &msg, &input(&nodes, &events, &sessions))
        .await
        .unwrap();
    assert_eq!(
        paths(&reply),
        [
            ("a.txt".to_owned(), "modified".to_owned()),
            ("new.txt".to_owned(), "added".to_owned())
        ]
    );
    assert_eq!(reply["files"][0]["additions"], 1);
    assert_eq!(reply["files"][0]["author"], "claude …abcdef12");
    assert_eq!(reply["checkout"], normalize_path(&repo));
    assert_eq!(reply["truncated"], false);
    assert!(reply.get("reason").is_none());
}

#[tokio::test]
async fn a_commit_diff_should_show_that_commit_only() {
    let world = GitWorld::new("diff-commit");
    let repo = world.repo("app", &[("a.txt", "one\n")]);
    world.commit(&repo, &[("b.txt", "bee\n")], "second");
    write_file(&repo, "dirty.txt", "not committed\n");
    let sha = world.git(&repo, &["rev-parse", "HEAD"]);
    let nodes = [node("checkout", "c1", &repo)];
    let msg = json!({ "checkout": repo, "scope": "commit", "sha": &sha[..10] });
    let reply = read_checkout_diff(&world.source(), &msg, &input(&nodes, &[], &[]))
        .await
        .unwrap();
    assert_eq!(paths(&reply), [("b.txt".to_owned(), "added".to_owned())]);
    assert_eq!(reply["sha"], sha);
}

#[tokio::test]
async fn a_diff_should_refuse_an_unknown_checkout_and_a_bad_sha() {
    let world = GitWorld::new("diff-refuse");
    let repo = world.repo("app", &[("a.txt", "one\n")]);
    let nodes = [node("checkout", "c1", &repo)];
    let elsewhere = json!({ "checkout": world.path(&["other"]), "scope": "uncommitted" });
    let error = read_checkout_diff(&world.source(), &elsewhere, &input(&nodes, &[], &[]))
        .await
        .unwrap_err();
    assert_eq!(
        user(error),
        "Worktree này không có trong cây Project, không xem được thay đổi."
    );
    let bad = json!({ "checkout": repo, "scope": "commit", "sha": "zz" });
    let error = read_checkout_diff(&world.source(), &bad, &input(&nodes, &[], &[]))
        .await
        .unwrap_err();
    assert_eq!(user(error), "Mã commit không hợp lệ.");
    let branch = json!({ "checkout": repo, "scope": "compare", "sha": "nope" });
    let error = read_checkout_diff(&world.source(), &branch, &input(&nodes, &[], &[]))
        .await
        .unwrap_err();
    assert_eq!(
        user(error),
        "Không tìm thấy nhánh cần so sánh trong worktree."
    );
}

#[test]
fn a_patch_should_split_into_files_hunks_and_renames() {
    let patch = "diff --git a/x.txt b/x.txt\nindex 1..2 100644\n--- a/x.txt\n+++ b/x.txt\n@@ -1 +1,2 @@\n one\n+two\n\
diff --git a/old.txt b/new.txt\nsimilarity index 100%\nrename from old.txt\nrename to new.txt\n\
diff --git a/../evil b/../evil\n--- a/../evil\n+++ b/../evil\n";
    let files = parse_patch(patch, false);
    assert_eq!(files.len(), 2);
    assert_eq!(
        (files[0].additions, files[0].hunks[0].content.as_str()),
        (1, " one\n+two")
    );
    assert_eq!(
        (files[1].path.as_str(), files[1].status.as_str()),
        ("new.txt", "renamed")
    );
    assert_eq!(files[1].old_path.as_deref(), Some("old.txt"));
    // A cut patch drops its last, partial file.
    assert_eq!(parse_patch(patch, true).len(), 2);
}

/// A repo with `main` and a `feature` branch that both changed `a.txt`'s only line.
fn diverged(world: &GitWorld) -> String {
    let repo = world.repo("app", &[("a.txt", "base\n"), ("same.txt", "x\n")]);
    world.git(&repo, &["checkout", "-q", "-b", "feature"]);
    world.commit(
        &repo,
        &[("a.txt", "feature\n"), ("f.txt", "f\n")],
        "feature work",
    );
    world.git(&repo, &["checkout", "-q", "main"]);
    world.commit(&repo, &[("a.txt", "main\n")], "main work");
    repo
}

#[tokio::test]
async fn a_merge_preview_should_name_the_conflicting_files() {
    let world = GitWorld::new("merge");
    let repo = diverged(&world);
    let nodes = [node("repository", "r1", &repo)];
    let msg = json!({ "repo": repo, "branchA": "main", "branchB": " feature " });
    let reply = preview_merge(&world.source(), &msg, &nodes).await.unwrap();
    assert_eq!(reply["clean"], false);
    assert_eq!(reply["conflicts"], json!(["a.txt"]));
    assert_eq!(reply["branchB"], "feature");
    let same = json!({ "repo": repo, "branchA": "main", "branchB": "main" });
    let error = preview_merge(&world.source(), &same, &nodes)
        .await
        .unwrap_err();
    assert_eq!(user(error), "Chọn hai nhánh khác nhau để thử gộp.");
    let missing = json!({ "repo": repo, "branchA": "main", "branchB": "ghost" });
    let error = preview_merge(&world.source(), &missing, &nodes)
        .await
        .unwrap_err();
    assert_eq!(user(error), "Không tìm thấy nhánh ghost trong repo.");
}

#[tokio::test]
async fn a_branch_compare_should_show_both_sides_and_the_conflict_hunks() {
    let world = GitWorld::new("compare");
    let repo = diverged(&world);
    write_file(&repo, "dirty.txt", "d\n");
    let nodes = [node("repository", "r1", &repo)];
    let msg = json!({ "repo": repo, "branchA": "main", "branchB": "feature" });
    let reply = compare_branches(&world.source(), &msg, &nodes)
        .await
        .unwrap();
    assert_eq!(reply["a"]["checkout"], normalize_path(&repo));
    assert_eq!(
        reply["a"]["dirtyFiles"],
        json!([{ "path": "dirty.txt", "status": "??" }])
    );
    assert!(reply["b"].get("checkout").is_none());
    assert_eq!(reply["b"]["lastCommitSubject"], "feature work");
    assert_eq!(reply["onlyA"].as_array().unwrap().len(), 1);
    assert_eq!(reply["onlyB"][0]["subject"], "feature work");
    let files: Vec<&str> = reply["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap())
        .collect();
    assert_eq!(files, ["a.txt", "f.txt"]);
    assert_eq!(reply["files"][0]["conflict"], true);
    assert_eq!(reply["mergeClean"], false);
    assert_eq!(reply["conflicts"][0]["hunks"][0]["ours"], "main");
    assert_eq!(reply["conflicts"][0]["hunks"][0]["theirs"], "feature");
}

#[test]
fn conflict_hunks_should_keep_only_ours_under_diff3() {
    let content = "top\n<<<<<<< ours\nmine\n||||||| base\nold\n=======\ntheirs\n>>>>>>> theirs\n";
    assert_eq!(
        conflict_hunks(content),
        [json!({ "line": 2, "ours": "mine", "theirs": "theirs" })]
    );
}

#[tokio::test]
async fn a_session_worktree_should_branch_off_origin_main_beside_the_repo() {
    let world = GitWorld::new("worktree");
    let origin = world.path(&["origin.git"]);
    std::fs::create_dir_all(&origin).unwrap();
    world.git(&origin, &["init", "-q", "--bare", "-b", "main"]);
    let repo = world.repo("app", &[("a.txt", "one\n")]);
    world.git(&repo, &["remote", "add", "origin", &origin]);
    world.git(&repo, &["push", "-q", "origin", "main"]);
    let runner = ProcessRunner {
        env: world.env.clone(),
    };
    let first = create_worktree(&runner, &repo, "Sửa lỗi Đăng nhập")
        .await
        .unwrap();
    assert_eq!(first, world.path(&["app.worktrees", "sua-loi-dang-nhap"]));
    assert_eq!(
        world.git(&first, &["branch", "--show-current"]),
        "project/sua-loi-dang-nhap"
    );
    let second = create_worktree(&runner, &repo, "Sửa lỗi Đăng nhập")
        .await
        .unwrap();
    assert_eq!(
        second,
        world.path(&["app.worktrees", "sua-loi-dang-nhap-2"])
    );
}

#[tokio::test]
async fn a_worktree_without_origin_should_fail_with_gits_reason() {
    let world = GitWorld::new("worktree-no-origin");
    let repo = world.repo("app", &[("a.txt", "one\n")]);
    let runner = ProcessRunner {
        env: world.env.clone(),
    };
    let error = create_worktree(&runner, &repo, "viec").await.unwrap_err();
    assert!(user(error).starts_with("Không tải được origin/main: "));
}

#[tokio::test]
async fn the_process_runner_should_run_argv_in_the_folder() {
    let world = GitWorld::new("runner");
    let repo = world.repo("app", &[("a.txt", "one\n")]);
    let runner = ProcessRunner {
        env: world.env.clone(),
    };
    let argv = [
        "git".to_owned(),
        "rev-parse".to_owned(),
        "--show-toplevel".to_owned(),
    ];
    let result = runner.run(&argv, &repo, Duration::from_secs(30)).await;
    assert_eq!(result.code, Some(0));
    assert_eq!(normalize_path(result.stdout.trim()), normalize_path(&repo));
}
