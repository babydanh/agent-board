//! F1 over a real socket and a real git repository: what a job changed in its own worktree.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/orchestra.rs"]
mod support;

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};
use support::{Lab, Ws, ask, until};

const BRANCH: &str = "worktree-agent-task1";

fn git(dir: &Path, args: &[&str]) -> String {
    let done = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(["-c", "core.autocrlf=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(done.status.success(), "git {args:?}: {done:?}");
    String::from_utf8_lossy(&done.stdout).trim().to_owned()
}

fn write(folder: &Path, name: &str, text: &str) {
    std::fs::write(folder.join(name), text).unwrap();
}

/// The project as a repository on `work`, and the job's worktree as Claude Code makes it.
fn repository(lab: &Lab) -> PathBuf {
    let project = lab.root.join("project");
    git(&project, &["init", "-q", "-b", "work"]);
    git(&project, &["config", "core.autocrlf", "false"]);
    write(&project, "a.txt", "one\ntwo\n");
    write(&project, "old.txt", "a long enough line\nand another one\n");
    git(&project, &["add", "."]);
    git(&project, &["commit", "-qm", "start"]);
    let tree = project.join(".claude/worktrees/agent-task1");
    let path = tree.to_str().unwrap();
    git(&project, &["worktree", "add", "-q", "-b", BRANCH, path]);
    tree
}

/// A conductor with job 1 in the worktree and job 2 without one; their ids.
async fn jobs(lab: &Lab) -> (Ws, String, String) {
    let call = |n: u8, isolation: Value| {
        json!({ "type": "assistant", "parent_tool_use_id": null, "message": { "content": [
            { "type": "tool_use", "id": format!("tool{n}"), "name": "Agent", "input": { "isolation": isolation } }] } })
    };
    let started = |n: u8| {
        json!({ "type": "system", "subtype": "task_started", "task_id": format!("task{n}"), "tool_use_id": format!("tool{n}"),
            "description": format!("Việc {n}"), "subagent_type": "general-purpose", "is_backgrounded": true })
    };
    let stream = lab.root.join("stream.jsonl");
    let lines = [
        call(1, json!("worktree")),
        started(1),
        call(2, Value::Null),
        started(2),
    ];
    let text = lines.map(|line| line.to_string()).join("\n") + "\n";
    std::fs::write(&stream, text).unwrap();
    let mut ws = lab.with_conductor().await;
    let send =
        json!({ "type": "send", "id": "o1", "text": format!("REPLAY {}", stream.display()) });
    ask(&mut ws, "s", &send).await;
    let two = |m: &Value| {
        m["orchestra"]["jobs"]
            .as_array()
            .is_some_and(|j| j.len() == 2)
    };
    let jobs = until(&mut ws, two).await["orchestra"]["jobs"].clone();
    let id = |at: usize| jobs[at]["id"].as_str().unwrap().to_owned();
    (ws, id(0), id(1))
}

async fn open(ws: &mut Ws, name: &str, job: &str) -> Value {
    let open =
        json!({ "type": "open", "topic": "changes", "params": { "id": "o1", "jobId": job } });
    ask(ws, name, &open).await;
    let pushed = until(ws, |m| m["type"] == "push" && m["open"] == name).await;
    pushed["data"].clone()
}

async fn diff(ws: &mut Ws, job: &str, path: &str, after: Option<&str>) -> Value {
    let mut params = json!({ "id": "o1", "jobId": job, "path": path });
    if let Some(after) = after {
        params["after"] = json!(after);
    }
    ask(
        ws,
        "d",
        &json!({ "type": "changes.diff", "params": params }),
    )
    .await;
    until(ws, |m| m["commandId"] == "d").await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_shows_what_it_changed_committed_or_not() {
    let lab = Lab::new().await;
    let tree = repository(&lab);
    let base = git(&tree, &["rev-parse", "--short=8", "HEAD"]);
    write(&tree, "a.txt", "one\nTWO\nthree\n");
    git(&tree, &["mv", "old.txt", "new.txt"]);
    git(&tree, &["commit", "-qam", "work"]);
    write(&tree, "loose.txt", "x\ny\n");
    write(&tree, ".env", "TOKEN=abc\n");
    std::fs::write(tree.join("p.bin"), [0, 1, 2]).unwrap();
    let (mut ws, job, plain) = jobs(&lab).await;

    let shown = open(&mut ws, "c", &job).await;
    assert_eq!(
        (&shown["branch"], &shown["base"]),
        (&json!(BRANCH), &json!(base))
    );
    assert_eq!(shown["truncated"], false);
    let mut files = shown["files"].as_array().unwrap().clone();
    files.sort_by_key(|f| f["path"].to_string());
    assert_eq!(
        files,
        [
            json!({ "path": ".env", "state": "added" }),
            json!({ "path": "a.txt", "state": "modified", "added": 2, "removed": 1 }),
            json!({ "path": "loose.txt", "state": "added", "added": 2, "removed": 0 }),
            json!({ "path": "new.txt", "from": "old.txt", "state": "renamed", "added": 0, "removed": 0 }),
            json!({ "path": "p.bin", "state": "added" }),
        ]
    );

    let reply = diff(&mut ws, &job, "a.txt", None).await;
    assert_eq!(
        reply["data"]["items"][0]["lines"],
        json!([" one", "-two", "+TWO", "+three"])
    );
    let loose = diff(&mut ws, &job, "loose.txt", None).await;
    assert_eq!(loose["data"]["items"][0]["lines"], json!(["+x", "+y"]));
    assert_eq!(
        diff(&mut ws, &job, "p.bin", None).await["data"]["binary"],
        true
    );
    // A secret is listed, never shown; only listed files are read at all.
    for path in [".env", "../stream.jsonl", "old.txt"] {
        assert_eq!(
            diff(&mut ws, &job, path, None).await["type"],
            "refused",
            "{path}"
        );
    }

    // A change made while it is open comes by itself.
    write(&tree, "later.txt", "z\n");
    let more = |m: &Value| m["open"] == "c" && m["data"]["files"].as_array().unwrap().len() == 6;
    until(&mut ws, more).await;

    assert_eq!(
        open(&mut ws, "p", &plain).await,
        json!({ "files": [], "truncated": false })
    );
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_merged_and_removed_worktree_still_shows_what_it_brought() {
    let lab = Lab::new().await;
    let tree = repository(&lab);
    write(&tree, "a.txt", "one\n");
    git(&tree, &["commit", "-qam", "work"]);
    let project = lab.root.join("project");
    git(&project, &["merge", "-q", "--no-edit", BRANCH]);
    git(&project, &["worktree", "remove", tree.to_str().unwrap()]);
    let (mut ws, job, _) = jobs(&lab).await;
    assert_eq!(
        open(&mut ws, "c", &job).await["files"],
        json!([{ "path": "a.txt", "state": "modified", "added": 0, "removed": 1 }])
    );
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_list_or_a_diff_that_is_cut_says_so() {
    let lab = Lab::new().await;
    let tree = repository(&lab);
    write(
        &tree,
        "a.txt",
        &format!("{}\n", "x".repeat(99)).repeat(22_000),
    );
    for n in 0..99 {
        write(&tree, &format!("new{n}.txt"), "x\n");
    }
    let (mut ws, job, _) = jobs(&lab).await;
    let shown = open(&mut ws, "c", &job).await;
    assert_eq!(shown["truncated"], false);
    write(&tree, "one-hundred.txt", "x\n");
    until(&mut ws, |m| {
        m["data"]["files"]
            .as_array()
            .is_some_and(|f| f.len() == 101)
    })
    .await;
    write(&tree, "one-too-many.txt", "x\n");
    until(&mut ws, |m| m["data"]["truncated"] == true).await;

    // Over the 2 MiB that are read of a diff: its last page tells.
    let (mut after, mut told) = (None::<String>, Vec::new());
    loop {
        let reply = diff(&mut ws, &job, "a.txt", after.as_deref()).await;
        told.push(reply["data"]["truncated"] == true);
        after = reply["data"]["next"].as_str().map(str::to_owned);
        if after.is_none() {
            break;
        }
    }
    assert_eq!(told.pop(), Some(true));
    assert!(!told.contains(&true));
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_long_diff_comes_in_pages() {
    let lab = Lab::new().await;
    let tree = repository(&lab);
    let filler = "x".repeat(80);
    let long: Vec<String> = (0..3000).map(|n| format!("line {n} {filler}")).collect();
    let long = long.join("\n") + "\n";
    write(&tree, "big.txt", &long);
    let (mut ws, job, _) = jobs(&lab).await;
    open(&mut ws, "c", &job).await;
    let (mut lines, mut after, mut pages) = (0, None::<String>, 0);
    loop {
        let reply = diff(&mut ws, &job, "big.txt", after.as_deref()).await;
        assert_eq!(reply["type"], "reply");
        let items = reply["data"]["items"].as_array().unwrap();
        lines += items
            .iter()
            .map(|h| h["lines"].as_array().unwrap().len())
            .sum::<usize>();
        pages += 1;
        after = reply["data"]["next"].as_str().map(str::to_owned);
        if after.is_none() {
            break;
        }
    }
    assert_eq!(lines, 3000);
    assert!(pages > 1);
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_job_with_a_worktree_is_counted_for_its_card() {
    let lab = Lab::new().await;
    let tree = repository(&lab);
    write(&tree, "a.txt", "one\nTWO\nthree\n");
    git(&tree, &["commit", "-qam", "work"]);
    write(&tree, "loose.txt", "x\ny\n");
    let (mut ws, job, _) = jobs(&lab).await;
    let open = json!({ "type": "open", "topic": "changes.totals", "params": {} });
    ask(&mut ws, "t", &open).await;
    let pushed = until(&mut ws, |m| m["type"] == "push" && m["open"] == "t").await;
    // The job without a worktree of its own has no changes anybody could call its own.
    assert_eq!(
        pushed["data"]["jobs"],
        json!([{ "id": "o1", "jobId": job, "added": 4, "removed": 1, "files": 2,
            "worktree": "agent-task1", "branch": BRANCH }])
    );
    lab.end().await;
}
