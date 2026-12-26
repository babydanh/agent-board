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
