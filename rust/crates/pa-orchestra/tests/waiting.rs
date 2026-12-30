//! No part that was given sits unseen: who waited longest goes first, a part without a program is
//! not said to run, and each that waits says for what.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use pa_orchestra::conductor::{
    Conductor, Effect, Work, folder_owed, heavy_behind, heavy_waits, mark_begun, overtaken, seat,
    seat_held, share_waits, tell_silent,
};
use pa_orchestra::wire::JobState;
use serde_json::{Value, json};

const MINUTE: i64 = 60_000;

fn feed(c: &mut Conductor, generation: u64, event: &Value, now: i64) -> Vec<Effect> {
    c.line(generation, event.to_string().as_bytes(), now)
}

fn started(effects: &[Effect]) -> Option<u64> {
    effects.iter().find_map(|effect| match effect {
        Effect::Spawn { generation, .. } => Some(*generation),
        _ => None,
    })
}

fn written(effects: &[Effect]) -> String {
    let lines = effects.iter().filter_map(|effect| match effect {
        Effect::Write { line, .. } => Some(line.clone()),
        _ => None,
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn say(text: &str) -> Value {
    json!({ "type": "assistant", "parent_tool_use_id": null,
        "message": { "content": [{ "type": "text", "text": text }] } })
}

fn result() -> Value {
    json!({ "type": "result", "subtype": "success", "is_error": false, "result": "ok" })
}

fn work(job: &str, extra: &Value) -> Work {
    let mut work = json!({ "from": "o1", "job": job, "text": format!("việc {job}") });
    for (key, value) in extra.as_object().into_iter().flatten() {
        work[key] = value.clone();
    }
    serde_json::from_value(work).unwrap()
}

/// A worker with this work in its box, in a folder of its own.
fn given(id: &str, extra: &Value) -> Conductor {
    let mut c = Conductor::new(id, id, &format!("/tmp/{id}"), 0);
    c.make_worker("o1");
    c.queue_work(work(id, extra));
    c
}

/// The same with a program that works on it.
fn at_work(id: &str, extra: &Value) -> Conductor {
    let mut c = given(id, extra);
    let (_, effects) = c.next_work(1).unwrap();
    assert!(started(&effects).is_some());
    c
}

/// The same with no place for its program yet.
fn without_a_place(id: &str, extra: &Value) -> Conductor {
    let mut c = given(id, extra);
    seat(std::slice::from_mut(&mut c), 0, 0);
    let (_, effects) = c.next_work(1).unwrap();
    assert_eq!(effects, []);
    c
}

fn job(id: &str, title: &str, to: &str, state: &str) -> Value {
    json!({ "id": id, "title": title, "after": [], "state": state, "tail": [], "to": to })
}

/// A project whose jobs were given to those below it.
fn gave(jobs: &Value) -> Conductor {
    let mut saved =
        serde_json::to_value(Conductor::new("o1", "Web", "/tmp/o1", 0).saved()).unwrap();
    saved["jobs"] = jobs.clone();
    let mut c = Conductor::restore(serde_json::from_value(saved).unwrap());
    c.set_parent("o0");
    c
}

fn why(one: &Conductor) -> Vec<Option<String>> {
    one.view().jobs.into_iter().map(|job| job.waits).collect()
}

fn seated(all: &mut [Conductor], most: u32) -> Vec<String> {
    let told = seat(all, most, 1_000);
    let new = told.into_iter().filter(|(_, e)| started(e).is_some());
    new.map(|(id, _)| id).collect()
}

/// TC-WAIT-01
#[test]
fn heavy_work_without_a_program_does_not_hold_the_heavy_turn() {
    let heavy = json!({ "heavy": true, "since": 10 });
    let all = [
        without_a_place("w1", &heavy),
        given("w2", &json!({ "heavy": true, "since": 5 })),
    ];
    assert!(!heavy_waits(&all, 1));
    let mut all = [
        gave(&json!([
            job("w1", "Test nặng", "w1", "wait"),
            job("w2", "Build", "w2", "wait")
        ])),
        without_a_place("w1", &heavy),
        given("w2", &json!({ "heavy": true, "since": 5 })),
    ];
    share_waits(&mut all);
    let why = why(&all[0]);
    assert!(why[0].as_deref().unwrap().starts_with("chờ chỗ"), "{why:?}");
    assert!(
        !format!("{why:?}").contains("đang chạy việc nặng"),
        "{why:?}"
    );
}

/// TC-WAIT-02: both waited for a place: the second one gets none while the first one builds, and
/// what is light passes it.
#[test]
fn a_place_is_not_given_to_a_second_heavy_build() {
    let mut all = [
        at_work("w1", &json!({ "heavy": true, "since": 1 })),
        without_a_place("w2", &json!({ "heavy": true, "since": 5 })),
        without_a_place("w3", &json!({ "since": 20 })),
    ];
    assert_eq!(seated(&mut all, 3), ["w3"]);
    // Not even by a word said to it meanwhile.
    assert_eq!(
        started(&all[1].hear("o1", "w2", "nhanh nhé", 30).unwrap()),
        None
    );
    all[0] = given("w1", &json!({}));
    assert_eq!(seated(&mut all, 3), ["w2"]);
}

/// TC-WAIT-03: the head calls a part of a project heavy: its workers do the heavy work, and would
/// wait for the project while that waits for them.
#[test]
fn a_project_with_heavy_work_does_not_keep_its_own_workers_waiting() {
    let mut project = Conductor::new("o1", "Web", "/tmp/o1", 0);
    project.set_parent("o0");
    project.queue_work(work("j1", &json!({ "heavy": true })));
    project.next_work(1).unwrap();
    let mut waiting = Conductor::new("o2", "App", "/tmp/o2", 0);
    waiting.set_parent("o0");
    waiting.queue_work(work("j2", &json!({ "heavy": true })));
    let all = [
        project,
        given("w1", &json!({ "heavy": true })),
        waiting,
        at_work("w2", &json!({ "heavy": true })),
    ];
    assert!(!heavy_waits(&all[..3], 1));
    assert!(!heavy_waits(&all, 2), "it only hands the work on");
}

/// TC-WAIT-04: it would only wait for a place behind the other, and hold up its own light work.
#[test]
fn heavy_work_stays_in_the_box_behind_heavy_work_that_waits_for_a_place() {
    let first = without_a_place("w1", &json!({ "heavy": true, "since": 10 }));
    let all = [given("w2", &json!({ "heavy": true, "since": 20 })), first];
    assert!(heavy_behind(&all, 0, |_| true));
}

/// TC-WAIT-05: light work passes heavy work, but not for ever.
#[test]
fn heavy_work_that_lost_its_turn_once_is_not_passed_again() {
    let waiting = given("w1", &json!({ "heavy": true, "since": 10 }));
    let all = [
        waiting,
        at_work("w2", &json!({ "heavy": true, "since": 5 })),
    ];
    assert!(!overtaken(&all, 0), "the other one came first");
    let waiting = given("w1", &json!({ "heavy": true, "since": 10 }));
    let all = [
        waiting,
        at_work("w2", &json!({ "heavy": true, "since": 20 })),
    ];
    assert!(overtaken(&all, 0));
    // Saved before there was a time: nobody is said to have come later.
    let waiting = given("w1", &json!({ "heavy": true }));
    let all = [waiting, at_work("w2", &json!({ "heavy": true }))];
    assert!(!overtaken(&all, 0));
}

/// TC-WAIT-06
#[test]
fn every_part_that_waits_says_for_what() {
    let mut asking = at_work("w1", &json!({ "heavy": true, "since": 1 }));
    let ask = json!({ "type": "control_request", "request_id": "r1", "request": {
        "subtype": "can_use_tool", "tool_name": "Bash", "tool_use_id": "u1",
        "input": { "command": "git push" } } });
    feed(&mut asking, 1, &ask, 2);
    let mut elsewhere = serde_json::to_value(given("w3", &json!({})).saved()).unwrap();
    elsewhere["elsewhere"] = json!({ "machine": "danh3", "files": [] });
    let mut talking = given("w4", &json!({}));
    talking.send("Chào", None, 1).unwrap();
    let mut two = without_a_place("w5", &json!({}));
    two.queue_work(work("j6", &json!({})));
    let mut lined = given("w7", &json!({ "heavy": true, "since": 9 }));
    lined.queue_work(work("j8", &json!({})));
    let mut jobs = json!([
        job("w1", "Cả test", "w1", "run"),
        job("w2", "Build", "w2", "wait"),
        job("w3", "Máy", "w3", "wait"),
        job("w4", "Chữ", "w4", "wait"),
        job("w5", "Chỗ", "w5", "wait"),
        job("j6", "Sau chỗ", "w5", "wait"),
        job("w7", "Nặng sau", "w7", "wait"),
        job("j8", "Nhẹ sau", "w7", "wait"),
        job("j9", "Gộp", "w1", "wait"),
        job("j10", "Cloud", "w1", "wait"),
    ]);
    jobs[8]["after"] = json!(["w1"]);
    jobs[9].as_object_mut().unwrap().remove("to");
    jobs[9]["machine"] = json!("danh4");
    let mut all = [
        gave(&jobs),
        asking,
        given("w2", &json!({ "heavy": true, "since": 5 })),
        Conductor::restore(serde_json::from_value(elsewhere).unwrap()),
        talking,
        two,
        lined,
    ];
    share_waits(&mut all);
    let why: Vec<String> = why(&all[0])
        .into_iter()
        .map(Option::unwrap_or_default)
        .collect();
    assert_eq!(
        why,
        [
            "",
            "",
            "w3 còn phần ở máy danh3",
            "w4 đang bận việc khác",
            "chờ chỗ: máy đang đầy, vừa bật một thợ khác, hoặc đã đủ số thợ bạn đặt",
            "w5 còn «Chỗ» đang chờ chỗ",
            "chờ lượt việc nặng, sau «Build» của Web",
            "sau «Nặng sau» của w7",
            "sau «Cả test»",
            "chờ chỗ ở danh4",
        ]
    );
    // The heavy one is over: the next in line is named.
    all[1] = given("w9", &json!({}));
    share_waits(&mut all);
    let why = self::why(&all[0]);
    assert_eq!(
        why[6].as_deref(),
        Some("chờ lượt việc nặng, sau «Build» của Web")
    );
}

/// TC-WAIT-07
#[test]
fn a_plan_nobody_pressed_says_so() {
    let mut project = Conductor::new("o1", "Web", "/tmp/o1", 0);
    project.set_parent("o0");
    let g = started(&project.send("Làm", None, 1).unwrap()).unwrap();
    feed(&mut project, g, &say(&plan("Sửa nút", "Sửa nút Lưu")), 2);
    let mut all = [project];
    share_waits(&mut all);
    assert_eq!(why(&all[0]), [Some("chờ người dùng bấm Chạy".to_owned())]);
}

fn plan(title: &str, task: &str) -> String {
    let part = json!([{ "id": "1", "title": title, "after": [], "to": "App", "task": task,
        "done": "chạy được", "check": "không" }]);
    format!("```plan\n{part}\n```")
}

/// TC-WAIT-08: saved by an earlier version, or opened again with more at work than there are places.
#[test]
fn a_part_is_not_said_to_run_while_its_worker_has_no_program() {
    let jobs = json!([job("w1", "Một", "w1", "run"), job("w2", "Hai", "w2", "run")]);
    let mut all = [
        gave(&jobs),
        without_a_place("w1", &json!({ "since": 20 })),
        without_a_place("w2", &json!({ "since": 10 })),
    ];
    assert_eq!(seated(&mut all, 1), ["w2"]);
    assert!(mark_begun(&mut all, 5));
    let states: Vec<JobState> = all[0].view().jobs.iter().map(|job| job.state).collect();
    assert_eq!(states, [JobState::Wait, JobState::Run]);
    assert!(why(&all[0])[0].as_deref().unwrap().starts_with("chờ chỗ"));
    assert!(!mark_begun(&mut all, 6), "nothing new");
}

/// TC-WAIT-09: the app closed while a part waited for a place: it waits on, with its words and its turn.
#[test]
fn a_part_that_waits_for_a_place_outlives_the_app() {
    // As saved before there was a time: it waited longest.
    let old = without_a_place("w2", &json!({}));
    let late = without_a_place("w1", &json!({ "since": 20 }));
    let mut all = [late, old].map(|c| {
        let saved = serde_json::to_string(&c.saved()).unwrap();
        Conductor::restore(serde_json::from_str(&saved).unwrap())
    });
    let told = seat(&mut all, 1, 30);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].0, "w2");
    assert_eq!(written(&told[0].1).matches("việc w2").count(), 1);
}

/// TC-WAIT-10: its place was wanted by one that waited longer.
#[test]
fn a_program_that_ends_does_not_start_again_before_who_waited_longer() {
    let mut all = [
        at_work("w1", &json!({ "since": 30 })),
        without_a_place("w2", &json!({ "since": 10 })),
    ];
    feed(&mut all[0], 1, &result(), 2);
    seat(&mut all, 1, 3);
    // Closing: what is said to it now is for its next program.
    all[0].send("Thêm", None, 4).unwrap();
    assert_eq!(started(&all[0].exited(1, "", 5)), None);
    assert_eq!(seated(&mut all, 1), ["w2"]);
}

/// TC-WAIT-16: its program was leaving when the heavy work came, and other heavy work began meanwhile.
#[test]
fn a_program_that_ends_does_not_start_a_second_heavy_build() {
    let mut first = at_work("w1", &json!({ "since": 1 }));
    feed(&mut first, 1, &say("Xong"), 2);
    feed(&mut first, 1, &result(), 3);
    assert!(first.finished_work().is_some());
    let mut all = [
        first,
        without_a_place("w2", &json!({ "heavy": true, "since": 60 })),
    ];
    // Its idle program leaves to make room.
    assert_eq!(seated(&mut all, 1), [""; 0]);
    all[0].queue_work(work("j9", &json!({ "heavy": true, "since": 50 })));
    all[0].next_work(4).unwrap();
    assert_eq!(seated(&mut all, 2), ["w2"]);
    assert_eq!(started(&all[0].exited(1, "", 5)), None);
}

/// TC-WAIT-11: opened again, but Claude Code no longer has the session.
#[test]
fn a_new_session_is_told_the_work_the_old_one_had() {
    let mut c = at_work("w1", &json!({ "since": 1 }));
    let init = json!({ "type": "system", "subtype": "init", "session_id": "s1" });
    feed(&mut c, 1, &init, 2);
    let mut back = Conductor::restore(c.saved());
    let told = seat(std::slice::from_mut(&mut back), 1, 8);
    assert!(
        !written(&told[0].1).contains("việc w1"),
        "its session has it"
    );
    let gone = json!({ "type": "result", "subtype": "error", "is_error": true,
        "startup_failure_reason": "resume_target_not_found" });
    feed(&mut back, 1, &gone, 9);
    let effects = back.exited(1, "", 10);
    assert_eq!(
        written(&effects).matches("việc w1").count(),
        1,
        "{effects:?}"
    );
}

/// TC-TWICE-01
#[test]
fn a_conductor_hears_that_a_part_it_plans_is_open_already() {
    let open = json!([job("j900", "Sửa nút", "w1", "wait")]);
    for (title, task, same) in [
        ("sửa  nút", "Lời khác", true),
        ("Tên khác", "Sửa nút", true),
        ("Sửa nút Lưu", "Sửa nút Lưu", false),
    ] {
        let mut project = gave(&open);
        let g = started(&project.send("Làm", None, 1).unwrap()).unwrap();
        feed(&mut project, g, &say(&plan(title, task)), 2);
        let planned = project.view().plan.expect("it is not refused").parts[0]
            .job_id
            .clone();
        let told = written(&feed(&mut project, g, &result(), 3));
        assert_eq!(
            told.contains("j900") && told.contains(&planned),
            same,
            "{told}"
        );
        // Planned again all the same: that was said.
        if same {
            feed(&mut project, g, &say(&plan(title, task)), 4);
            assert_eq!(written(&feed(&mut project, g, &result(), 5)), "");
        }
    }
}

/// The clock as the app looks at it, from one minute to another: when somebody was told.
fn looked(all: &mut [Conductor], from: i64, to: i64) -> Vec<i64> {
    (from..=to)
        .filter(|minute| tell_silent(all, minute * MINUTE))
        .collect()
}

/// TC-SILENT-01
#[test]
fn the_conductor_is_told_once_of_a_worker_that_shows_no_life() {
    let mut all = [
        gave(&json!([job("w1", "Sửa nút", "w1", "run")])),
        at_work("w1", &json!({})),
    ];
    assert_eq!(looked(&mut all, 1, 10), [0; 0]);
    feed(&mut all[1], 1, &say("Đang đọc"), 10 * MINUTE);
    assert_eq!(looked(&mut all, 11, 90), [30], "once, twenty minutes on");
    let told = written(&all[0].tick(91 * MINUTE, MINUTE));
    assert!(told.contains("Sửa nút") && told.contains("w1"), "{told}");
}

/// TC-SILENT-04: the computer slept: nobody was silent, nobody ran.
#[test]
fn a_computer_that_slept_is_no_silence() {
    let mut all = [
        gave(&json!([job("w1", "Sửa nút", "w1", "run")])),
        at_work("w1", &json!({})),
    ];
    assert_eq!(looked(&mut all, 1, 5), [0; 0]);
    assert_eq!(looked(&mut all, 60, 90), [80]);
}

/// TC-SILENT-02
#[test]
fn a_long_command_or_an_open_question_is_no_silence() {
    let bash = |tool: &str| {
        json!({ "type": "assistant", "parent_tool_use_id": null, "message": { "content": [
        { "type": "tool_use", "id": "u1", "name": tool, "input": { "command": "cargo test" } }] } })
    };
    let ask = json!({ "type": "control_request", "request_id": "r1", "request": {
        "subtype": "can_use_tool", "tool_name": "Bash", "tool_use_id": "u1",
        "input": { "command": "git push" } } });
    let behind = json!({ "type": "system", "subtype": "task_started", "task_id": "b1",
        "tool_use_id": "u", "is_backgrounded": true, "description": "cargo test" });
    for life in [bash("Bash"), bash("PowerShell"), ask, behind] {
        let mut all = [
            gave(&json!([job("w1", "Sửa nút", "w1", "run")])),
            at_work("w1", &json!({})),
        ];
        feed(&mut all[1], 1, &life, MINUTE);
        assert_eq!(looked(&mut all, 2, 90), [0; 0], "{life}");
    }
    // The command came back: from then on it counts.
    let mut all = [
        gave(&json!([job("w1", "Sửa nút", "w1", "run")])),
        at_work("w1", &json!({})),
    ];
    feed(&mut all[1], 1, &bash("Bash"), MINUTE);
    let back = json!({ "type": "user", "parent_tool_use_id": null, "message": { "content": [
        { "type": "tool_result", "tool_use_id": "u1", "content": "ok" }] } });
    assert_eq!(looked(&mut all, 2, 60), [0; 0]);
    feed(&mut all[1], 1, &back, 60 * MINUTE);
    assert_eq!(looked(&mut all, 61, 90), [80]);
}

/// TC-SILENT-03: one that waits for a place is not silent, it has no program.
#[test]
fn a_worker_without_a_program_is_not_called_silent() {
    let mut all = [
        gave(&json!([job("w1", "Sửa nút", "w1", "wait")])),
        without_a_place("w1", &json!({})),
    ];
    assert_eq!(looked(&mut all, 1, 90), [0; 0]);
}

/// TC-AWAKE-01: the computer must not go to sleep in the middle of the work of a worker.
#[test]
fn a_worker_at_work_keeps_the_computer_awake() {
    assert!(at_work("w1", &json!({})).working_at_home());
    assert!(!without_a_place("w1", &json!({})).working_at_home());
}

/// TC-TWICE-02: a later plan is about another open part.
#[test]
fn each_open_part_that_is_planned_again_is_named_once() {
    let mut project = gave(&json!([
        job("j900", "Sửa nút", "w1", "wait"),
        job("j901", "Sửa chữ", "w1", "wait"),
    ]));
    let g = started(&project.send("Làm", None, 1).unwrap()).unwrap();
    for (title, open) in [("Sửa nút", "j900"), ("Sửa chữ", "j901")] {
        feed(&mut project, g, &say(&plan(title, "Lời khác")), 2);
        let told = written(&feed(&mut project, g, &result(), 3));
        assert!(told.contains(open), "{open}: {told}");
    }
}

/// TC-WAIT-17: closed in the middle of a turn as the app closes, not as a crash.
#[test]
fn work_gone_on_with_after_the_app_was_closed_is_reported_as_done() {
    let mut c = at_work("w1", &json!({}));
    let init = json!({ "type": "system", "subtype": "init", "session_id": "s1" });
    feed(&mut c, 1, &init, 2);
    c.halt(3);
    // By way of the file, as the app does.
    let saved = serde_json::to_string(&c.saved()).unwrap();
    let mut back = Conductor::restore(serde_json::from_str(&saved).unwrap());
    assert_eq!(seat(std::slice::from_mut(&mut back), 1, 4).len(), 1);
    feed(&mut back, 1, &say("Đã sửa"), 5);
    feed(&mut back, 1, &result(), 6);
    let (_, report) = back.finished_work().unwrap();
    assert!(
        report.as_ref().is_ok_and(|r| r.contains("Đã sửa")),
        "{report:?}"
    );
}

/// TC-WAIT-18
#[test]
fn heavy_work_does_not_join_light_work_past_the_heavy_turn() {
    let heavy = work("j2", &json!({ "heavy": true, "join": "add" }));
    assert!(
        at_work("w1", &json!({}))
            .join_work(heavy.clone(), 2)
            .is_err()
    );
    let mut building = at_work("w1", &json!({ "heavy": true }));
    assert!(building.join_work(heavy, 2).is_ok(), "it has the turn");
}

/// TC-WAIT-19: it needs the heavy turn and the folder: light work of others must not take the folder
/// each time the turn comes.
#[test]
fn a_folder_is_left_to_heavy_work_that_lost_its_turn() {
    let here = |id: &str, extra: &Value| {
        let mut c = Conductor::new(id, id, "/tmp/one", 0);
        c.make_worker("o1");
        c.queue_work(work(id, extra));
        c
    };
    let heavy = json!({ "heavy": true, "since": 10 });
    let jobs = json!([
        job("w1", "Build", "w1", "wait"),
        job("w2", "Chữ", "w2", "wait")
    ]);
    let later = at_work("w3", &json!({ "heavy": true, "since": 20 }));
    let light = here("w2", &json!({ "since": 30 }));
    let mut all = [gave(&jobs), here("w1", &heavy), light, later];
    assert_eq!(folder_owed(&all, 2), Some(1));
    assert_eq!(folder_owed(&all, 1), None);
    share_waits(&mut all);
    assert_eq!(
        why(&all[0])[1].as_deref(),
        Some("nhường thư mục chung cho w1")
    );
    // The one that runs came first: nobody lost a turn.
    all[3] = at_work("w3", &json!({ "heavy": true, "since": 5 }));
    assert_eq!(folder_owed(&all, 2), None);
}

/// TC-WAIT-20: a project needs no place: spoken to while its program leaves, it still has its work.
#[test]
fn a_project_is_never_said_to_wait_for_a_place() {
    let mut head = Conductor::new("o0", "Tổng", "/tmp/o0", 0);
    let mut saved = serde_json::to_value(head.saved()).unwrap();
    saved["jobs"] = json!([job("j1", "App", "o1", "run")]);
    head = Conductor::restore(serde_json::from_value(saved).unwrap());
    let mut project = gave(&json!([job("w1", "Sửa", "w1", "run")]));
    let given: Work =
        serde_json::from_value(json!({ "from": "o0", "job": "j1", "text": "Làm" })).unwrap();
    project.queue_work(given);
    let mut saved = serde_json::to_value(project.saved()).unwrap();
    saved["doing"] = saved["inbox"][0].clone();
    saved["inbox"] = json!([]);
    let mut project = Conductor::restore(serde_json::from_value(saved).unwrap());
    let g = started(&project.send("Chào", None, 1).unwrap()).unwrap();
    feed(&mut project, g, &say("Chào"), 2);
    feed(&mut project, g, &result(), 3);
    let closes = project.tick(60 * MINUTE, MINUTE);
    assert!(
        matches!(closes[..], [Effect::CloseStdin { .. }]),
        "{closes:?}"
    );
    project.send("Sao rồi", None, 60 * MINUTE).unwrap();
    let mut all = [head, project];
    mark_begun(&mut all, 60 * MINUTE);
    assert_eq!(all[0].view().jobs[0].state, JobState::Run);
}

/// TC-WAIT-21: a word the user sent just before the app closed is no order to go on.
#[test]
fn work_cut_off_goes_on_first_when_the_user_had_just_written() {
    let mut c = at_work("w1", &json!({}));
    let init = json!({ "type": "system", "subtype": "init", "session_id": "s1" });
    feed(&mut c, 1, &init, 2);
    c.send("Sao rồi?", None, 3).unwrap();
    // As the app does when it closes.
    c.hold_questions();
    c.halt(4);
    let saved = serde_json::to_string(&c.saved()).unwrap();
    let back = Conductor::restore(serde_json::from_str(&saved).unwrap());
    // Closed once more before it got a place: it is told so once.
    let saved = serde_json::to_string(&back.saved()).unwrap();
    let mut back = Conductor::restore(serde_json::from_str(&saved).unwrap());
    let told = written(&seat(std::slice::from_mut(&mut back), 1, 5)[0].1);
    assert_eq!(told.matches("App đã đóng giữa chừng").count(), 1, "{told}");
    assert!(told.find("App đã đóng") < told.find("Sao rồi?"), "{told}");
}

/// TC-WAIT-22: work that no program had yet is given, not gone on with.
#[test]
fn work_that_never_reached_a_program_is_not_said_to_be_cut_off() {
    let c = without_a_place("w1", &json!({}));
    let mut back = Conductor::restore(c.saved());
    let told = written(&seat(std::slice::from_mut(&mut back), 1, 5)[0].1);
    assert!(
        told.contains("việc w1") && !told.contains("App đã đóng"),
        "{told}"
    );
}

/// TC-WAIT-23: what the user stopped is no report, though the app was closed since.
#[test]
fn work_the_user_stopped_stays_stopped_over_a_restart() {
    let mut c = at_work("w1", &json!({}));
    let init = json!({ "type": "system", "subtype": "init", "session_id": "s1" });
    feed(&mut c, 1, &init, 2);
    c.stop(3);
    let saved = serde_json::to_string(&c.saved()).unwrap();
    let mut back = Conductor::restore(serde_json::from_str(&saved).unwrap());
    let told = seat(std::slice::from_mut(&mut back), 1, 4);
    assert!(
        !written(&told.into_iter().flat_map(|(_, e)| e).collect::<Vec<_>>())
            .contains("làm tiếp việc")
    );
    let g = started(&back.send("Chào", None, 5).unwrap()).unwrap_or(1);
    feed(&mut back, g, &say("Dạ"), 6);
    feed(&mut back, g, &result(), 7);
    let (_, report) = back.finished_work().unwrap();
    assert!(report.is_err(), "{report:?}");
}

/// A plan whose one part says which parts it stands in for.
fn instead(title: &str, replaces: &Value) -> String {
    let part = json!([{ "id": "1", "title": title, "after": [], "to": "App", "task": "Lời khác",
        "done": "chạy được", "check": "không", "replaces": replaces }]);
    format!("```plan\n{part}\n```")
}

/// TC-TWICE-04: a part given again under another name takes the place of the old one once it runs.
#[test]
fn a_part_given_again_takes_the_place_of_the_one_it_names() {
    let mut project = gave(&json!([
        job("j900", "Sửa nút", "w1", "wait"),
        job("j901", "Đang chạy", "w2", "run"),
        job("j902", "Gộp", "w3", "wait"),
        job("j903", "Làm lại", "w1", "failed"),
    ]));
    let mut saved = serde_json::to_value(project.saved()).unwrap();
    saved["jobs"][2]["after"] = json!(["j900"]);
    project = Conductor::restore(serde_json::from_value(saved).unwrap());
    project.set_parent("o0");
    let g = started(&project.send("Làm", None, 1).unwrap()).unwrap();
    let words = instead("Làm lại", &json!(["j900", "j901"]));
    feed(&mut project, g, &say(&words), 2);
    let planned = project.view().plan.unwrap();
    let ids = |one: &Conductor| -> Vec<String> {
        one.view().jobs.into_iter().map(|job| job.id).collect()
    };
    assert!(
        ids(&project).contains(&"j900".to_owned()),
        "not before the press"
    );
    project.approve(&planned.plan_id, &[], 3).unwrap();
    let new = planned.parts[0].job_id.clone();
    assert_eq!(
        ids(&project),
        ["j901", "j902", new.as_str()],
        "what runs goes on"
    );
    assert_eq!(project.view().jobs[1].after, [new]);
}

/// TC-WAIT-25: held back while the machine is full: nothing starts, and no program is closed for it.
#[test]
fn no_worker_starts_while_the_machine_is_full() {
    let mut all = [at_work("w1", &json!({})), without_a_place("w2", &json!({}))];
    assert_eq!(seat_held(&mut all, 3, true, 1_000), []);
    feed(&mut all[0], 1, &say("Xong"), 2);
    feed(&mut all[0], 1, &result(), 3);
    all[0].finished_work().unwrap().1.unwrap();
    assert_eq!(seat_held(&mut all, 1, true, 1_000), [], "an idle one stays");
    assert_eq!(seated(&mut all, 3), ["w2"]);
    // None at work: one starts, so that something gets done, and the rest wait.
    let mut all = ["w3", "w4"].map(|id| without_a_place(id, &json!({})));
    assert_eq!(seat_held(&mut all, 3, true, 1_000).len(), 1);
}

/// TC-REUSE-01: without a limit the machine is measured between two starts.
#[test]
fn without_a_limit_a_queue_starts_one_after_the_other() {
    let mut all = ["w1", "w2", "w3"].map(|id| without_a_place(id, &json!({})));
    assert_eq!(seat_held(&mut all, u32::MAX, false, 1_000).len(), 1);
    assert_eq!(seat_held(&mut all, u32::MAX, true, 2_000), [], "full");
    assert_eq!(seat_held(&mut all, u32::MAX, false, 60_000).len(), 1);
    assert_eq!(seat_held(&mut all, u32::MAX, false, 120_000).len(), 1);
}

/// TC-WAIT-26: one that stands still for the user's answer uses no computer; at night it would keep
/// the turn of every project until the morning.
#[test]
fn heavy_work_that_waits_for_the_user_leaves_its_turn_to_others() {
    let mut asking = at_work("w1", &json!({ "heavy": true, "since": 1 }));
    let heavy = json!({ "heavy": true, "since": 5 });
    let others = || [given("w2", &heavy), without_a_place("w3", &heavy)];
    let [boxed, seatless] = others();
    let mut all = vec![asking, boxed, seatless];
    assert!(heavy_waits(&all, 1), "it works");
    assert_eq!(seated(&mut all, 3), [""; 0]);
    let ask = json!({ "type": "control_request", "request_id": "r1", "request": {
        "subtype": "can_use_tool", "tool_name": "Bash", "tool_use_id": "u1",
        "input": { "command": "git push" } } });
    asking = all.remove(0);
    feed(&mut asking, 1, &ask, 2);
    all.insert(0, asking);
    assert!(!heavy_waits(&all, 1));
    assert_eq!(seated(&mut all, 3), ["w3"]);
}
