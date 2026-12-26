//! New work while a worker is busy: it may be added to the running work, and an urgent one is
//! taken at once after a safe commit. One heavy build at a time on a computer, and files are
//! compared again before a merge.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use pa_orchestra::conductor::{Conductor, Effect, Work};
use serde_json::{Value, json};

fn feed(c: &mut Conductor, generation: u64, event: &Value) -> Vec<Effect> {
    c.line(generation, event.to_string().as_bytes(), 2)
}

fn written(effects: &[Effect]) -> String {
    let lines = effects.iter().filter_map(|effect| match effect {
        Effect::Write { line, .. } => Some(line.clone()),
        _ => None,
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn work(job: &str, extra: &Value) -> Work {
    let mut work = json!({ "from": "o1", "job": job, "text": format!("việc {job}") });
    for (key, value) in extra.as_object().into_iter().flatten() {
        work[key] = value.clone();
    }
    serde_json::from_value(work).unwrap()
}

fn working(extra: &Value) -> (Conductor, u64) {
    let mut c = Conductor::new("w1", "Backend", "/tmp/x", 0);
    c.make_worker("o1");
    c.queue_work(work("j1", extra));
    let (_, effects) = c.next_work(1).unwrap();
    let generation = effects.iter().find_map(|effect| match effect {
        Effect::Spawn { generation, .. } => Some(*generation),
        _ => None,
    });
    let generation = generation.unwrap();
    let init = json!({ "type": "system", "subtype": "init", "session_id": "s1" });
    feed(&mut c, generation, &init);
    (c, generation)
}

fn end(c: &mut Conductor, generation: u64, words: &str) {
    let said = json!({ "type": "assistant", "parent_tool_use_id": null,
        "message": { "content": [{ "type": "text", "text": words }] } });
    feed(c, generation, &said);
    let result =
        json!({ "type": "result", "subtype": "success", "is_error": false, "result": "ok" });
    feed(c, generation, &result);
}

#[test]
fn added_work_joins_the_running_one_and_both_are_reported() {
    let (mut c, generation) = working(&json!({}));
    let effects = c
        .join_work(work("j2", &json!({ "join": "add" })), 3)
        .unwrap();
    let told = written(&effects);
    assert!(told.contains("việc j2") && told.contains("Thêm"), "{told}");
    assert!(c.holds("o1", "j2"), "not given twice");
    end(&mut c, generation, "xong cả hai");
    let (done, report) = c.finished_work().unwrap();
    let jobs: Vec<String> = done.jobs().map(|one| one.job.clone()).collect();
    assert_eq!(jobs, ["j1", "j2"]);
    assert_eq!(report.unwrap(), "xong cả hai");
}

#[test]
fn an_urgent_one_is_taken_at_once_after_a_safe_commit() {
    let (mut c, _) = working(&json!({}));
    let told = written(
        &c.join_work(work("j2", &json!({ "join": "urgent" })), 3)
            .unwrap(),
    );
    assert!(told.contains("commit") && told.contains("gấp"), "{told}");
}

#[test]
fn in_doubt_it_waits_its_turn() {
    // Another command would prove it: one report cannot answer for both.
    let (mut c, _) = working(&json!({ "check": "cargo test -p a" }));
    let other = work("j2", &json!({ "join": "add", "check": "cargo test -p b" }));
    assert!(c.join_work(other, 3).is_err());
    let plain = work("j3", &json!({}));
    assert!(c.join_work(plain, 3).is_err(), "not said to be added");
}

#[test]
fn added_work_that_is_no_longer_wanted_leaves_the_rest_running() {
    let (mut c, generation) = working(&json!({}));
    c.join_work(work("j2", &json!({ "join": "add" })), 3)
        .unwrap();
    c.take_back(|one| one.job == "j1", 4);
    end(&mut c, generation, "xong");
    let (done, _) = c.finished_work().unwrap();
    assert_eq!(done.jobs().count(), 1);
}

#[test]
fn one_heavy_build_at_a_time_on_this_computer() {
    let (heavy, _) = working(&json!({ "heavy": true }));
    let mut next = Conductor::new("w2", "Web", "/tmp/x", 1);
    next.make_worker("o1");
    next.queue_work(work("j2", &json!({ "heavy": true })));
    let mut light = Conductor::new("w3", "App", "/tmp/x", 2);
    light.make_worker("o1");
    light.queue_work(work("j3", &json!({})));
    let all = [heavy, next, light];
    assert!(pa_orchestra::conductor::heavy_waits(&all, 1));
    assert!(!pa_orchestra::conductor::heavy_waits(&all, 2));
}

#[test]
fn work_that_shapes_an_api_is_done_on_the_bigger_model() {
    let (mut c, generation) = working(&json!({ "deep": true }));
    assert_eq!(c.model(), Some("opus"));
    end(&mut c, generation, "xong");
    c.finished_work().unwrap().1.unwrap();
    c.queue_work(work("j2", &json!({})));
    c.next_work(5).unwrap();
    assert_eq!(c.model(), Some("sonnet"), "back for ordinary work");
}

/// Stopping one of two joined jobs: the worker is told to leave that one out.
#[test]
fn a_joined_job_that_is_stopped_is_taken_out_of_the_running_work() {
    for stopped in ["j1", "j2"] {
        let (mut c, _) = working(&json!({}));
        c.join_work(work("j2", &json!({ "join": "add" })), 3)
            .unwrap();
        let told = written(&c.take_back(|one| one.job != stopped, 4));
        assert!(
            told.contains("dừng") && told.contains(&format!("việc {stopped}")),
            "{stopped}: {told}"
        );
    }
}
