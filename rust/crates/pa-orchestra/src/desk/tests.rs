//! What becomes of an item the user asked back about.

use serde_json::{Value, json};

use super::*;
use crate::conductor::Effect;

fn feed(c: &mut Conductor, generation: u64, event: &Value) {
    c.line(generation, event.to_string().as_bytes(), 2);
}

fn spawned(effects: &[Effect]) -> u64 {
    let found = effects.iter().find_map(|effect| match effect {
        Effect::Spawn { generation, .. } => Some(*generation),
        _ => None,
    });
    found.unwrap()
}

fn init() -> Value {
    json!({ "type": "system", "subtype": "init", "session_id": "s1" })
}

fn over() -> Value {
    json!({ "type": "result", "subtype": "success", "is_error": false, "result": "" })
}

fn said(text: &str) -> Value {
    json!({ "type": "assistant", "parent_tool_use_id": null,
        "message": { "content": [{ "type": "text", "text": text }] } })
}

fn question(id: &str, agent: Option<&str>) -> Value {
    json!({ "type": "control_request", "request_id": id, "request": {
        "subtype": "can_use_tool", "tool_name": "AskUserQuestion", "tool_use_id": id,
        "agent_id": agent, "requires_user_interaction": true,
        "input": { "questions": [{ "question": id,
            "options": [{ "label": "A" }, { "label": "B" }] }] } } })
}

fn items(desk: &mut Desk, one: &Conductor) -> Vec<Item> {
    desk.items(std::slice::from_ref(one), &|_, _| String::new(), 9)
}

fn asked_back(desk: &mut Desk, c: &mut Conductor, ask: &str) -> String {
    let all = items(desk, c);
    let item = all.iter().find(|item| item.text == ask).unwrap();
    desk.ask_back(item, &all, (c.mark(), "Vì sao?", 3));
    let own = item.id.rsplit_once('/').unwrap().1;
    c.ask_back(own, "Vì sao?", "Vì sao?", 3).unwrap();
    item.id.clone()
}

#[test]
fn work_given_to_a_worker_is_no_word_of_the_user() {
    let mut c = Conductor::new("w1", "Web", "/tmp/pa-no-repository", 0);
    c.make_worker("o1");
    let work = |job: &str| {
        serde_json::from_value(json!({ "from": "o1", "job": job, "text": "Sửa" })).unwrap()
    };
    c.queue_work(work("j1"));
    let generation = spawned(&c.next_work(1).unwrap().1);
    feed(&mut c, generation, &init());
    feed(&mut c, generation, &question("Màu gì?", None));
    let mut desk = Desk::default();
    let id = asked_back(&mut desk, &mut c, "Màu gì?");
    feed(&mut c, generation, &said("Vì đẹp hơn"));
    feed(&mut c, generation, &over());
    assert!(c.finished_work().is_some());
    assert_eq!(items(&mut desk, &c)[0].id, id);
    c.queue_work(work("j2"));
    c.next_work(5).unwrap();
    let mut again = Conductor::restore(c.saved());
    for one in [&mut c, &mut again] {
        let left = items(&mut desk, one);
        assert!(left.iter().any(|item| item.id == id), "{left:?}");
    }
}

#[test]
fn a_question_of_another_job_does_not_take_the_place_of_the_one_asked_back() {
    let mut c = Conductor::new("o1", "Web", "/tmp/x", 0);
    let generation = spawned(&c.send("Làm", None, 1).unwrap());
    feed(&mut c, generation, &init());
    for id in ["a", "b"] {
        feed(
            &mut c,
            generation,
            &json!({ "type": "system", "subtype": "task_started", "task_id": id,
                "subagent_type": "general-purpose",
                "tool_use_id": id, "description": id }),
        );
    }
    feed(&mut c, generation, &question("của a", Some("a")));
    let mut desk = Desk::default();
    let id = asked_back(&mut desk, &mut c, "của a");
    feed(&mut c, generation, &question("của b", Some("b")));
    let all = items(&mut desk, &c);
    assert!(all.iter().any(|item| item.id == id), "{all:?}");
    feed(&mut c, generation, &question("lại của a", Some("a")));
    let all = items(&mut desk, &c);
    assert!(all.iter().all(|item| item.id != id), "asked anew: {all:?}");
}

#[test]
fn a_page_of_a_worker_that_its_conductor_shows_too_stands_there_once() {
    let page =
        "```lavish\n{\"file\":\"a.html\",\"title\":\"Hai bản\",\"question\":\"Bản nào?\"}\n```";
    let mut above = Conductor::new("o1", "Shop", "/tmp/x", 0);
    let mut worker = Conductor::new("w1", "Web", "/tmp/x", 0);
    worker.make_worker("o1");
    let mut desk = Desk::default();
    let mut shows = |all: &[Conductor]| -> Vec<String> {
        let found = desk.items(all, &|_, _| String::new(), 9);
        found.into_iter().map(|item| item.owner).collect()
    };
    let generation = spawned(&worker.send("Vẽ", None, 1).unwrap());
    feed(&mut worker, generation, &init());
    feed(&mut worker, generation, &said(page));
    let mut all = [Conductor::restore(above.saved()), worker];
    assert_eq!(shows(&all), ["w1"], "nobody else shows it yet");
    let generation = spawned(&above.send("Vẽ", None, 1).unwrap());
    feed(&mut above, generation, &init());
    feed(&mut above, generation, &said(page));
    all[0] = above;
    assert_eq!(shows(&all), ["o1"]);
}

#[test]
fn tc_page_02_a_page_that_asks_which_one_has_a_button_for_each() {
    let labels = |question: &str| -> Vec<String> {
        let block = json!({ "file": "a.html", "title": "Tab", "question": question });
        let mut one = Conductor::new("o1", "Shop", "/tmp/x", 0);
        let generation = spawned(&one.send("Vẽ", None, 1).unwrap());
        feed(&mut one, generation, &init());
        feed(
            &mut one,
            generation,
            &said(&format!("```lavish\n{block}\n```")),
        );
        let found = items(&mut Desk::default(), &one);
        found[0].options.iter().map(|o| o.label.clone()).collect()
    };
    assert_eq!(
        labels("Lấy hướng nào: A trò chuyện, hay B bàn lệnh?"),
        ["A. trò chuyện", "B. bàn lệnh"]
    );
    assert_eq!(labels("Bản này được chưa?"), ["Đã xem, làm tiếp"]);
}
