//! A Claude Code in a terminal of the app: when it takes the place of the hidden program,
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

/// A worker with work from its project under way in a hidden program.
fn at_work(name: &str) -> (Conductor, u64) {
    let mut c = Conductor::new("w1", name, "/tmp/pa-no-repository", 0);
    c.make_worker("o1");
    c.queue_work(
        serde_json::from_value(json!({ "from": "o1", "job": "j1", "text": "Sửa" })).unwrap(),
    );
    let (_, effects) = c.next_work(1).unwrap();
    let Some(Effect::Spawn { generation, .. }) = effects.first() else {
        panic!("{effects:?}")
    };
    let generation = *generation;
    feed(&mut c, generation, &init());
    (c, generation)
}

fn said(text: &str) -> Value {
    json!({ "type": "assistant", "parent_tool_use_id": null,
        "message": { "content": [{ "type": "text", "text": text }] } })
}

/// The number of the terminal among the effects.
fn opened(effects: &[Effect]) -> u64 {
    let screen = |effect: &Effect| match effect {
        Effect::Screen { generation, .. } => Some(*generation),
        _ => None,
    };
    effects.iter().find_map(screen).expect("a screen")
}

#[test]
fn a_worker_at_rest_opens_its_own_cmd() {
    let mut c = Conductor::new("w1", "Web", "C:/work", 0);
    c.make_worker("o1");
    let effects = c.show_screen().unwrap();
    assert!(
        matches!(effects[..], [Effect::Screen { .. }]),
        "{effects:?}"
    );
}

#[test]
fn a_worker_in_a_turn_opens_it_when_the_turn_is_over_and_its_report_goes_up() {
    let (mut c, hidden) = at_work("Web");
    assert_eq!(c.show_screen().unwrap(), NOTHING);
    feed(&mut c, hidden, &said("Đã sửa xong"));
    let effects = feed(&mut c, hidden, &over());
    // One session, one program: the hidden one is told to go first.
    assert_eq!(effects[0], Effect::Kill { generation: hidden });
    opened(&effects);
    let (_, report) = c.finished_work().unwrap();
    assert!(report.unwrap().contains("Đã sửa xong"));
}

#[test]
fn work_done_in_a_workers_cmd_is_reported_like_any_other() {
    let mut c = Conductor::new("w1", "Web", "/tmp/pa-no-repository", 0);
    c.make_worker("o1");
    let g = opened(&c.show_screen().unwrap());
    feed(&mut c, g, &screen("ready"));
    c.queue_work(
        serde_json::from_value(json!({ "from": "o1", "job": "j1", "text": "Sửa" })).unwrap(),
    );
    let (_, effects) = c.next_work(1).unwrap();
    assert!(
        matches!(&effects[..], [Effect::Write { generation, .. }] if *generation == g),
        "{effects:?}"
    );
    feed(&mut c, g, &init());
    feed(&mut c, g, &said("Đã sửa trong cmd"));
    assert!(c.finished_work().is_none(), "its turn goes on");
    feed(&mut c, g, &over());
    assert!(c.finished_work().unwrap().1.unwrap().contains("trong cmd"));
}

/// It waits for the user like an open question does.
#[test]
fn a_cmd_at_rest_takes_no_place_and_needs_none() {
    use pa_orchestra::conductor::seat;
    let (busy, _) = at_work("Backend");
    let mut web = Conductor::new("w2", "Web", "C:/work", 0);
    web.make_worker("o1");
    let mut third = Conductor::new("w3", "App", "C:/work", 0);
    third.make_worker("o1");
    let mut all = vec![busy, web, third];
    seat(&mut all, 1, 2);
    let g = opened(&all[1].show_screen().unwrap());
    feed(&mut all[1], g, &screen("ready"));
    // Two places: the third gets the free one though the screen stands.
    seat(&mut all, 2, 3);
    let effects = all[2].send("Làm", None, 4).unwrap();
    assert!(matches!(effects[0], Effect::Spawn { .. }), "{effects:?}");
    // Words that wait for a place still wait for it.
    let mut fourth = Conductor::new("w4", "Soát", "C:/work", 0);
    fourth.make_worker("o1");
    all.push(fourth);
    seat(&mut all, 2, 5);
    assert_eq!(all[3].send("Làm", None, 6).unwrap(), NOTHING);
    assert_eq!(all[3].show_screen().unwrap(), NOTHING);
    // In a turn it holds one again.
    feed(&mut all[1], g, &init());
    assert_eq!(seat(&mut all, 3, 7), []);
    feed(&mut all[1], g, &over());
    opened(&seat(&mut all, 3, 8)[0].1);
}

/// Typed there it is with the program; what still waits for the prompt is not.
#[test]
fn what_was_typed_into_the_screen_is_not_told_again() {
    let (mut c, g) = shown();
    c.send("Một", None, 5).unwrap();
    c.send("Hai", None, 5).unwrap();
    let kept = |c: &Conductor| serde_json::to_value(c.saved()).unwrap()["waiting"].to_string();
    feed(&mut c, g, &screen("written"));
    assert!(
        !kept(&c).contains("Một") && kept(&c).contains("Hai"),
        "{}",
        kept(&c)
    );
    c.tick(60_000, HOUR);
    assert!(kept(&c).contains("Hai"), "its turn has not come");
}

fn kept(c: &Conductor, field: &str) -> String {
    serde_json::to_value(c.saved()).unwrap()[field].to_string()
}

/// Only the app's own message in the prompt is one that was told, not what the user types there.
#[test]
fn a_turn_of_the_users_own_confirms_nothing_that_still_waits() {
    let (mut c, g) = shown();
    c.send("Một", None, 5).unwrap();
    feed(&mut c, g, &init());
    assert!(kept(&c, "waiting").contains("Một"));
    feed(&mut c, g, &over());
    feed(&mut c, g, &screen("written"));
    assert!(!kept(&c, "waiting").contains("Một"));
    assert_eq!(c.view().state, OrchestraState::Running);
}

/// A message sent in the middle of a turn is not lost with the program the screen replaces.
#[test]
fn a_message_not_heard_yet_holds_the_screen_back_a_moment() {
    let (mut c, g) = rested();
    c.send("Một", None, 2).unwrap();
    feed(&mut c, g, &init());
    c.send("Hai", None, 3).unwrap();
    c.show_screen().unwrap();
    let opens = |effects: &[Effect]| effects.iter().any(|e| matches!(e, Effect::Screen { .. }));
    assert!(!opens(&feed(&mut c, g, &over())));
    assert!(opens(&c.tick(60_000, HOUR)));
}

/// A turn of nothing but a page has a report: the title of the page.
#[test]
fn a_page_alone_is_a_report() {
    let (mut c, g) = at_work("Web");
    let page =
        "```lavish\n{\"file\":\"a.html\",\"title\":\"Hai bản\",\"question\":\"Lấy bản nào?\"}\n```";
    feed(&mut c, g, &said(page));
    feed(&mut c, g, &over());
    let (_, report) = c.finished_work().unwrap();
    assert!(report.unwrap().contains("Hai bản"));
}

fn asks(id: &str) -> Value {
    let question = |text: &str| {
        json!({ "question": text, "header": "Bước", "multiSelect": false,
        "options": [{ "label": "Thử trước", "description": "Chắc hơn" }, { "label": "Gộp ngay" }] })
    };
    json!({ "type": "assistant", "parent_tool_use_id": null, "message": { "content": [{
        "type": "tool_use", "id": id, "name": "AskUserQuestion",
        "input": { "questions": [question("Làm gì tiếp?"), question("Khi nào?")] } }] } })
}

fn on_screen_with_a_question() -> (Conductor, u64) {
    let (mut c, g) = shown();
    feed(&mut c, g, &init());
    feed(&mut c, g, &asks("t1"));
    feed(&mut c, g, &screen("asks"));
    (c, g)
}

/// A question inside a terminal was seen only by who opened that terminal.
#[test]
fn a_question_on_the_screen_is_one_of_the_apps_with_its_choices() {
    let (c, _) = on_screen_with_a_question();
    let ask = c.view().ask.expect("the question");
    assert_eq!(ask.text, "Làm gì tiếp?");
    assert_eq!(ask.options[0].label, "Thử trước");
}

#[test]
fn an_answer_in_the_app_takes_the_place_of_the_question_on_the_screen() {
    let (mut c, g) = on_screen_with_a_question();
    let first = c.view().ask.unwrap().id;
    assert_eq!(
        c.answer(&first, &["Thử trước".to_owned()]).unwrap(),
        NOTHING
    );
    let second = c.view().ask.unwrap();
    assert_eq!(second.text, "Khi nào?");
    let effects = c.answer(&second.id, &["Tối nay".to_owned()]).unwrap();
    let Effect::Write { generation, line } = &effects[0] else {
        panic!("{effects:?}")
    };
    let line: Value = serde_json::from_str(line).unwrap();
    assert_eq!((*generation, &line["subtype"]), (g, &json!("instead")));
    let words = line["text"].as_str().unwrap();
    assert!(words.contains("Làm gì tiếp? → Thử trước"), "{words}");
    assert!(words.contains("Khi nào? → Tối nay"), "{words}");
    assert!(c.view().ask.is_none());
}

#[test]
fn a_question_answered_on_the_screen_leaves_the_app() {
    let (mut c, g) = on_screen_with_a_question();
    feed(&mut c, g, &screen("answered"));
    assert!(c.view().ask.is_none());
    assert_eq!(c.view().state, OrchestraState::Running);
}
