//! What a conductor does itself, beside what it says: its tool calls and what came back.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use pa_orchestra::conductor::{Conductor, Effect};
use pa_orchestra::wire::LogKind;
use serde_json::{Value, json};

fn feed(c: &mut Conductor, generation: u64, event: &Value) {
    c.line(generation, event.to_string().as_bytes(), 3);
}

fn running() -> (Conductor, u64) {
    let mut c = Conductor::new("o1", "Cáo", "C:/work/sporto", 0);
    let effects = c.send("Chào", None, 1).unwrap();
    let Effect::Spawn { generation, .. } = effects[0] else {
        panic!("{effects:?}")
    };
    feed(
        &mut c,
        generation,
        &json!({ "type": "system", "subtype": "init", "session_id": "s1" }),
    );
    (c, generation)
}

fn call(id: &str, name: &str, input: &Value) -> Value {
    json!({ "type": "assistant", "parent_tool_use_id": null, "message": { "content": [
        { "type": "tool_use", "id": id, "name": name, "input": input }] } })
}

fn back(id: &str, text: &str) -> Value {
    json!({ "type": "user", "parent_tool_use_id": null, "message": { "content": [
        { "type": "tool_result", "tool_use_id": id, "content": text }] } })
}

#[test]
fn its_own_calls_and_what_came_back_are_seen_in_order() {
    let (mut c, g) = running();
    feed(
        &mut c,
        g,
        &call("t1", "Bash", &json!({ "command": "git status" })),
    );
    feed(&mut c, g, &back("t1", "a\nb\nc\nd\ne"));
    let steps = c.view().steps;
    assert_eq!(
        steps
            .iter()
            .map(|s| (s.kind, s.text.as_str()))
            .collect::<Vec<_>>(),
        [
            (LogKind::Tool, "git status"),
            (LogKind::Result, "a\nb\nc\n… +2 dòng")
        ]
    );
    // One count with the talk, so the page can put both in one order.
    let said: u64 = c.view().chat[0].id[1..].parse().unwrap();
    assert!(said < steps[0].seq && steps[0].seq < steps[1].seq);
}

#[test]
fn a_job_it_gives_is_no_step_and_neither_is_what_its_child_does() {
    let (mut c, g) = running();
    feed(
        &mut c,
        g,
        &call("t1", "Agent", &json!({ "description": "a" })),
    );
    feed(&mut c, g, &back("t1", "ok"));
    let mut child = call("t2", "Read", &json!({ "file_path": "a.ts" }));
    child["parent_tool_use_id"] = json!("t1");
    feed(&mut c, g, &child);
    assert_eq!(c.view().steps, []);
}

#[test]
fn only_the_newest_steps_are_kept() {
    let (mut c, g) = running();
    for n in 0..100 {
        feed(
            &mut c,
            g,
            &call(
                &format!("t{n}"),
                "Read",
                &json!({ "file_path": format!("{n}.ts") }),
            ),
        );
    }
    let steps = c.view().steps;
    assert_eq!(steps.len(), 40);
    assert_eq!(steps[39].text, "Read 99.ts");
}
