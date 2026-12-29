//! The user always reaches a conductor: it needs no place, and no question locks its box.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use pa_orchestra::conductor::{Conductor, Effect, refuse_busy, seat};
use pa_orchestra::wire::ChatBody;
use serde_json::{Value, json};

fn feed(c: &mut Conductor, event: &Value) -> Vec<Effect> {
    c.line(1, event.to_string().as_bytes(), 2)
}

fn worker(id: &str) -> Conductor {
    let mut c = Conductor::new(id, id, "/tmp/x", 0);
    c.make_worker("o1");
    c
}

fn starts(effects: &[Effect]) -> bool {
    matches!(effects.first(), Some(Effect::Spawn { .. }))
}

/// The program asks the user something and waits for the answer.
fn question(c: &mut Conductor) {
    let asked = json!({ "type": "control_request", "request_id": "r1", "request": {
        "subtype": "can_use_tool", "tool_name": "AskUserQuestion", "tool_use_id": "u1",
        "requires_user_interaction": true, "input": { "questions": [{ "question": "Chọn cách nào?", "multiSelect": false,
            "options": [{ "label": "A" }, { "label": "B" }] }] } } });
    feed(c, &asked);
    assert!(c.view().ask.is_some());
}

/// Two workers with a program in the middle of a turn and a third with words to read.
fn full(most: u32) -> Vec<Conductor> {
    let mut all = vec![worker("w1"), worker("w2"), worker("w3")];
    seat(&mut all, most, 0);
    for at in 0..3 {
        all[at].send("Làm đi", None, 1).unwrap();
        seat(&mut all, most, 1);
    }
    all
}

#[test]
fn a_conductor_starts_at_once_while_workers_hold_every_place() {
    let mut all = full(2);
    assert!(all[2].view().queued, "no place for the third worker");
    let mut stand_alone = Conductor::new("o9", "Salesbot", "/tmp/y", 1);
    let mut project = Conductor::new("o1", "Dự án", "/tmp/z", 2);
    project.set_parent("o0");
    let head = Conductor::head("o0", "Tổng", "/tmp/h", 3);
    stand_alone.set_model(None);
    all.extend([stand_alone, project, head]);
    seat(&mut all, 2, 2);
    for at in 3..6 {
        let effects = all[at].send("Tình hình sao rồi?", None, 3).unwrap();
        assert!(starts(&effects), "{}: {effects:?}", all[at].name());
        assert!(!all[at].view().queued);
        seat(&mut all, 2, 3);
    }
    assert!(all[2].view().queued, "they took no worker's place either");
}

#[test]
fn a_worker_that_waits_for_the_user_holds_no_place() {
    let mut all = full(2);
    question(&mut all[0]);
    let told = seat(&mut all, 2, 4);
    assert_eq!(told.first().map(|(id, _)| id.as_str()), Some("w3"));
    assert!(starts(&told[0].1));
    // Answered, it goes on though the places are taken again.
    let ask = all[0].view().ask.unwrap();
    let effects = all[0].answer(&ask.id, &["A".to_owned()]).unwrap();
    assert!(matches!(effects.first(), Some(Effect::Write { .. })));
}

#[test]
fn an_idle_conductor_is_not_put_to_sleep_for_a_worker() {
    let mut all = full(2);
    let mut project = Conductor::new("o1", "Dự án", "/tmp/z", 2);
    project.send("Chào", None, 1).unwrap();
    feed(
        &mut project,
        &json!({ "type": "system", "subtype": "init", "session_id": "s" }),
    );
    feed(
        &mut project,
        &json!({ "type": "result", "is_error": false, "result": "" }),
    );
    all.insert(0, project);
    assert_eq!(seat(&mut all, 2, 60_000), [], "that would free no place");
}

/// After a restart its words start it at once too, unless its session was opened elsewhere.
#[test]
fn a_taken_session_is_checked_before_a_kept_message_starts_it() {
    let mut c = Conductor::new("o1", "Cú", "/tmp/x", 0);
    c.adopt("s-1");
    c.send("ECHO một", None, 1).unwrap();
    let saved = serde_json::to_string(&c.saved()).unwrap();
    let mut back = [Conductor::restore(serde_json::from_str(&saved).unwrap())];
    assert!(refuse_busy(
        &mut back,
        0,
        |_, _| Err("đang chạy".to_owned())
    ));
    assert_eq!(back[0].view().error.as_deref(), Some("đang chạy"));
    assert_eq!(seat(&mut back, 0, 2), [], "nothing starts");
    let mut back = [Conductor::restore(serde_json::from_str(&saved).unwrap())];
    assert!(!refuse_busy(&mut back, 0, |_, _| Ok(())));
    assert!(starts(&seat(&mut back, 0, 2)[0].1));
}

#[test]
fn words_with_a_question_open_are_taken_and_the_question_stays() {
    let mut c = Conductor::new("o1", "Cú", "/tmp/x", 0);
    c.send("Bắt đầu", None, 1).unwrap();
    question(&mut c);
    let effects = c.send("Khoan, làm cách rẻ hơn nhé", None, 3).unwrap();
    let written = |effect: &Effect| match effect {
        Effect::Write { line, .. } => line.contains("cách rẻ hơn"),
        _ => false,
    };
    assert!(effects.iter().any(written), "{effects:?}");
    let view = c.view();
    assert_eq!(view.ask.unwrap().text, "Chọn cách nào?");
    let ChatBody::User { text } = &view.chat.last().unwrap().body else {
        panic!("{:?}", view.chat)
    };
    assert_eq!(text, "Khoan, làm cách rẻ hơn nhé");
}
