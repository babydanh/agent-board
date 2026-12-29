//! A question that waits for the user outlives the app, and is answered once.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use pa_orchestra::conductor::{Conductor, Effect};
use pa_orchestra::wire::OrchestraState;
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

/// A conductor that waits on one question.
fn asking(text: &str) -> (Conductor, u64) {
    let mut c = Conductor::new("o1", "Web", "/tmp/x", 0);
    let effects = c.send("Làm", None, 1).unwrap();
    let generation = effects.iter().find_map(|effect| match effect {
        Effect::Spawn { generation, .. } => Some(*generation),
        _ => None,
    });
    let generation = generation.unwrap();
    let init = json!({ "type": "system", "subtype": "init", "session_id": "s1" });
    feed(&mut c, generation, &init);
    let ask = json!({ "type": "control_request", "request_id": "r1", "request": {
        "subtype": "can_use_tool", "tool_name": "AskUserQuestion", "tool_use_id": "u1",
        "requires_user_interaction": true,
        "input": { "questions": [{ "question": text,
            "options": [{ "label": "A (đề xuất)" }, { "label": "B" }] }] } } });
    feed(&mut c, generation, &ask);
    (c, generation)
}

#[test]
fn a_question_outlives_the_app_and_its_answer_is_sent_once() {
    let (mut c, _) = asking("Dùng tên nào?");
    let before = c.view().ask.unwrap();
    // Closed, or killed: the same is saved.
    let killed = c.saved();
    c.hold_questions();
    for saved in [killed, c.saved()] {
        let mut again = Conductor::restore(saved);
        let view = again.view();
        assert_eq!(view.ask.as_ref(), Some(&before));
        assert_eq!(view.state, OrchestraState::Asking);
        let effects = again.answer(&before.id, &["B".to_owned()]).unwrap();
        let told = written(&effects);
        assert!(
            told.contains("Dùng tên nào?") && told.contains('B'),
            "{told}"
        );
        assert!(again.answer(&before.id, &["B".to_owned()]).is_err());
        assert!(Conductor::restore(again.saved()).view().ask.is_none());
    }
}

#[test]
fn what_the_user_stops_asks_nothing_later() {
    let (mut c, _) = asking("Dùng tên nào?");
    c.stop(3);
    c.hold_questions();
    assert!(Conductor::restore(c.saved()).view().ask.is_none());
}

#[test]
fn a_plain_choice_is_marked_and_the_mark_is_not_shown() {
    let (plain, _) = asking("[chọn] Dùng tên nào?");
    let ask = plain.view().ask.unwrap();
    assert!(ask.plain);
    assert_eq!(ask.text, "Dùng tên nào?");
    let (other, _) = asking("Dùng tên nào?");
    assert!(!other.view().ask.unwrap().plain);
}

#[test]
fn a_question_may_be_answered_in_the_users_own_words() {
    let (mut c, _) = asking("Dùng tên nào?");
    let id = c.view().ask.unwrap().id;
    let two = ["B".to_owned(), "C".to_owned()];
    assert!(c.answer(&id, &two).is_err(), "one choice only");
    assert!(c.answer(&id, &[String::new()]).is_err());
    let told = written(&c.answer(&id, &["tên cũ".to_owned()]).unwrap());
    assert!(told.contains("tên cũ"), "{told}");
}

/// Some programs never say that they took a message in: a turn that is over says it for them.
#[test]
fn what_a_program_at_rest_was_told_is_not_told_again_by_the_next_app() {
    let mut c = Conductor::new("o1", "Web", "/tmp/x", 0);
    let effects = c.send("Một", None, 1).unwrap();
    let Some(Effect::Spawn { generation, .. }) = effects.first() else {
        panic!("{effects:?}")
    };
    let generation = *generation;
    let init = json!({ "type": "system", "subtype": "init", "session_id": "s1" });
    let over = json!({ "type": "result", "subtype": "success", "is_error": false, "result": "" });
    feed(&mut c, generation, &init);
    feed(&mut c, generation, &over);
    c.send("Đẩy lên đi", None, 3).unwrap();
    let kept = |c: &Conductor| serde_json::to_value(c.saved()).unwrap()["waiting"].to_string();
    assert!(kept(&c).contains("Đẩy lên đi"), "not heard yet");
    feed(&mut c, generation, &over);
    c.tick(60_000, 3_600_000);
    c.hold_questions();
    assert!(!kept(&c).contains("Đẩy lên đi"), "{}", kept(&c));
}
