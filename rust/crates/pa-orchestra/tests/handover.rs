//! A hand-over down and a report up carry fixed fields, and are sent back when one is missing.
//! A check is given only the criteria, the commit and how to test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use pa_orchestra::conductor::{Conductor, Effect, Work};
use serde_json::{Value, json};

const WHOLE: &str = "Đã làm: sửa\nĐã kiểm: cargo test → 0\nCòn lại: không";

fn feed(c: &mut Conductor, generation: u64, event: &Value) -> Vec<Effect> {
    c.line(generation, event.to_string().as_bytes(), 2)
}

fn say(c: &mut Conductor, generation: u64, text: &str) -> Vec<Effect> {
    let event = json!({ "type": "assistant", "parent_tool_use_id": null,
        "message": { "content": [{ "type": "text", "text": text }] } });
    let mut effects = feed(c, generation, &event);
    let result =
        json!({ "type": "result", "subtype": "success", "is_error": false, "result": "ok" });
    effects.extend(feed(c, generation, &result));
    effects
}

fn written(effects: &[Effect]) -> String {
    let lines = effects.iter().filter_map(|effect| match effect {
        Effect::Write { line, .. } => Some(line.clone()),
        _ => None,
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn started(c: &mut Conductor, effects: &[Effect]) -> u64 {
    let generation = effects.iter().find_map(|effect| match effect {
        Effect::Spawn { generation, .. } => Some(*generation),
        _ => None,
    });
    let generation = generation.unwrap();
    let init = json!({ "type": "system", "subtype": "init", "session_id": "s1" });
    feed(c, generation, &init);
    generation
}

fn worker(name: &str, folder: &str, done: &str) -> (Conductor, u64, String) {
    let mut c = Conductor::new("w1", name, folder, 0);
    c.make_worker("o1");
    let work = json!({ "from": "o1", "job": "j1", "text": "Sửa API cho nhanh", "done": done,
        "check": "cargo test -p api" });
    c.queue_work(serde_json::from_value::<Work>(work).unwrap());
    let (_, effects) = c.next_work(1).unwrap();
    let told = written(&effects);
    let generation = started(&mut c, &effects);
    (c, generation, told)
}

#[test]
fn a_report_without_its_fields_is_sent_back_once() {
    let (mut c, generation, told) = worker("Backend", "/tmp/x", "lưu không mất người");
    assert!(
        told.is_empty() || told.contains("lưu không mất người"),
        "{told}"
    );
    let back = written(&say(&mut c, generation, "Xong rồi"));
    assert!(
        back.contains("Đã kiểm") && back.contains("Còn lại"),
        "{back}"
    );
    assert!(c.finished_work().is_none(), "asked for it again first");
    let again = written(&say(&mut c, generation, "Vẫn xong"));
    assert!(!again.contains("Còn lại"), "only once: {again}");
    assert!(c.finished_work().is_some());
}

#[test]
fn a_whole_report_goes_up_at_once() {
    let (mut c, generation, _) = worker("Backend", "/tmp/x", "lưu không mất người");
    ran(&mut c, generation, "cargo test -p api");
    assert_eq!(written(&say(&mut c, generation, WHOLE)), "");
    assert!(c.finished_work().is_some());
}

#[test]
fn a_check_is_given_criteria_commit_and_how_to_test_only() {
    let folder = env!("CARGO_MANIFEST_DIR");
    let (c, _, _) = worker("Kiểm thử", folder, "lưu không mất người");
    let view = serde_json::to_string(&c.view().chat).unwrap();
    assert!(view.contains("lưu không mất người"), "{view}");
    assert!(view.contains("cargo test -p api"), "{view}");
    assert!(view.contains("Commit: "), "{view}");
    assert!(!view.contains("Sửa API cho nhanh"), "{view}");
}

fn plan(done: &str) -> String {
    let part = json!([{ "id": "1", "title": "Phần", "after": [], "to": "Web",
        "task": "Sửa", "done": done, "check": "không" }]);
    format!("```plan\n{part}\n```")
}

#[test]
fn a_hand_over_without_its_fields_is_sent_back_to_the_planner() {
    let mut c = Conductor::new("p1", "Dự án", "/tmp/x", 0);
    c.set_parent("o0");
    let effects = c.send("Làm đi", None, 1).unwrap();
    let generation = started(&mut c, &effects);
    let back = written(&say(&mut c, generation, &plan("")));
    assert!(back.contains("done"), "{back}");
    assert!(c.view().plan.is_none(), "not offered to the user yet");
    let again = written(&say(&mut c, generation, &plan("trang chủ mở được")));
    assert!(!again.contains("done"), "{again}");
    let view = c.view();
    let parts = view.plan.unwrap().parts;
    assert_eq!(parts[0].done, "trang chủ mở được");
    assert_eq!(parts[0].check, "", "\"không\" names no command");
}

/// A checker starts a new session every time, so a full one is never asked for notes first: the
/// program it was about to start must not be lost.
#[test]
fn a_checker_with_a_full_session_still_starts_its_next_check() {
    let folder = env!("CARGO_MANIFEST_DIR");
    let (mut c, generation, _) = worker("Kiểm thử", folder, "lưu không mất người");
    ran(&mut c, generation, "cargo test -p api");
    let full = json!({ "type": "assistant", "parent_tool_use_id": null, "message": {
        "content": [{ "type": "text", "text": WHOLE }],
        "usage": { "input_tokens": 10, "cache_read_input_tokens": 180_000,
            "cache_creation_input_tokens": 0 } } });
    feed(&mut c, generation, &full);
    feed(
        &mut c,
        generation,
        &json!({ "type": "result", "subtype": "success",
        "is_error": false, "result": "ok" }),
    );
    assert!(c.finished_work().is_some());
    c.exited(generation, "", 3);
    let work = json!({ "from": "o1", "job": "j2", "text": "Soát", "done": "xong", "check": "" });
    c.queue_work(serde_json::from_value::<Work>(work).unwrap());
    let (_, effects) = c.next_work(4).unwrap();
    assert!(
        effects.iter().any(|e| matches!(e, Effect::Spawn { .. })),
        "no program was started"
    );
}

fn given(folder: &str, check: &str) -> (Conductor, u64) {
    let mut c = Conductor::new("w1", "Backend", folder, 0);
    c.make_worker("o1");
    let work = json!({ "from": "o1", "job": "j1", "text": "Sửa API", "done": "chạy được",
        "check": check });
    c.queue_work(serde_json::from_value::<Work>(work).unwrap());
    let (_, effects) = c.next_work(1).unwrap();
    let generation = started(&mut c, &effects);
    (c, generation)
}

fn ran(c: &mut Conductor, generation: u64, command: &str) {
    let call = json!({ "type": "assistant", "parent_tool_use_id": null, "message": { "content": [
        { "type": "tool_use", "id": "b1", "name": "Bash", "input": { "command": command } }] } });
    feed(c, generation, &call);
    let back = json!({ "type": "user", "parent_tool_use_id": null, "message": { "content": [
        { "type": "tool_result", "tool_use_id": "b1", "content": "ok" }] } });
    feed(c, generation, &back);
}

/// A project says "cd backend && …" from where it stands; the worker stands in `backend` already.
#[test]
fn a_check_that_goes_into_the_workers_own_folder_is_the_one_run_there() {
    let (mut c, generation) = given("/tmp/giai/backend", "cd backend && node --test");
    ran(&mut c, generation, "node --test");
    say(&mut c, generation, WHOLE);
    let (_, report) = c.finished_work().unwrap();
    assert!(report.unwrap().contains("mã thoát 0"));
}

#[test]
fn a_check_of_another_folder_stays_as_it_is() {
    let (mut c, generation) = given("/tmp/giai/backend", "cd web && node --test");
    ran(&mut c, generation, "node --test");
    say(&mut c, generation, WHOLE);
    say(&mut c, generation, WHOLE);
    assert!(c.finished_work().unwrap().1.is_err());
}

/// With more behind it the code is that of the last command: it is asked to run the check alone.
#[test]
fn a_report_without_the_check_seen_is_sent_back_once() {
    let (mut c, generation) = given("/tmp/giai/backend", "node --test");
    ran(&mut c, generation, "node --test | tail -5; echo $?");
    let back = written(&say(&mut c, generation, WHOLE));
    assert!(back.contains("node --test"), "{back}");
    assert!(c.finished_work().is_none(), "asked to run it first");
    ran(&mut c, generation, "node --test");
    say(&mut c, generation, WHOLE);
    assert!(c.finished_work().unwrap().1.is_ok());
}

#[test]
fn the_goal_is_shown_with_the_plan() {
    let mut c = Conductor::new("p1", "Dự án", "/tmp/x", 0);
    let effects = c.send("Làm đi", None, 1).unwrap();
    let generation = started(&mut c, &effects);
    let block = json!({ "goal": "Lưu đội hình không mất người",
        "parts": [{ "id": "1", "title": "Phần", "after": [] }] });
    say(&mut c, generation, &format!("```plan\n{block}\n```"));
    let plan = c.view().plan.unwrap();
    assert_eq!(plan.goal, "Lưu đội hình không mất người");
    assert_eq!(plan.parts.len(), 1);
}

/// One run of the check that ends with `failed`, or well.
fn checked(c: &mut Conductor, generation: u64, id: &str, printed: &str, failed: bool) {
    let call = json!({ "type": "assistant", "parent_tool_use_id": null, "message": { "content": [
        { "type": "tool_use", "id": id, "name": "Bash", "input": { "command": "node --test" } }] } });
    feed(c, generation, &call);
    let back = json!({ "type": "user", "parent_tool_use_id": null, "message": { "content": [
        { "type": "tool_result", "tool_use_id": id, "is_error": failed, "content": printed }] } });
    feed(c, generation, &back);
}

#[test]
fn every_run_of_the_check_goes_up_as_a_proof() {
    let (mut c, generation) = given("/tmp/giai/backend", "node --test");
    checked(&mut c, generation, "b1", "Exit code 3\n1 hỏng", true);
    ran(&mut c, generation, "ls");
    checked(&mut c, generation, "b2", "12 qua", false);
    say(&mut c, generation, WHOLE);
    let (work, _) = c.finished_work().unwrap();
    let seen: Vec<_> = work.proofs.iter().map(|p| (p.ok, p.exit)).collect();
    assert_eq!(seen, [(false, Some(3)), (true, Some(0))]);
    assert_eq!(work.proofs[1].command.as_deref(), Some("node --test"));
    assert_eq!(work.proofs[1].text.as_deref(), Some("12 qua"));
}

#[test]
fn a_proof_shows_no_secret_the_check_printed() {
    let (mut c, generation) = given("/tmp/giai/backend", "node --test");
    let secret = format!("ghp_{}", "a1B2".repeat(9));
    checked(&mut c, generation, "b1", &format!("token {secret}"), false);
    say(&mut c, generation, WHOLE);
    let (work, _) = c.finished_work().unwrap();
    let text = work.proofs[0].text.clone().unwrap();
    assert!(!text.contains(&secret), "{text}");
}

/// Only a picture that is there, in the worker's own folder, proves anything.
#[test]
fn a_picture_named_in_the_report_is_a_proof_when_it_is_there() {
    let dir = std::env::temp_dir().join(format!("pa-proof-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("build")).unwrap();
    std::fs::write(dir.join("build").join("sau.png"), "x").unwrap();
    std::fs::write(dir.with_extension("png"), "x").unwrap();
    let (mut c, generation) = given(&dir.to_string_lossy(), "");
    let outside = format!("../{}.png", dir.file_name().unwrap().to_string_lossy());
    let report = format!(
        "Đã làm: sửa\nĐã kiểm: `build/sau.png`, build/khong-co.png, {outside}\nCòn lại: không"
    );
    say(&mut c, generation, &report);
    let (work, _) = c.finished_work().unwrap();
    let files: Vec<_> = work.proofs.iter().filter_map(|p| p.file.clone()).collect();
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_file(dir.with_extension("png"));
    assert_eq!(files.len(), 1, "{files:?}");
    assert!(files[0].ends_with("sau.png"), "{files:?}");
}

#[test]
fn a_job_keeps_the_proofs_of_every_attempt() {
    let mut c = Conductor::new("p1", "Dự án", "/tmp/x", 0);
    c.set_parent("o0");
    let effects = c.send("Làm đi", None, 1).unwrap();
    let generation = started(&mut c, &effects);
    say(&mut c, generation, &plan("trang chủ mở được"));
    let job = c.view().jobs[0].id.clone();
    let (mut w, going) = given("/tmp/giai/backend", "node --test");
    checked(&mut w, going, "b1", "12 qua", false);
    say(&mut w, going, WHOLE);
    let (work, _) = w.finished_work().unwrap();
    for _ in 0..30 {
        c.proved(&job, &work.proofs);
    }
    let kept = c.view().jobs[0].proofs.clone();
    assert_eq!((kept.len(), kept[0].exit), (20, Some(0)));
    let wire = serde_json::to_value(&kept[0]).unwrap();
    assert_eq!(wire["ok"], true);
    assert!(
        wire.get("file").is_none(),
        "what is not known is left out: {wire}"
    );
}

/// TC-DONE-01: its work was committed before: a check that passes in a clean folder proves it, and
/// what is left uncommitted does not.
#[test]
fn work_that_was_there_already_is_done_when_its_check_passes() {
    let folder = std::env::temp_dir().join(format!("pa-done-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let git = |args: &[&str]| {
        let mut git = std::process::Command::new("git");
        let who = ["-c", "user.name=t", "-c", "user.email=t@t"];
        let out = git.arg("-C").arg(&folder).args(who).args(args).output();
        assert!(out.unwrap().status.success(), "git {args:?}");
    };
    git(&["init", "-q", "-b", "work"]);
    git(&["commit", "-q", "--allow-empty", "-m", "start"]);
    let report = || {
        let (mut c, generation, _) = worker("Backend", folder.to_str().unwrap(), "xong");
        ran(&mut c, generation, "cargo test -p api");
        say(&mut c, generation, WHOLE);
        c.finished_work().unwrap().1
    };
    let there = report().expect("nothing was left to commit");
    assert!(there.contains("không thấy commit mới"), "{there}");
    std::fs::write(folder.join("left.txt"), "x").unwrap();
    let left = report().expect_err("it did not commit its work");
    assert!(left.contains("chưa commit"), "{left}");
    std::fs::remove_dir_all(&folder).unwrap();
}
