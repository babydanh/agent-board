//! A correction becomes a rule or a skill of the project, once the user has seen it.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use pa_orchestra::conductor::{Conductor, Effect};
use pa_orchestra::wire::Habit;
use serde_json::{Value, json};

fn feed(c: &mut Conductor, generation: u64, event: &Value) -> Vec<Effect> {
    c.line(generation, event.to_string().as_bytes(), 2)
}

/// A conductor asked to turn a correction into a habit, and what its program was told.
fn asked() -> (Conductor, u64, String) {
    let mut c = Conductor::new("p1", "Dự án", "/tmp/x", 0);
    let mut effects = c.ask_habit("Đừng sửa file sinh tự động", 1).unwrap();
    let generation = effects.iter().find_map(|effect| match effect {
        Effect::Spawn { generation, .. } => Some(*generation),
        _ => None,
    });
    let generation = generation.unwrap();
    let init = json!({ "type": "system", "subtype": "init", "session_id": "s1" });
    effects.extend(feed(&mut c, generation, &init));
    (c, generation, format!("{effects:?}"))
}

fn says(c: &mut Conductor, generation: u64, block: &str) {
    let text = format!("Đây.\n```habit\n{block}\n```");
    let event = json!({ "type": "assistant", "parent_tool_use_id": null,
        "message": { "content": [{ "type": "text", "text": text }] } });
    feed(c, generation, &event);
    let result =
        json!({ "type": "result", "subtype": "success", "is_error": false, "result": "ok" });
    feed(c, generation, &result);
}

#[test]
fn a_correction_comes_back_as_a_habit_that_waits_for_the_user() {
    let (mut c, generation, told) = asked();
    assert!(told.contains("Đừng sửa file sinh tự động"), "{told}");
    let block = json!({ "name": "file-sinh-tu-dong", "when": "sửa file trong gen/", "always": true,
        "text": "Không sửa file trong gen/: sửa nguồn rồi sinh lại." });
    says(&mut c, generation, &block.to_string());
    let view = c.view();
    let habit = view.habit.unwrap();
    assert_eq!(habit.name, "file-sinh-tu-dong");
    assert!(habit.always);
    let chat = serde_json::to_string(&view.chat).unwrap();
    assert!(!chat.contains("```"), "the block is hidden: {chat}");
    c.drop_habit();
    assert!(c.view().habit.is_none());
}

/// The name becomes a path: nothing but a plain one is taken.
#[test]
fn a_habit_with_a_name_that_is_no_plain_word_is_not_offered() {
    for name in ["../../x", "", "Có dấu", "a/b", "con.md", &"x".repeat(60)] {
        let (mut c, generation, _) = asked();
        let block = json!({ "name": name, "when": "w", "always": true, "text": "t" });
        says(&mut c, generation, &block.to_string());
        assert!(c.view().habit.is_none(), "{name}");
    }
}

fn habit(always: bool) -> Habit {
    Habit {
        name: "viet-test".to_owned(),
        when: "sửa lỗi: có test".to_owned(),
        always,
        text: "Viết test đỏ trước.\nKEY_X=abc".to_owned(),
    }
}

#[test]
fn a_rule_and_a_skill_go_where_the_next_session_reads_them() {
    let dir = std::env::temp_dir().join(format!("pa-habit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rule = habit(true).write(&dir, false).unwrap();
    assert!(rule.ends_with(".claude/rules/viet-test.md"), "{rule:?}");
    let text = std::fs::read_to_string(&rule).unwrap();
    assert!(text.contains("Viết test đỏ trước."), "{text}");
    assert!(!text.contains("abc"), "a secret is not written: {text}");
    let skill = habit(false).write(&dir, false).unwrap();
    assert!(
        skill.ends_with(".claude/skills/viet-test/SKILL.md"),
        "{skill:?}"
    );
    let text = std::fs::read_to_string(&skill).unwrap();
    let head = "---\nname: viet-test\ndescription: \"sửa lỗi: có test\"\n---\n";
    assert!(text.starts_with(head), "{text}");
    // One that is there is only replaced when the user says so.
    let mut newer = habit(true);
    newer.text = "Bản mới".to_owned();
    assert!(newer.write(&dir, false).is_err());
    newer.write(&dir, true).unwrap();
    assert!(std::fs::read_to_string(&rule).unwrap().contains("Bản mới"));
    std::fs::remove_dir_all(&dir).unwrap();
}
