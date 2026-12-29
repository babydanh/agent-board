//! New work while a worker is busy: it may be added to the running work, and an urgent one is
//! taken at once after a safe commit. One heavy build at a time on a computer, and files are
//! compared again before a merge.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use pa_orchestra::conductor::{Conductor, Effect, Work, seat};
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

/// A project that ends a heavy build does not take the next turn from one that waited before it.
#[test]
fn the_heavy_work_that_waited_longest_goes_first() {
    let waiting = |id: &str, since: i64| {
        let mut c = Conductor::new(id, id, "/tmp/x", 0);
        c.make_worker("o1");
        c.queue_work(work(id, &json!({ "heavy": true, "since": since })));
        c
    };
    let all = [waiting("w1", 20), waiting("w2", 10)];
    let anyone = |_: usize| true;
    assert!(pa_orchestra::conductor::heavy_behind(&all, 0, anyone));
    assert!(!pa_orchestra::conductor::heavy_behind(&all, 1, anyone));
    // One that cannot start holds nobody up.
    assert!(!pa_orchestra::conductor::heavy_behind(&all, 0, |at| at != 1));
}

/// Three may work at once: who waited longest gets the place that is free, not who stands first.
#[test]
fn the_free_place_goes_to_who_waited_longest() {
    let waiting = |id: &str, since: i64| {
        let mut c = Conductor::new(id, id, "/tmp/x", 0);
        c.make_worker("o1");
        seat(std::slice::from_mut(&mut c), 0, 0);
        c.queue_work(work(id, &json!({ "since": since })));
        c.next_work(since).unwrap();
        c
    };
    let mut all = [waiting("w1", 20), waiting("w2", 10)];
    let told = seat(&mut all, 1, 30);
    let started: Vec<&str> = told.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(started, ["w2"]);
}

/// The one above says something about work that was given: it is read now, or with the work.
#[test]
fn a_word_about_given_work_reaches_who_has_it() {
    let (mut c, _) = working(&json!({}));
    let told = written(&c.hear("o1", "j1", "commit rồi dừng", 3).unwrap());
    assert!(told.contains("commit rồi dừng"), "{told}");
    c.queue_work(work("j2", &json!({})));
    assert_eq!(
        written(&c.hear("o1", "j2", "nhớ cổng 3000", 4).unwrap()),
        ""
    );
    assert!(c.hear("o1", "j9", "x", 5).is_err(), "it has no such work");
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

/// The app was closed over its work: opened again it goes on by itself, in the same session.
#[test]
fn work_under_way_goes_on_after_the_app_was_closed() {
    let (c, _) = working(&json!({}));
    let mut back = Conductor::restore(c.saved());
    assert!(back.view().error.is_none(), "{:?}", back.view().error);
    assert!(back.finished_work().is_none(), "not reported as failed");
    let told = seat(std::slice::from_mut(&mut back), 1, 8);
    let effects: Vec<Effect> = told.into_iter().flat_map(|(_, effects)| effects).collect();
    assert!(written(&effects).contains("làm tiếp"), "{effects:?}");
}

/// What the program had not taken yet when the app closed is said again.
#[test]
fn words_not_yet_heard_outlive_the_app() {
    let mut c = Conductor::new("o1", "Tổng", "/tmp/x", 0);
    c.send("Quét câu hỏi", None, 1).unwrap();
    let mut back = Conductor::restore(c.saved());
    let told = seat(std::slice::from_mut(&mut back), 1, 8);
    let effects: Vec<Effect> = told.into_iter().flat_map(|(_, effects)| effects).collect();
    assert!(written(&effects).contains("Quét câu hỏi"), "{effects:?}");
}

/// A dev server left running must not keep one of the few places for ever.
#[test]
fn a_command_left_running_does_not_keep_the_place() {
    let (mut c, generation) = working(&json!({}));
    let started = json!({ "type": "system", "subtype": "task_started", "task_id": "b1",
        "tool_use_id": "u", "is_backgrounded": true, "description": "npm run dev" });
    feed(&mut c, generation, &started);
    end(&mut c, generation, "xong");
    c.finished_work().unwrap().1.unwrap();
    let mut other = Conductor::new("w2", "Web", "/tmp/y", 1);
    other.make_worker("o1");
    seat(std::slice::from_mut(&mut other), 0, 3);
    other.send("Làm", None, 3).unwrap();
    let mut all = [c, other];
    let closes = |all: &mut [Conductor], now: i64| {
        let told = seat(all, 1, now);
        let mut effects = told.iter().flat_map(|(_, effects)| effects);
        effects.any(|effect| matches!(effect, Effect::CloseStdin { .. }))
    };
    assert!(!closes(&mut all, 60_000), "it may still need it");
    assert!(closes(&mut all, 11 * 60_000));
}
