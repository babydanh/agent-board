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
