//! What the app sees for itself while a worker works: the check and its exit code, the hard
//! stops, and when a session is made smaller.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use pa_orchestra::conductor::{Conductor, Effect, Work};
use serde_json::{Value, json};

const CHECK: &str = "cargo test -p api";

fn feed(c: &mut Conductor, generation: u64, event: &Value) -> Vec<Effect> {
    c.line(generation, event.to_string().as_bytes(), 2)
}

fn result() -> Value {
    json!({ "type": "result", "subtype": "success", "is_error": false, "result": "ok" })
}

fn say(text: &str, tokens: u64) -> Value {
    json!({ "type": "assistant", "parent_tool_use_id": null, "message": {
        "usage": { "input_tokens": 0, "cache_read_input_tokens": tokens, "cache_creation_input_tokens": 0 },
        "content": [{ "type": "text", "text": text }] } })
}

fn run(c: &mut Conductor, generation: u64, id: &str, command: &str, failed: Option<&str>) {
    feed(
        c,
        generation,
        &json!({ "type": "assistant", "parent_tool_use_id": null, "message": { "content": [
            { "type": "tool_use", "id": id, "name": "Bash", "input": { "command": command } }] } }),
    );
    let content = failed.map_or_else(|| "ok".to_owned(), str::to_owned);
    feed(
        c,
        generation,
        &json!({ "type": "user", "parent_tool_use_id": null, "message": { "content": [
            { "type": "tool_result", "tool_use_id": id, "is_error": failed.is_some(), "content": content }] } }),
    );
}

/// A harmless command the app would let through without a word.
fn asks(c: &mut Conductor, generation: u64, request: &str) -> bool {
    let effects = feed(
        c,
        generation,
        &json!({ "type": "control_request", "request_id": request, "request": {
            "subtype": "can_use_tool", "tool_name": "Bash", "tool_use_id": request,
            "input": { "command": "ls" } } }),
    );
    let answered = effects.iter().any(|effect| match effect {
        Effect::Write { line, .. } => line.contains("\"behavior\":\"allow\""),
        _ => false,
    });
    !answered
}

/// A worker on work from above that has `check`, with its program answering.
fn working(folder: &str, check: &str) -> (Conductor, u64) {
    let mut c = Conductor::new("w1", "Backend", folder, 0);
    c.make_worker("o1");
    let mut work = json!({ "from": "o1", "job": "j1", "text": "Sửa API" });
    if !check.is_empty() {
        work["check"] = json!(check);
    }
    c.queue_work(serde_json::from_value::<Work>(work).unwrap());
    let (_, effects) = c.next_work(1).unwrap();
    let generation = effects.iter().find_map(|effect| match effect {
        Effect::Spawn { generation, .. } => Some(*generation),
        _ => None,
    });
    let generation = generation.unwrap();
    feed(
        &mut c,
        generation,
        &json!({ "type": "system", "subtype": "init", "session_id": "s1" }),
    );
    (c, generation)
}

/// The turn ends with `words`; what goes up.
fn end(c: &mut Conductor, generation: u64, words: &str) -> Result<String, String> {
    feed(c, generation, &say(words, 1_000));
    feed(c, generation, &result());
    c.finished_work().unwrap().1
}

fn repository(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("pa-limits-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    commit(&dir);
    dir.to_str().unwrap().to_owned()
}

fn git(dir: &std::path::Path, args: &[&str]) {
    let mut command = std::process::Command::new("git");
    command
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"]);
    assert!(command.args(args).status().unwrap().success());
}

fn commit(dir: &std::path::Path) {
    git(dir, &["commit", "-q", "--allow-empty", "-m", "c"]);
}

#[test]
fn done_counts_with_a_commit_and_the_exit_code_the_app_saw() {
    let folder = repository("done");
    let (mut c, g) = working(&folder, CHECK);
    run(&mut c, g, "t1", &format!("cd {folder} && {CHECK}"), None);
    commit(std::path::Path::new(&folder));
    let report = end(&mut c, g, "Xong").unwrap();
    assert!(report.contains("mã thoát 0"), "{report}");
    std::fs::remove_dir_all(folder).unwrap();
}

/// Stopped after its commit and gone on with: that commit is this work's too.
#[test]
fn a_commit_from_before_a_stop_counts_when_the_work_goes_on() {
    let folder = repository("again");
    let told = std::process::Command::new("git")
        .args(["-C", &folder, "rev-parse", "HEAD"])
        .output()
        .unwrap();
    let before = String::from_utf8(told.stdout).unwrap().trim().to_owned();
    commit(std::path::Path::new(&folder));
    let mut c = Conductor::new("w1", "Backend", &folder, 0);
    c.make_worker("o1");
    let work =
        json!({ "from": "o1", "job": "j1", "text": "Sửa API", "check": CHECK, "head": before });
    c.queue_work(serde_json::from_value::<Work>(work).unwrap());
    let (_, effects) = c.next_work(1).unwrap();
    let Some(Effect::Spawn { generation, .. }) = effects.first() else {
        panic!("{effects:?}")
    };
    let g = *generation;
    run(&mut c, g, "t1", CHECK, None);
    let report = end(&mut c, g, "Xong");
    assert!(report.is_ok(), "{report:?}");
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_word_that_it_passed_is_not_a_pass() {
    let folder = repository("word");
    for (ran, expected) in [
        (None, "không thấy"),
        (
            Some((CHECK.to_owned(), Some("Exit code 101\nboom"))),
            "mã thoát 101",
        ),
        // Its exit code is that of `tail`, not of the check.
        (Some((format!("{CHECK} | tail"), None)), "không thấy"),
    ] {
        let (mut c, g) = working(&folder, CHECK);
        if let Some((command, failed)) = ran {
            run(&mut c, g, "t1", &command, failed);
        }
        commit(std::path::Path::new(&folder));
        let report = end(&mut c, g, "Test qua hết").unwrap_err();
        assert!(report.contains(expected), "{report}");
    }
    // The check passed, but the work was not committed. (Nothing left over: TC-DONE-01.)
    std::fs::write(std::path::Path::new(&folder).join("left.txt"), "x").unwrap();
    let (mut c, g) = working(&folder, CHECK);
    run(&mut c, g, "t1", CHECK, None);
    let report = end(&mut c, g, "Xong").unwrap_err();
    assert!(report.contains("commit"), "{report}");
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn three_failed_rounds_of_the_check_ask_the_user() {
    let (mut c, g) = working("/tmp/x", CHECK);
    for round in ["a", "b"] {
        run(
            &mut c,
            g,
            round,
            CHECK,
            Some(&format!("Exit code 1\n{round}")),
        );
    }
    assert!(!asks(&mut c, g, "r1"), "two rounds are not yet the limit");
    run(&mut c, g, "c", CHECK, Some("Exit code 1\nc"));
    assert!(asks(&mut c, g, "r2"));
    // Allowed once by the user: the count starts anew.
    let ask = c.view().ask.into_iter().next().unwrap();
    c.answer(&ask.id, &["allow".to_owned()]).unwrap();
    assert!(!asks(&mut c, g, "r3"));
}

#[test]
fn the_same_error_again_and_again_asks_the_user() {
    let (mut c, g) = working("/tmp/x", "");
    for n in ["a", "b", "c"] {
        run(&mut c, g, n, "node x.js", Some("Exit code 1\nENOENT x.js"));
    }
    assert!(asks(&mut c, g, "r1"));
}

/// The user gave full rights: long work or a hard error is no reason to ask for every command.
#[test]
fn with_full_rights_no_limit_makes_it_ask() {
    let (mut c, g) = working("/tmp/x", CHECK);
    c.set_full_rights(true);
    for n in 0..200 {
        run(&mut c, g, &format!("s{n}"), "ls", None);
    }
    assert!(!asks(&mut c, g, "r1"), "many steps");
    for n in ["a", "b", "c"] {
        run(&mut c, g, n, CHECK, Some("Exit code 1\nENOENT x.js"));
    }
    assert!(!asks(&mut c, g, "r2"), "the check failed again and again");
    let said = format!("{:?}", c.view().chat);
    assert!(!said.contains("bấm cho phép"), "{said}");
}

#[test]
fn a_full_session_in_the_middle_of_work_is_compacted() {
    let (mut c, g) = working("/tmp/x", "");
    c.send("thêm: nhớ viết test", None, 2).unwrap();
    feed(&mut c, g, &say("đang làm", 190_000));
    // A job of its own keeps the work open.
    feed(
        &mut c,
        g,
        &json!({ "type": "system", "subtype": "task_started", "task_id": "k1",
            "tool_use_id": "u1", "description": "chạy test", "subagent_type": "general-purpose",
            "is_backgrounded": true }),
    );
    let effects = feed(&mut c, g, &result());
    let compact = effects.iter().any(|effect| match effect {
        Effect::Write { line, .. } => line.contains("/compact "),
        _ => false,
    });
    assert!(compact, "{effects:?}");
}

#[test]
fn other_work_for_a_big_session_starts_from_its_notes() {
    let (mut c, g) = working("/tmp/x", "");
    feed(&mut c, g, &say("xong", 120_000));
    feed(&mut c, g, &result());
    c.finished_work().unwrap().1.unwrap();
    let work = json!({ "from": "o1", "job": "j2", "text": "Việc khác" });
    c.queue_work(serde_json::from_value::<Work>(work).unwrap());
    let (_, effects) = c.next_work(3).unwrap();
    let written: Vec<&str> = effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Write { line, .. } => Some(line.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(written.len(), 1, "{written:?}");
    assert!(written[0].contains("Ghi sổ"), "{written:?}");
}

/// A command sent to the background answers at once, without the check having run.
#[test]
fn a_check_run_in_the_background_is_no_proof() {
    let (mut c, generation) = working("/tmp/x", "cargo test");
    let call = json!({ "type": "assistant", "parent_tool_use_id": null, "message": { "content": [
        { "type": "tool_use", "id": "t1", "name": "Bash",
          "input": { "command": "cargo test", "run_in_background": true } }] } });
    feed(&mut c, generation, &call);
    let started = json!({ "type": "user", "parent_tool_use_id": null, "message": { "content": [
        { "type": "tool_result", "tool_use_id": "t1",
          "content": "Command running in background with ID: b1" }] } });
    feed(&mut c, generation, &started);
    let said = end(
        &mut c,
        generation,
        "Đã làm: sửa\nĐã kiểm: cargo test\nCòn lại: không",
    );
    assert!(said.is_err(), "{said:?}");
}
