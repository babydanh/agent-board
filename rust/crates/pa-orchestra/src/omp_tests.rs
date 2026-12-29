//! Frames as omp 18.11 sends them in RPC mode, against the mock API.
use serde_json::{Value, json};

use super::*;

fn parsed(lines: &[String]) -> Vec<Value> {
    lines
        .iter()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

fn from(t: &mut Translator, frame: &Value) -> Turned {
    t.turn_in(frame.to_string().as_bytes())
}

fn ui(method: &str, extra: &Value) -> Value {
    let mut frame = json!({ "type": "extension_ui_request", "id": "r1", "method": method });
    if let (Some(frame), Some(extra)) = (frame.as_object_mut(), extra.as_object()) {
        frame.extend(extra.clone());
    }
    frame
}

/// A translator whose gate has said it is there.
fn ready() -> Translator {
    let mut t = Translator::default();
    from(
        &mut t,
        &ui("notify", &json!({ "message": "orchestra:ready" })),
    );
    t
}

fn state() -> Value {
    json!({ "type": "response", "command": "get_state", "success": true, "data": { "sessionId": "s1" } })
}

fn said(text: &str) -> String {
    json!({ "type": "user", "message": { "role": "user", "content": text } }).to_string()
}

#[test]
fn nothing_is_said_to_omp_before_the_gate_is_there() {
    let mut t = Translator::default();
    assert_eq!(t.turn_out(said("Chào")), None);
    let turned = from(
        &mut t,
        &ui("notify", &json!({ "message": "orchestra:ready" })),
    );
    assert_eq!(
        parsed(&turned.replies),
        [json!({ "type": "prompt", "message": "Chào", "streamingBehavior": "followUp" })]
    );
    let turned = from(&mut t, &state());
    assert_eq!(turned.events[0]["subtype"], "init");
    assert_eq!(
        turned.events[0]["session_id"],
        Value::Null,
        "nothing to resume yet"
    );
    let answer =
        json!({ "type": "message_end", "message": { "role": "assistant", "content": [] } });
    let turned = from(&mut t, &answer);
    assert_eq!(turned.events[0]["session_id"], "s1");
    assert_eq!(from(&mut t, &answer).events.len(), 1, "said once");
    assert!(t.turn_out(said("Nữa")).is_some());
}

#[test]
fn without_the_gate_the_turn_fails_and_nothing_runs() {
    let mut t = Translator::default();
    assert_eq!(t.turn_out(said("Chào")), None);
    let turned = from(&mut t, &state());
    assert_eq!(turned.replies, Vec::<String>::new());
    assert_eq!(turned.events[1]["type"], "result");
    assert_eq!(turned.events[1]["is_error"], true);
    assert_eq!(t.turn_out(said("Nữa")), None);
}

#[test]
fn the_first_answer_of_every_turn_says_that_the_message_is_there() {
    let mut t = ready();
    let answer =
        json!({ "type": "message_end", "message": { "role": "assistant", "content": [] } });
    let inits = |t: &mut Translator| {
        let turned = from(t, &answer);
        let init = |event: &&Value| event["subtype"] == "init";
        turned.events.iter().filter(init).count()
    };
    for _ in 0..2 {
        from(&mut t, &json!({ "type": "agent_start" }));
        assert_eq!((inits(&mut t), inits(&mut t)), (1, 0));
        from(&mut t, &json!({ "type": "agent_end" }));
    }
}

#[test]
fn an_answer_confirms_only_what_was_sent_before_its_turn() {
    let mut t = ready();
    let heard = |t: &mut Translator, frame: &Value| {
        let turned = from(t, frame);
        turned
            .events
            .iter()
            .find_map(|event| event["heard"].as_u64())
    };
    let user = json!({ "type": "user", "message": { "role": "user", "content": "a" } });
    let answer =
        json!({ "type": "message_end", "message": { "role": "assistant", "content": [] } });
    let state = json!({ "type": "response", "command": "get_state", "data": { "sessionId": "s" } });
    t.turn_out(user.to_string()).unwrap();
    assert_eq!(heard(&mut t, &state), Some(0), "started, nothing read");
    from(&mut t, &json!({ "type": "agent_start" }));
    t.turn_out(user.to_string()).unwrap();
    assert_eq!(heard(&mut t, &answer), Some(1));
    from(&mut t, &json!({ "type": "agent_start" }));
    assert_eq!(heard(&mut t, &answer), Some(1));
}

#[test]
fn a_tool_call_asks_as_claude_does_and_the_answer_goes_back() {
    let mut t = ready();
    for (tool, input, name, wanted) in [
        (
            "bash",
            json!({ "command": "git push" }),
            "Bash",
            json!({ "command": "git push" }),
        ),
        (
            "eval",
            json!({ "code": "x()" }),
            "Eval",
            json!({ "command": "x()", "code": "x()" }),
        ),
        (
            "edit",
            json!({ "input": "[a/.env#1A2B]\nSWAP 1:\n+X=1" }),
            "Edit",
            json!({ "input": "[a/.env#1A2B]\nSWAP 1:\n+X=1", "file_path": "a/.env" }),
        ),
        (
            "grep",
            json!({ "paths": ["src", ".env.local"] }),
            "Grep",
            json!({ "paths": ["src", ".env.local"], "file_path": ".env.local" }),
        ),
    ] {
        let message = json!({ "tool": tool, "id": "u1", "input": input }).to_string();
        let turned = from(
            &mut t,
            &ui(
                "confirm",
                &json!({ "title": "orchestra:gate", "message": message }),
            ),
        );
        let mut request = json!({ "subtype": "can_use_tool", "tool_name": name,
            "input": wanted, "tool_use_id": "u1" });
        if tool == "eval" {
            request["always_ask"] = json!(true);
        }
        assert_eq!(
            turned.events,
            [json!({ "type": "control_request", "request_id": "r1", "request": request })]
        );
        let allow = crate::question::allow("r1", &wanted);
        assert_eq!(
            parsed(&[t.turn_out(allow).unwrap_or_default()]),
            [json!({ "type": "extension_ui_response", "id": "r1", "confirmed": true })]
        );
    }
    let message = json!({ "tool": "bash", "id": "u2", "input": {} }).to_string();
    from(
        &mut t,
        &ui(
            "confirm",
            &json!({ "title": "orchestra:gate", "message": message }),
        ),
    );
    let deny = crate::question::deny("r1", "no");
    assert_eq!(
        parsed(&[t.turn_out(deny).unwrap_or_default()])[0]["confirmed"],
        false
    );
}

#[test]
fn a_subagents_call_says_which_one_asks() {
    let mut t = ready();
    let message =
        json!({ "tool": "bash", "id": "u1", "agent": "ReadA", "input": { "command": "git push" } });
    let frame = json!({ "title": "orchestra:gate", "message": message.to_string() });
    let turned = from(&mut t, &ui("confirm", &frame));
    assert_eq!(turned.events[0]["request"]["agent_id"], "ReadA");
}

#[test]
fn the_ask_tool_is_a_question_and_the_choices_go_back_in_order() {
    let mut t = ready();
    let questions = json!([
        { "id": "a", "question": "Chọn?", "options": [{ "label": "A" }, { "label": "B, C" }] },
        { "id": "b", "question": "Gì nữa?", "multi": true, "options": [{ "label": "X" }] },
    ]);
    let turned = from(&mut t, &ui("ask", &json!({ "questions": questions })));
    let request = &turned.events[0]["request"];
    assert_eq!(request["tool_name"], "AskUserQuestion");
    assert_eq!(request["requires_user_interaction"], true);
    assert_eq!(request["input"]["questions"][1]["multiSelect"], true);
    let mut input = request["input"].clone();
    input["answers"] = json!({ "Chọn?": "B, C", "Gì nữa?": "tự gõ" });
    let answer = t
        .turn_out(crate::question::allow("r1", &input))
        .unwrap_or_default();
    assert_eq!(
        parsed(&[answer])[0]["answers"],
        json!([
            { "id": "a", "selectedOptions": ["B, C"] },
            { "id": "b", "selectedOptions": [], "customInput": "tự gõ" },
        ])
    );
}

#[test]
fn other_dialogs_are_asked_or_cancelled_never_left_open() {
    let mut t = ready();
    let turned = from(
        &mut t,
        &ui(
            "select",
            &json!({ "title": "Run bash?", "options": ["Approve", "Deny"] }),
        ),
    );
    let mut input = turned.events[0]["request"]["input"].clone();
    input["answers"] = json!({ "Run bash?": "Approve" });
    let answer = t
        .turn_out(crate::question::allow("r1", &input))
        .unwrap_or_default();
    assert_eq!(parsed(&[answer])[0]["value"], "Approve");

    let turned = from(&mut t, &ui("input", &json!({ "title": "Name?" })));
    assert_eq!(turned.events, Vec::<Value>::new());
    assert_eq!(parsed(&turned.replies)[0]["cancelled"], true);

    let turned = from(&mut t, &ui("cancel", &json!({ "targetId": "r0" })));
    assert_eq!(
        turned.events,
        [json!({ "type": "control_cancel_request", "request_id": "r0" })]
    );
}

#[test]
fn a_task_and_its_subagent_become_a_job_with_its_log() {
    let mut t = ready();
    from(
        &mut t,
        &json!({ "type": "tool_execution_start", "toolCallId": "u1", "toolName": "task",
        "args": { "tasks": [{ "name": "ReadA", "description": "Đọc a" }] } }),
    );
    let life = |status: &str| {
        json!({ "type": "subagent_lifecycle", "payload": {
        "id": "ReadA", "agent": "task", "parentToolCallId": "u1", "detached": true, "status": status } })
    };
    assert_eq!(
        from(&mut t, &life("started")).events,
        [
            json!({ "type": "system", "subtype": "task_started", "task_id": "ReadA", "tool_use_id": "ReadA",
            "description": "Đọc a", "subagent_type": "task", "is_backgrounded": true })
        ]
    );
    let call = json!({ "type": "message_end", "message": { "role": "assistant", "content": [
        { "type": "thinking", "thinking": "…" },
        { "type": "toolCall", "id": "u2", "name": "bash", "arguments": { "command": "ls" } } ] } });
    let turned = from(
        &mut t,
        &json!({ "type": "subagent_event", "payload": { "id": "ReadA", "event": call } }),
    );
    assert_eq!(
        turned.events,
        [
            json!({ "type": "assistant", "parent_tool_use_id": "ReadA", "message": { "content": [
            { "type": "tool_use", "id": "u2", "name": "Bash", "input": { "command": "ls" } }] } })
        ]
    );
    let result = json!({ "type": "message_end", "message": { "role": "toolResult", "toolCallId": "u2",
        "content": [{ "type": "text", "text": "a.txt" }], "isError": false } });
    let turned = from(
        &mut t,
        &json!({ "type": "subagent_event", "payload": { "id": "ReadA", "event": result } }),
    );
    assert_eq!(turned.events[0]["type"], "user");
    assert_eq!(
        turned.events[0]["message"]["content"][0]["tool_use_id"],
        "u2"
    );
    for (status, wanted) in [
        ("completed", "completed"),
        ("failed", "failed"),
        ("aborted", "stopped"),
    ] {
        assert_eq!(from(&mut t, &life(status)).events[0]["status"], wanted);
    }
}

#[test]
fn a_turn_ends_with_a_result_that_tells_an_error() {
    let mut t = ready();
    assert_eq!(
        from(&mut t, &json!({ "type": "agent_end", "messages": [] })).events,
        [json!({ "type": "result", "subtype": "success", "is_error": false, "result": "" })]
    );
    let failed = json!({ "type": "prompt_result", "agentInvoked": false, "status": "error",
        "error": { "message": "No API key" } });
    let events = from(&mut t, &failed).events;
    assert_eq!(
        (&events[0]["is_error"], &events[0]["result"]),
        (&json!(true), &json!("No API key"))
    );
}

/// Whether the call `tool(input)` of an omp conductor would stop for the user.
fn asks(tool: &str, input: &Value) -> bool {
    let call = json!({ "tool": tool, "id": "c1", "input": input }).to_string();
    let extra = json!({ "title": "orchestra:gate", "message": call });
    let turned = from(&mut ready(), &ui("confirm", &extra));
    permission::needs_user(&turned.events[0]["request"])
}

#[test]
fn only_reading_and_editing_tools_run_unasked() {
    for (tool, input) in [
        ("read", json!({ "path": "src/a.rs" })),
        ("write", json!({ "path": "src/a.rs", "content": "x" })),
        (
            "write",
            json!({ "path": "local://plan.md", "content": "x" }),
        ),
        ("bash", json!({ "command": "cargo test" })),
        ("lsp", json!({ "action": "diagnostics" })),
        ("github", json!({ "op": "repo_view" })),
        ("task", json!({ "tasks": [] })),
    ] {
        assert!(!asks(tool, &input), "{tool} {input}");
    }
    for (tool, input) in [
        ("eval", json!({ "code": "!git push" })),
        (
            "eval",
            json!({ "code": "os.system(\"git push\")", "command": "ls" }),
        ),
        ("ssh", json!({ "host": "h", "command": "ls" })),
        ("debug", json!({ "action": "evaluate", "expression": "x" })),
        ("browser", json!({ "action": "run" })),
        ("github", json!({ "op": "pr_push", "forceWithLease": true })),
        ("github", json!({ "op": "pr_create" })),
        ("lsp", json!({ "action": "request" })),
        ("a_tool_of_tomorrow", json!({})),
        (
            "write",
            json!({ "path": "proc://s", "content": "git push\n" }),
        ),
        ("write", json!({ "path": "xd://browser", "content": "{}" })),
        ("grep", json!({ "pattern": "KEY", "path": "src;.env" })),
        ("read", json!({ "path": "{src,.env}" })),
        (
            "edit",
            json!({ "path": "a", "edits": [{ "rename": ".env" }] }),
        ),
    ] {
        assert!(asks(tool, &input), "{tool} {input}");
    }
}

#[test]
fn a_turn_omp_goes_on_with_by_itself_is_not_over() {
    let mut t = ready();
    let turned = from(&mut t, &json!({ "type": "agent_end", "isTerminal": false }));
    assert_eq!(turned.events, Vec::<Value>::new());
    let turned = from(&mut t, &json!({ "type": "agent_end" }));
    assert_eq!(turned.events[0]["type"], "result");
}

#[test]
fn a_command_omp_answers_itself_ends_the_turn() {
    let answered = json!({ "type": "response", "command": "prompt", "success": true,
        "data": { "agentInvoked": false } });
    let failed = json!({ "type": "response", "command": "prompt", "success": false,
        "error": "hỏng" });
    let late = json!({ "type": "prompt_result", "status": "ok", "agentInvoked": false });
    for (frame, error) in [(&answered, false), (&failed, true), (&late, false)] {
        let turned = from(&mut ready(), frame);
        assert_eq!(turned.events[0]["type"], "result", "{frame}");
        assert_eq!(turned.events[0]["is_error"], error, "{frame}");
    }
    let turned = from(
        &mut ready(),
        &json!({ "type": "command_output", "text": "Model: x" }),
    );
    assert_eq!(
        turned.events[0]["message"]["content"][0]["text"],
        "Model: x"
    );
    // A command sent while a turn runs does not end that turn.
    let mut t = ready();
    from(&mut t, &json!({ "type": "agent_start" }));
    assert_eq!(from(&mut t, &answered).events, Vec::<Value>::new());
}

#[test]
fn a_stop_of_one_task_cancels_that_subagent() {
    let mut t = ready();
    let line = json!({ "type": "control_request", "request_id": "stop-7",
        "request": { "subtype": "stop_task", "task_id": "0-Scout" } });
    let sent: Value =
        serde_json::from_str(&t.turn_out(line.to_string()).unwrap_or_default()).unwrap_or_default();
    assert_eq!(
        sent,
        json!({ "type": "cancel_subagent", "id": "stop-7", "subagentId": "0-Scout" })
    );
    // omp says it could not: told like a refusal of Claude Code.
    for refused in [
        json!({ "type": "response", "id": "stop-7", "command": "cancel_subagent", "success": false, "error": "x" }),
        json!({ "type": "response", "id": "stop-7", "command": "cancel_subagent", "success": true, "data": { "cancelled": false } }),
    ] {
        let events = from(&mut t, &refused).events;
        assert_eq!(events[0]["type"], "control_response", "{refused}");
        assert_eq!(events[0]["response"]["subtype"], "error");
        assert_eq!(events[0]["response"]["request_id"], "stop-7");
    }
    let done = json!({ "type": "response", "id": "stop-7", "command": "cancel_subagent", "success": true, "data": { "cancelled": true } });
    assert_eq!(from(&mut t, &done).events, Vec::<Value>::new());
}

#[test]
fn a_command_omp_sent_to_the_background_is_told_as_one_that_runs_on() {
    let frame = |details: Value| {
        json!({ "type": "message_end", "message": { "role": "toolResult", "toolCallId": "t1",
            "content": [], "isError": false, "details": details } })
        .to_string()
    };
    let mut translator = Translator::default();
    let sent = json!({ "async": { "state": "running", "jobId": "b1" } });
    let turned = translator.turn_in(frame(sent).as_bytes());
    let more = &turned.events[0]["tool_use_result"];
    assert_eq!(more["backgroundTaskId"], "b1");
    let turned = translator.turn_in(frame(json!({})).as_bytes());
    assert!(turned.events[0].get("tool_use_result").is_none());
}
