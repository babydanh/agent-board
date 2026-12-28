//! The head's Claude Code in a terminal of the app: when it takes the place of the hidden program,
//! what is read of it, and when it leaves.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use pa_orchestra::conductor::{Conductor, Effect};
use pa_orchestra::wire::{ChatBody, OrchestraState};
use serde_json::{Value, json};

const HOUR: i64 = 3_600_000;
const NOTHING: [Effect; 0] = [];

fn feed(c: &mut Conductor, generation: u64, event: &Value) -> Vec<Effect> {
    c.line(generation, event.to_string().as_bytes(), 3)
}

fn init() -> Value {
    json!({ "type": "system", "subtype": "init", "session_id": "s1" })
}

fn over() -> Value {
    json!({ "type": "result", "subtype": "success", "is_error": false, "result": "ok" })
}

fn screen(subtype: &str) -> Value {
    json!({ "type": "screen", "subtype": subtype })
}

/// The head after one turn of its hidden program.
fn rested() -> (Conductor, u64) {
    let mut c = Conductor::head("o1", "Tổng", "C:/work", 0);
    let effects = c.send("Chào", None, 1).unwrap();
    let Effect::Spawn { generation, .. } = effects[0] else {
        panic!("{effects:?}")
    };
    feed(&mut c, generation, &init());
    feed(&mut c, generation, &over());
    (c, generation)
}

fn shown() -> (Conductor, u64) {
    let (mut c, _) = rested();
    let effects = c.show_screen().unwrap();
    let Some(Effect::Screen { generation, .. }) = effects.last() else {
        panic!("{effects:?}")
    };
    let generation = *generation;
    feed(&mut c, generation, &screen("ready"));
    (c, generation)
}

#[test]
fn the_screen_goes_on_with_the_conversation_of_the_program_it_replaces() {
    let (mut c, hidden) = rested();
    let effects = c.show_screen().unwrap();
    assert_eq!(
        effects,
        [
            Effect::Kill { generation: hidden },
            Effect::Screen {
                generation: hidden + 1,
                resume: Some("s1".to_owned())
            },
        ]
    );
    // Not before there is something to see.
    assert!(!c.view().screen);
    feed(&mut c, hidden + 1, &screen("ready"));
    assert!(c.view().screen);
    assert_eq!(c.view().state, OrchestraState::Idle);
}

#[test]
fn a_turn_under_way_ends_before_the_screen_opens() {
    let mut c = Conductor::head("o1", "Tổng", "C:/work", 0);
    let effects = c.send("Chào", None, 1).unwrap();
    let Effect::Spawn { generation, .. } = effects[0] else {
        panic!("{effects:?}")
    };
    feed(&mut c, generation, &init());
    assert_eq!(c.show_screen().unwrap(), NOTHING);
    let effects = feed(&mut c, generation, &over());
    assert!(
        matches!(effects.last(), Some(Effect::Screen { .. })),
        "{effects:?}"
    );
}

#[test]
fn what_the_user_types_there_is_a_turn_of_the_talk() {
    let (mut c, g) = shown();
    feed(&mut c, g, &init());
    feed(
        &mut c,
        g,
        &json!({ "type": "screen", "subtype": "typed", "text": "Sửa giải đấu" }),
    );
    let view = c.view();
    assert_eq!(view.state, OrchestraState::Running);
    let last = view.chat.last().unwrap();
    assert!(
        matches!(&last.body, ChatBody::User { text } if text == "Sửa giải đấu"),
        "{last:?}"
    );
}

#[test]
fn a_plan_said_there_waits_for_the_users_press() {
    let (mut c, g) = shown();
    feed(&mut c, g, &init());
    let plan = json!([{ "id": "a", "title": "Viết README", "after": [], "task": "Viết",
        "done": "có tệp", "check": "không" }]);
    let text = format!("```plan\n{plan}\n```");
    feed(
        &mut c,
        g,
        &json!({ "type": "assistant", "parent_tool_use_id": null,
        "message": { "content": [{ "type": "text", "text": text }] } }),
    );
    feed(&mut c, g, &over());
    assert_eq!(c.view().plan.unwrap().parts.len(), 1);
}

#[test]
fn the_app_writes_into_the_screen_that_stands() {
    let (mut c, g) = shown();
    let effects = c.send("Thêm nữa", None, 5).unwrap();
    assert!(
        matches!(&effects[..], [Effect::Write { generation, .. }] if *generation == g),
        "{effects:?}"
    );
}

#[test]
fn a_hidden_screen_leaves_a_minute_after_its_turn_and_the_talk_stays() {
    let (mut c, g) = shown();
    feed(&mut c, g, &init());
    c.hide_screen(5);
    // It finishes what it does.
    assert_eq!(c.tick(HOUR, 60_000), NOTHING);
    assert_eq!(c.line(g, over().to_string().as_bytes(), HOUR), NOTHING);
    // Still there for who comes back at once.
    assert_eq!(c.tick(HOUR + 50_000, 60_000), NOTHING);
    let effects = c.tick(HOUR + 61_000, 60_000);
    assert_eq!(effects, [Effect::CloseStdin { generation: g }]);
    c.exited(g, "", HOUR + 62_000);
    let view = c.view();
    assert!(
        !view.screen && view.asleep && view.error.is_none(),
        "{view:?}"
    );
    let effects = c.send("Còn nhớ không", None, 7).unwrap();
    assert!(matches!(&effects[0], Effect::Spawn { resume: Some(s), .. } if s == "s1"));
}

#[test]
fn a_screen_nobody_types_in_falls_asleep_but_later_than_a_hidden_program() {
    let (mut c, g) = shown();
    assert_eq!(c.tick(4 + 120_000, 60_000), NOTHING);
    assert_eq!(c.tick(HOUR, 60_000), [Effect::CloseStdin { generation: g }]);
}

#[test]
fn words_not_sent_yet_keep_a_hidden_screen() {
    let (mut c, g) = shown();
    c.hide_screen(5);
    c.line(g, screen("typing").to_string().as_bytes(), 50_000);
    assert_eq!(c.tick(70_000, 60_000), NOTHING);
}

#[test]
fn a_cleared_conversation_is_not_gone_back_to() {
    let (mut c, g) = shown();
    feed(
        &mut c,
        g,
        &json!({ "type": "screen", "subtype": "session", "session_id": "s2" }),
    );
    c.hide_screen(5);
    c.tick(HOUR, 60_000);
    c.exited(g, "", HOUR);
    let effects = c.send("Mới", None, HOUR).unwrap();
    assert!(
        matches!(&effects[0], Effect::Spawn { resume: None, .. }),
        "{effects:?}"
    );
}

#[test]
fn a_screen_that_never_came_up_says_why() {
    let (mut c, _) = rested();
    let effects = c.show_screen().unwrap();
    let Some(Effect::Screen { generation, .. }) = effects.last() else {
        panic!("{effects:?}")
    };
    c.exited(*generation, "không mở được", 5);
    assert!(c.view().error.unwrap().contains("không mở được"));
    // Not again and again.
    assert_eq!(c.tick(HOUR, 60_000), NOTHING);
}

#[test]
fn a_question_on_the_screen_shows_that_it_waits_for_the_user() {
    let (mut c, g) = shown();
    feed(&mut c, g, &init());
    feed(&mut c, g, &screen("asks"));
    c.hide_screen(5);
    assert_eq!(c.view().state, OrchestraState::Asking);
    // It is not taken away while it waits.
    assert_eq!(c.tick(HOUR, 60_000), NOTHING);
    feed(&mut c, g, &screen("answered"));
    assert_eq!(c.view().state, OrchestraState::Running);
}

#[test]
fn who_starts_subagents_of_its_own_has_no_screen() {
    let mut c = Conductor::new("o2", "Dự án", "C:/work", 0);
    assert!(c.show_screen().is_err());
    // Below the head its work goes to workers of the app.
    c.set_parent("o1");
    assert!(matches!(
        c.show_screen().unwrap()[..],
        [Effect::Screen { .. }]
    ));
}

#[test]
fn a_user_who_leaves_claude_code_leaves_no_error() {
    let (mut c, g) = shown();
    assert_eq!(c.exited(g, "", 9), NOTHING);
    let view = c.view();
    assert!(!view.screen && view.error.is_none(), "{view:?}");
}
