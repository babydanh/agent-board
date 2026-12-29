//! A session is replaced only after its notes were saved; a full one is compacted or cleared.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use pa_orchestra::conductor::{Conductor, Effect};
use pa_orchestra::wire::ChatBody;
use serde_json::{Value, json};

const NOTES: &str = "```notes\n## Mục tiêu\nsửa đăng ký\n## Ràng buộc\nkhông đụng thư mục X\n\
## Đã quyết\ndùng khoá idempotency vì bấm đúp\n## Đã thử hỏng\nkhoá ở client\n## Việc dở\ntest e2e\n\
## Câu hỏi mở\nkhông\n```";

fn feed(c: &mut Conductor, generation: u64, event: &Value) -> Vec<Effect> {
    c.line(generation, event.to_string().as_bytes(), 2)
}

fn say(text: &str, tokens: u64) -> Value {
    json!({ "type": "assistant", "parent_tool_use_id": null, "message": {
        "usage": { "input_tokens": 10, "cache_read_input_tokens": tokens, "cache_creation_input_tokens": 0 },
        "content": [{ "type": "text", "text": text }] } })
}

fn result() -> Value {
    json!({ "type": "result", "subtype": "success", "is_error": false, "result": "ok" })
}

/// A conductor whose first turn ended, with `tokens` in its context.
fn rested(tokens: u64) -> (Conductor, u64, Vec<Effect>) {
    let mut c = Conductor::new("o1", "Backend", "/tmp/x", 0);
    let effects = c.send("Chào", None, 1).unwrap();
    let Some(Effect::Spawn { generation, .. }) = effects.first() else {
        panic!("{effects:?}")
    };
    let generation = *generation;
    feed(
        &mut c,
        generation,
        &json!({ "type": "system", "subtype": "init", "session_id": "s1" }),
    );
    feed(&mut c, generation, &say("chào", tokens));
    let effects = feed(&mut c, generation, &result());
    (c, generation, effects)
}

fn written(effects: &[Effect]) -> String {
    let lines = effects.iter().filter_map(|effect| match effect {
        Effect::Write { line, .. } => Some(line.as_str()),
        _ => None,
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn session(c: &Conductor) -> Option<String> {
    let saved = serde_json::to_value(c.saved()).unwrap();
    saved["session"].as_str().map(str::to_owned)
}

fn errors(c: &Conductor) -> Vec<String> {
    let chat = c.view().chat.into_iter();
    chat.filter_map(|item| match item.body {
        ChatBody::Error { text } => Some(text),
        _ => None,
    })
    .collect()
}

fn notes(effects: &[Effect]) -> Option<&str> {
    effects.iter().find_map(|effect| match effect {
        Effect::Notes { text } => Some(text.as_str()),
        _ => None,
    })
}

#[test]
fn the_context_is_what_the_last_answer_read() {
    let (c, _, _) = rested(42_000);
    assert_eq!(c.view().context, Some(42_010));
}

#[test]
fn a_session_is_left_only_after_its_notes_are_saved() {
    let (mut c, g, _) = rested(1_000);
    let asked = written(&c.tidy_session(false, 3).unwrap());
    for heading in [
        "Mục tiêu",
        "Ràng buộc",
        "Đã quyết",
        "Đã thử hỏng",
        "Việc dở",
        "Câu hỏi mở",
    ] {
        assert!(asked.contains(heading), "{asked}");
    }
    let secret = format!("ghp_{}", "b2".repeat(15));
    let reply = NOTES.replace("test e2e", &format!("test e2e {secret}\nDB_URL=abc123"));
    feed(&mut c, g, &say(&reply, 2_000));
    let effects = feed(&mut c, g, &result());
    let text = notes(&effects).unwrap().to_owned();
    assert!(text.contains("không đụng thư mục X"), "{text}");
    assert!(
        !text.contains(&secret) && !text.contains("abc123"),
        "{text}"
    );
    assert_eq!(
        session(&c).as_deref(),
        Some("s1"),
        "not before they are written"
    );
    c.notes_saved(false, 4);
    assert_eq!(session(&c).as_deref(), Some("s1"));
    assert!(
        errors(&c).iter().any(|e| e.contains("giữ phiên")),
        "{:?}",
        errors(&c)
    );
}

#[test]
fn saved_notes_open_a_new_session_and_keep_the_old_id() {
    let (mut c, g, _) = rested(1_000);
    c.tidy_session(false, 3).unwrap();
    feed(&mut c, g, &say(NOTES, 2_000));
    feed(&mut c, g, &result());
    let effects = c.notes_saved(true, 4);
    assert_eq!(effects, [Effect::CloseStdin { generation: g }]);
    assert_eq!(session(&c), None);
    let saved = serde_json::to_value(c.saved()).unwrap();
    assert_eq!(saved["old"], json!(["s1"]));
    assert_eq!(c.view().context, None);
}

#[test]
fn notes_with_a_part_missing_are_refused() {
    let (mut c, g, _) = rested(1_000);
    c.tidy_session(false, 3).unwrap();
    feed(
        &mut c,
        g,
        &say(&NOTES.replace("## Đã quyết", "## Linh tinh"), 2_000),
    );
    assert_eq!(notes(&feed(&mut c, g, &result())), None);
    assert_eq!(session(&c).as_deref(), Some("s1"));
    assert!(
        errors(&c).iter().any(|e| e.contains("Đã quyết")),
        "{:?}",
        errors(&c)
    );
}

#[test]
fn a_session_in_the_middle_of_a_turn_is_not_touched() {
    let mut c = Conductor::new("o1", "Backend", "/tmp/x", 0);
    c.send("Chào", None, 1).unwrap();
    assert!(c.tidy_session(false, 2).is_err());
}

#[test]
fn compacting_keeps_the_session_and_says_what_to_keep() {
    let (mut c, _, _) = rested(1_000);
    let line = written(&c.tidy_session(true, 3).unwrap());
    assert!(
        line.contains("\"/compact ") && line.contains("quyết định"),
        "{line}"
    );
}

#[test]
fn a_full_session_at_rest_is_asked_for_its_notes_by_itself() {
    let (_, _, effects) = rested(190_000);
    assert!(written(&effects).contains("Đã quyết"), "{effects:?}");
    let (_, _, effects) = rested(100_000);
    assert_eq!(written(&effects), "");
}

fn work(n: u8) -> pa_orchestra::conductor::Work {
    let work = json!({ "from": "o1", "job": format!("j{n}"), "text": format!("Việc số {n}") });
    serde_json::from_value(work).unwrap()
}

/// A worker whose big session rests without a program, given its next work while all places are
/// taken; then one comes free.
fn big_and_waiting_for_a_place() -> (Conductor, u64, Vec<Effect>) {
    let (mut c, g, _) = rested(120_000);
    c.make_worker("o1");
    c.exited(g, "", 3);
    pa_orchestra::conductor::seat(std::slice::from_mut(&mut c), 0, 3);
    c.queue_work(work(2));
    let (_, effects) = c.next_work(4).unwrap();
    assert_eq!(written(&effects), "", "no place yet");
    let mut told = pa_orchestra::conductor::seat(std::slice::from_mut(&mut c), 1, 4);
    let effects = told.remove(0).1;
    let generation = effects.iter().find_map(|effect| match effect {
        Effect::Spawn { generation, .. } => Some(*generation),
        _ => None,
    });
    (c, generation.unwrap(), effects)
}

#[test]
fn new_work_is_not_read_together_with_the_request_for_notes() {
    let (mut c, g, effects) = big_and_waiting_for_a_place();
    let told = written(&effects);
    assert!(
        told.contains("Đã quyết") && !told.contains("Việc số 2"),
        "{told}"
    );
    feed(
        &mut c,
        g,
        &json!({ "type": "system", "subtype": "init", "session_id": "s1" }),
    );
    feed(&mut c, g, &say(NOTES, 121_000));
    assert!(notes(&feed(&mut c, g, &result())).is_some());
    c.notes_saved(true, 5);
    assert!(c.finished_work().is_none(), "the notes are not its report");
    let effects = c.exited(g, "", 6);
    assert!(
        matches!(effects.first(), Some(Effect::Spawn { resume: None, .. })),
        "{effects:?}"
    );
    assert!(written(&effects).contains("Việc số 2"), "{effects:?}");
}

#[test]
fn a_program_gone_before_its_notes_gets_the_work_and_reports_on_it() {
    let (mut c, g, _) = big_and_waiting_for_a_place();
    let effects = c.exited(g, "", 5);
    let told = written(&effects);
    assert!(
        told.contains("Việc số 2") && !told.contains("Đã quyết"),
        "{told}"
    );
    feed(&mut c, g + 1, &say("Đã sửa", 121_000));
    assert_eq!(notes(&feed(&mut c, g + 1, &result())), None);
    assert!(!errors(&c).iter().any(|e| e.contains("ghi được sổ")));
}

#[test]
fn a_request_for_notes_is_not_kept_for_the_next_run_of_the_app() {
    let (mut c, _, _) = big_and_waiting_for_a_place();
    c.hold_questions();
    let saved = serde_json::to_string(&c.saved()).unwrap();
    assert!(
        saved.contains("Việc số 2") && !saved.contains("Ghi sổ trước"),
        "{saved}"
    );
}

fn hollow() -> Value {
    json!({ "type": "result", "subtype": "success", "is_error": false, "result": "" })
}

/// A resumed session first takes in what its background commands left: a turn without a word.
#[test]
fn a_first_turn_without_a_word_is_not_the_end_of_the_work() {
    let mut c = Conductor::new("w1", "API", "/tmp/x", 0);
    c.make_worker("o1");
    c.queue_work(work(1));
    c.next_work(1).unwrap();
    let init = json!({ "type": "system", "subtype": "init", "session_id": "s1" });
    feed(&mut c, 1, &init);
    feed(&mut c, 1, &hollow());
    assert!(c.finished_work().is_none(), "its own turn comes next");
    feed(&mut c, 1, &init);
    c.tick(60_000, 600_000);
    assert!(c.finished_work().is_none(), "it is at work");
    feed(&mut c, 1, &say("Đã sửa", 10));
    feed(&mut c, 1, &result());
    assert!(c.finished_work().unwrap().1.unwrap().contains("Đã sửa"));
}

#[test]
fn a_program_that_says_nothing_at_all_is_not_waited_for_long() {
    let mut c = Conductor::new("w1", "API", "/tmp/x", 0);
    c.make_worker("o1");
    c.queue_work(work(1));
    c.next_work(1).unwrap();
    feed(&mut c, 1, &hollow());
    c.tick(20_000, 600_000);
    assert!(c.finished_work().is_some());
}

/// Only one heavy piece of work runs at a time; what is light behind it does not wait with it.
#[test]
fn light_work_goes_before_heavy_work_that_has_to_wait() {
    let heavy = |n: u8| {
        let work = json!({ "from": "o1", "job": format!("j{n}"), "text": "nặng", "heavy": true });
        serde_json::from_value::<pa_orchestra::conductor::Work>(work).unwrap()
    };
    let mut c = Conductor::new("w1", "Web", "/tmp/x", 0);
    c.make_worker("o1");
    c.queue_work(heavy(1));
    assert!(!c.light_first(), "nothing light waits");
    c.queue_work(work(2));
    assert!(c.light_first());
    assert_eq!(c.next_work(1).unwrap().0.job, "j2");
}

/// A worker that did j1 in a small session, off duty again.
fn did_one() -> Conductor {
    let mut c = Conductor::new("w1", "API", "/tmp/x", 0);
    c.make_worker("o1");
    c.queue_work(work(1));
    c.next_work(1).unwrap();
    let init = json!({ "type": "system", "subtype": "init", "session_id": "s1" });
    feed(&mut c, 1, &init);
    feed(&mut c, 1, &say("Đã sửa", 10));
    feed(&mut c, 1, &result());
    assert!(c.finished_work().is_some());
    c
}

/// TC-REUSE-04: other work begins with the notes of the old session, whatever its size.
#[test]
fn other_work_starts_in_a_new_session_with_the_notes() {
    let mut c = did_one();
    c.queue_work(work(2));
    let (_, effects) = c.next_work(3).unwrap();
    let told = written(&effects);
    assert!(
        told.contains("Đã quyết") && !told.contains("Việc số 2"),
        "{told}"
    );
}

/// TC-REUSE-04: work that follows or replaces the last one, or is the same again, keeps it.
#[test]
fn work_that_goes_on_keeps_its_session() {
    for next in [
        json!({ "from": "o1", "job": "j2", "text": "Việc số 2", "follows": ["j0", "j1"] }),
        json!({ "from": "o1", "job": "j1", "text": "Việc số 2" }),
    ] {
        // Also after the app was closed.
        let saved = serde_json::to_string(&did_one().saved()).unwrap();
        let mut c = Conductor::restore(serde_json::from_str(&saved).unwrap());
        c.queue_work(serde_json::from_value(next).unwrap());
        let (_, effects) = c.next_work(3).unwrap();
        let told = written(&effects);
        assert!(
            told.contains("Việc số 2") && !told.contains("Đã quyết"),
            "{told}"
        );
        assert_eq!(session(&c).as_deref(), Some("s1"));
    }
}
