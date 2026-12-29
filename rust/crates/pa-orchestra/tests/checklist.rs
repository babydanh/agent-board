//! A worker writes the steps of its work and marks them; the job above shows them. A subagent it
//! starts is a job of its own, and the work is not over before the last one has been heard.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use pa_orchestra::conductor::{Conductor, Effect, Work, share_steps, share_waits};
use pa_orchestra::wire::{ChatBody, JobState};
use serde_json::{Value, json};

fn feed(c: &mut Conductor, generation: u64, event: &Value, now: i64) -> Vec<Effect> {
    c.line(generation, event.to_string().as_bytes(), now)
}

fn say(text: &str) -> Value {
    json!({ "type": "assistant", "parent_tool_use_id": null,
        "message": { "content": [{ "type": "text", "text": text }] } })
}

fn init() -> Value {
    json!({ "type": "system", "subtype": "init", "session_id": "s1" })
}

fn result() -> Value {
    json!({ "type": "result", "subtype": "success", "is_error": false, "result": "ok" })
}

/// A worker on job `j1` of `o1`.
fn working() -> (Conductor, u64) {
    let mut c = Conductor::new("w1", "App", "/tmp/x", 0);
    c.make_worker("o1");
    let work = json!({ "from": "o1", "job": "j1", "text": "Sửa nút" });
    c.queue_work(serde_json::from_value::<Work>(work).unwrap());
    let (_, effects) = c.next_work(1).unwrap();
    let Some(Effect::Spawn { generation, .. }) = effects.first() else {
        panic!("{effects:?}")
    };
    let generation = *generation;
    feed(&mut c, generation, &init(), 2);
    (c, generation)
}

/// The conductor above it, whose job `j1` it does.
fn giver() -> Conductor {
    let c = Conductor::new("o1", "LamThem", "/tmp/x", 0);
    let mut saved = serde_json::to_value(c.saved()).unwrap();
    saved["jobs"] = json!([{ "id": "j1", "title": "Sửa nút", "after": [], "state": "run",
        "tail": [], "to": "w1" }]);
    Conductor::restore(serde_json::from_value(saved).unwrap())
}

fn steps(c: &Conductor) -> Vec<(String, JobState)> {
    let jobs = c.view().jobs;
    let steps = jobs[0].steps.iter();
    steps.map(|one| (one.text.clone(), one.state)).collect()
}

const LIST: &str = "Bắt đầu.\n```steps\n[x] Tái hiện lỗi\n[>] Sửa màn\n[ ] Chạy test\n```";

#[test]
fn the_steps_a_worker_marks_are_on_the_job_above_and_not_in_its_talk() {
    let (mut c, g) = working();
    feed(&mut c, g, &say(LIST), 3);
    let said = c.view().chat.into_iter().last().unwrap().body;
    assert_eq!(
        said,
        ChatBody::Text {
            text: "Bắt đầu.".into()
        }
    );
    let mut all = [giver(), c];
    assert!(share_steps(&mut all));
    let told = |text: &str, state| (text.to_owned(), state);
    assert_eq!(
        steps(&all[0]),
        [
            told("Tái hiện lỗi", JobState::Done),
            told("Sửa màn", JobState::Run),
            told("Chạy test", JobState::Wait)
        ]
    );
    assert!(!share_steps(&mut all), "nothing new");
}

#[test]
fn a_list_alone_is_no_message() {
    let (mut c, g) = working();
    let before = c.view().chat.len();
    feed(&mut c, g, &say("```steps\n[ ] Đọc\n```"), 3);
    assert_eq!(c.view().chat.len(), before);
}

#[test]
fn work_that_ended_well_has_no_step_under_way() {
    let (mut c, g) = working();
    feed(&mut c, g, &say(LIST), 3);
    let mut all = [giver(), c];
    share_steps(&mut all);
    all[0].reported("j1", "App", &Ok("Đã làm".into()), 9);
    let states: Vec<_> = steps(&all[0]).into_iter().map(|(_, state)| state).collect();
    // What it never began is not called done.
    assert_eq!(states, [JobState::Done, JobState::Done, JobState::Wait]);
}

#[test]
fn a_worker_may_start_subagents_and_one_that_checks_may_not() {
    let denied = |name: &str| {
        let mut c = Conductor::new("w1", name, "/tmp/x", 0);
        c.make_worker("o1");
        c.brief().1
    };
    assert_eq!(denied("App"), None);
    assert!(denied("Kiểm thử").unwrap().contains("Agent"));
}

#[test]
fn what_a_subagent_found_is_heard_before_the_work_counts_as_over() {
    let (mut c, g) = working();
    let started = json!({ "type": "system", "subtype": "task_started", "task_id": "t1",
        "tool_use_id": "u1", "description": "Tìm chỗ gọi", "subagent_type": "Explore",
        "is_backgrounded": true });
    feed(&mut c, g, &started, 3);
    feed(&mut c, g, &say("Đang chờ con tìm"), 4);
    feed(&mut c, g, &result(), 5);
    assert!(c.finished_work().is_none(), "its subagent still runs");
    let ended = json!({ "type": "system", "subtype": "task_notification", "task_id": "t1",
        "tool_use_id": "u1", "status": "completed", "summary": "3 chỗ" });
    feed(&mut c, g, &ended, 6);
    assert!(
        c.finished_work().is_none(),
        "it has not read what came back"
    );
    feed(&mut c, g, &init(), 7);
    feed(&mut c, g, &say("Đã làm: sửa 3 chỗ"), 8);
    feed(&mut c, g, &result(), 9);
    let (_, report) = c.finished_work().unwrap();
    assert!(report.unwrap().contains("sửa 3 chỗ"));
}

#[test]
fn a_turn_that_never_comes_after_a_subagent_is_not_waited_for_long() {
    let (mut c, g) = working();
    let started = json!({ "type": "system", "subtype": "task_started", "task_id": "t1",
        "tool_use_id": "u1", "description": "Tìm", "subagent_type": "Explore",
        "is_backgrounded": true });
    feed(&mut c, g, &started, 3);
    feed(&mut c, g, &say("Xong phần tôi"), 4);
    feed(&mut c, g, &result(), 5);
    let ended = json!({ "type": "system", "subtype": "task_notification", "task_id": "t1",
        "tool_use_id": "u1", "status": "completed", "summary": "" });
    feed(&mut c, g, &ended, 6);
    c.tick(20_000, 60_000);
    assert!(c.finished_work().is_some());
}

/// A conductor whose jobs were given to workers below it.
fn gave(id: &str, name: &str, jobs: &Value) -> Conductor {
    let mut saved = serde_json::to_value(Conductor::new(id, name, "/tmp/x", 0).saved()).unwrap();
    saved["jobs"] = jobs.clone();
    Conductor::restore(serde_json::from_value(saved).unwrap())
}

fn worker(id: &str, above: &str, work: &[(&str, bool)]) -> Conductor {
    // In a folder of its own: none waits for that of another.
    let mut c = Conductor::new(id, id, &format!("/tmp/{id}"), 0);
    c.make_worker(above);
    for (job, heavy) in work {
        let work = json!({ "from": above, "job": job, "text": "Làm", "heavy": heavy });
        c.queue_work(serde_json::from_value::<Work>(work).unwrap());
    }
    c
}

#[test]
fn a_part_that_waits_says_for_what() {
    let job = |id: &str, title: &str, to: &str, state: &str| json!({ "id": id, "title": title, "after": [], "state": state, "tail": [], "to": to });
    let shop = gave(
        "o1",
        "Salesbot",
        &json!([job("j1", "Chạy cả test", "Web", "run")]),
    );
    let films = json!([
        job("j1", "Quay phim", "Phim", "wait"),
        job("j2", "Sửa nút", "App", "run"),
        job("j3", "Sửa chữ", "App", "wait"),
    ]);
    let films = gave("o2", "LamThem", &films);
    let mut web = worker("Web", "o1", &[("j1", true)]);
    web.next_work(1).unwrap();
    let mut app = worker("App", "o2", &[("j2", false), ("j3", false)]);
    app.next_work(1).unwrap();
    let mut all = [shop, films, web, worker("Phim", "o2", &[("j1", true)]), app];
    assert!(share_waits(&mut all));
    assert!(!share_waits(&mut all), "nothing new");
    let why = |one: &Conductor| -> Vec<Option<String>> {
        one.view().jobs.into_iter().map(|job| job.waits).collect()
    };
    assert_eq!(why(&all[0]), [None]);
    assert_eq!(
        why(&all[1]),
        [
            Some("máy đang chạy việc nặng «Chạy cả test» của Salesbot".to_owned()),
            None,
            Some("App đang làm «Sửa nút»".to_owned()),
        ]
    );
    // The heavy one is over: it waits for nothing but its turn.
    all[2] = worker("Web", "o1", &[]);
    assert!(share_waits(&mut all));
    assert_eq!(why(&all[1])[0], None);
}
