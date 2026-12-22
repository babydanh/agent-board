//! Ports `server/__tests__/workItemModel.test.ts`, plus the file-format parity of
//! TC-WORKITEMS-FILES-01 against fixtures Node itself wrote (`fixtures/`).

use pa_protocol::messages::{
    HerdrAgentStatus, WorkItemAssignee, WorkItemAssigneeKind, WorkItemStatus, WorkItemVerdict,
};
use serde_json::{Value, json};

use super::dispatch_prompt::{DispatchPromptParts, compose_dispatch_prompt};
use super::graph::WORK_ITEM_ACCEPTANCE_MAX_CHARS;
use super::js::utf16_len;
use super::model::{
    AgentObservation, TextRefusal, assignee_key, can_cancel, can_follow_up, can_mark, can_reassign,
    empty_work_items_file, is_work_item_assignee, normalize_assignee, observe_herdr_status,
    observe_session_status, occupies_agent, parse_work_items_file, refuse_text,
    serialize_work_items_file, to_work_item,
};
use super::settings::squad_settings_default;

const AT: &str = "2026-05-01T08:00:00.000Z";
const ID_1: &str = "00000000-0000-4000-8000-000000000001";
const ID_2: &str = "00000000-0000-4000-8000-000000000002";
const ID_3: &str = "00000000-0000-4000-8000-000000000003";
const ID_4: &str = "00000000-0000-4000-8000-000000000004";

#[expect(clippy::needless_pass_by_value, reason = "callers pass json! literals")]
fn stored_raw(id: &str, overrides: Value) -> Value {
    let mut raw = json!({
        "id": id,
        "text": "Việc",
        "assignee": { "kind": "herdr", "paneId": "wA:p1" },
        "status": "queued",
        "sequence": 3,
        "createdAt": AT,
        "updatedAt": AT,
        "history": [{ "at": AT, "kind": "created" }],
    });
    for (key, value) in overrides.as_object().unwrap() {
        raw[key] = value.clone();
    }
    raw
}

fn prompt_for(text: &str) -> String {
    compose_dispatch_prompt(&DispatchPromptParts {
        text,
        ..DispatchPromptParts::default()
    })
}

fn parse(raw: &Value) -> super::model::ParsedWorkItems {
    parse_work_items_file(Some(raw))
}

// workItemModel.test.ts > work item status rules > maps herdr statuses: idle and done are free, blocked waits on the user, the rest is busy
#[test]
fn maps_herdr_statuses() {
    assert_eq!(
        observe_herdr_status(HerdrAgentStatus::Idle),
        AgentObservation::Free
    );
    assert_eq!(
        observe_herdr_status(HerdrAgentStatus::Done),
        AgentObservation::Free
    );
    assert_eq!(
        observe_herdr_status(HerdrAgentStatus::Blocked),
        AgentObservation::Blocked
    );
    assert_eq!(
        observe_herdr_status(HerdrAgentStatus::Working),
        AgentObservation::Busy
    );
    assert_eq!(
        observe_herdr_status(HerdrAgentStatus::Unknown),
        AgentObservation::Busy
    );
}

// ... > maps omp session statuses, leaving undecided ones alone and treating ended ones as gone
#[test]
fn maps_omp_session_statuses() {
    assert_eq!(observe_session_status("idle"), AgentObservation::Free);
    assert_eq!(
        observe_session_status("waiting_input"),
        AgentObservation::Blocked
    );
    assert_eq!(observe_session_status("busy"), AgentObservation::Busy);
    assert_eq!(observe_session_status("starting"), AgentObservation::Busy);
    assert_eq!(observe_session_status("parked"), AgentObservation::Unknown);
    assert_eq!(observe_session_status("pausing"), AgentObservation::Unknown);
    assert_eq!(observe_session_status("stopped"), AgentObservation::Gone);
    assert_eq!(observe_session_status("crashed"), AgentObservation::Gone);
    assert_eq!(observe_session_status("archived"), AgentObservation::Gone);
}

// ... > lets only running and needs_input items hold an agent
#[test]
fn only_running_and_needs_input_hold_an_agent() {
    assert!(occupies_agent(WorkItemStatus::Running));
    assert!(occupies_agent(WorkItemStatus::NeedsInput));
    assert!(!occupies_agent(WorkItemStatus::Review));
    assert!(!occupies_agent(WorkItemStatus::Queued));
}

// ... > allows follow-up from review, failed or waiting on the user, reassign from queued, review or failed
#[test]
fn allows_follow_up_reassign_and_cancel_from_the_right_states() {
    assert!(can_follow_up(WorkItemStatus::Review));
    assert!(can_follow_up(WorkItemStatus::Failed));
    assert!(can_follow_up(WorkItemStatus::NeedsInput));
    assert!(!can_follow_up(WorkItemStatus::Queued));
    assert!(!can_follow_up(WorkItemStatus::Running));
    assert!(can_reassign(WorkItemStatus::Queued));
    assert!(!can_reassign(WorkItemStatus::Running));
    assert!(can_cancel(WorkItemStatus::Queued));
    assert!(can_cancel(WorkItemStatus::Failed));
    assert!(can_cancel(WorkItemStatus::Done));
    assert!(!can_cancel(WorkItemStatus::Review));
    assert!(!can_cancel(WorkItemStatus::Running));
}

// ... > refuses a verdict on a done item or a repeated verdict
#[test]
fn refuses_a_verdict_on_a_done_item_or_a_repeat() {
    assert!(can_mark(WorkItemStatus::Review, WorkItemVerdict::Done));
    assert!(can_mark(WorkItemStatus::Failed, WorkItemVerdict::Done));
    assert!(!can_mark(WorkItemStatus::Done, WorkItemVerdict::Failed));
    assert!(!can_mark(WorkItemStatus::Failed, WorkItemVerdict::Failed));
}

// ... > refuses text that is blank or over the byte limit
#[test]
fn refuses_blank_or_oversize_text() {
    assert_eq!(refuse_text("  \n"), Some(TextRefusal::EmptyText));
    assert_eq!(refuse_text("việc"), None);
    assert_eq!(
        refuse_text(&"x".repeat(32 * 1024 + 1)),
        Some(TextRefusal::PromptTooLarge)
    );
}

// workItemModel.test.ts > work item assignees > accepts herdr panes, sessions and new sessions, and rejects anything else
#[test]
fn accepts_known_assignees_and_rejects_the_rest() {
    assert!(is_work_item_assignee(
        &json!({ "kind": "herdr", "paneId": "wA:p1" })
    ));
    assert!(!is_work_item_assignee(
        &json!({ "kind": "herdr", "paneId": "not a pane" })
    ));
    assert!(is_work_item_assignee(
        &json!({ "kind": "session", "sessionId": "s-1" })
    ));
    assert!(is_work_item_assignee(&json!({ "kind": "new-session" })));
    assert!(!is_work_item_assignee(&json!({ "kind": "queue" })));
    assert!(!is_work_item_assignee(&Value::Null));
}

// ... > keeps only the fields its kind uses, and keys queues by agent
#[test]
fn normalizes_assignees_and_keys_queues() {
    let messy = WorkItemAssignee {
        kind: WorkItemAssigneeKind::Herdr,
        pane_id: Some("wA:p1".to_owned()),
        session_id: Some("s-1".to_owned()),
    };
    let clean = WorkItemAssignee {
        kind: WorkItemAssigneeKind::Herdr,
        pane_id: Some("wA:p1".to_owned()),
        session_id: None,
    };
    assert_eq!(normalize_assignee(&messy), clean);
    assert_eq!(assignee_key(&clean), "herdr:wA:p1");
    let session = WorkItemAssignee {
        kind: WorkItemAssigneeKind::Session,
        pane_id: None,
        session_id: Some("s-1".to_owned()),
    };
    assert_eq!(assignee_key(&session), "session:s-1");
}

// workItemModel.test.ts > work item file parsing > reads a missing file as empty and not corrupt
#[test]
fn reads_a_missing_file_as_empty() {
    let parsed = parse_work_items_file(None);
    assert!(!parsed.corrupt);
    assert_eq!(parsed.dropped, 0);
    assert_eq!(parsed.file, empty_work_items_file());
    assert_eq!(parsed.file.revision, 0);
    assert_eq!(parsed.file.next_sequence, 0);
    assert!(parsed.file.items.is_empty() && parsed.file.roles.is_empty());
    assert_eq!(parsed.file.settings, squad_settings_default());
    assert!(parsed.file.squad_session_ids.is_empty() && parsed.file.squad_session_repos.is_empty());
    // JSON null reads like a missing file, as Node's parse(null) does.
    assert!(!parse(&Value::Null).corrupt);
}

// ... > keeps the repo of each listed squad session and drops the others
#[test]
fn keeps_the_repo_of_each_listed_squad_session() {
    let parsed = parse(&json!({
        "version": 1,
        "squadSessionIds": ["a", "b"],
        "squadSessionRepos": { "a": "/work/folder/app", "c": "/work/folder/other" },
    }));
    assert_eq!(
        parsed.file.squad_session_repos,
        vec![("a".to_owned(), "/work/folder/app".to_owned())]
    );
}

// ... > marks a file that is not an object or has another version as corrupt
#[test]
fn marks_a_non_object_or_other_version_as_corrupt() {
    assert!(parse(&json!("not json")).corrupt);
    assert!(parse(&json!({ "version": 2, "items": [] })).corrupt);
}

// ... > drops invalid and duplicate items and counts them, keeping valid ones in order
#[test]
fn drops_invalid_and_duplicate_items() {
    let good = stored_raw(ID_1, json!({ "sequence": 5 }));
    let parsed = parse(&json!({
        "version": 1,
        "revision": 9,
        "nextSequence": 2,
        "items": [good, good.clone(), stored_raw(ID_2, json!({ "status": "exploded" })), stored_raw(ID_3, json!({ "text": "  " }))],
        "roles": [{ "agent": { "kind": "herdr", "paneId": "wA:p1" }, "description": "x", "updatedAt": AT }],
    }));
    assert!(!parsed.corrupt);
    assert_eq!(parsed.dropped, 3);
    assert_eq!(
        parsed
            .file
            .items
            .iter()
            .map(|i| i.id.as_str())
            .collect::<Vec<_>>(),
        [ID_1]
    );
    assert_eq!(parsed.file.revision, 9);
    assert_eq!(parsed.file.next_sequence, 6);
    assert_eq!(parsed.file.roles.len(), 1);
}

// ... > drops a role note over the length limit
#[test]
fn drops_a_role_note_over_the_limit() {
    let parsed = parse(&json!({
        "version": 1,
        "items": [],
        "roles": [{ "agent": { "kind": "herdr", "paneId": "wA:p1" }, "description": "x".repeat(1001), "updatedAt": AT }],
    }));
    assert_eq!(parsed.file.roles.len(), 0);
    assert_eq!(parsed.dropped, 1);
}

// workItemModel.test.ts > work item wire shape > never exposes the owed prompt
#[test]
fn never_exposes_the_owed_prompt() {
    let parsed =
        parse(&json!({ "version": 1, "items": [stored_raw(ID_1, json!({}))], "roles": [] }));
    let stored = &parsed.file.items[0];
    assert_eq!(stored.pending_prompt, prompt_for("Việc"));
    let wire = serde_json::to_value(to_work_item(stored)).unwrap();
    assert!(wire.get("pendingPrompt").is_none());
}

// workItemModel.test.ts > work item priority, waits, and acceptance in stored files > reads an item saved before priorities and waits as P2 with no waits or criteria
#[test]
fn reads_an_old_item_as_p2_without_waits_or_criteria() {
    let parsed = parse(
        &json!({ "version": 1, "items": [stored_raw(ID_1, json!({ "text": "Cũ" }))], "roles": [] }),
    );
    assert_eq!(parsed.dropped, 0);
    let stored = &parsed.file.items[0];
    assert_eq!(stored.priority, 2);
    assert_eq!(stored.depends_on.len(), 0);
    assert_eq!(stored.pending_prompt, prompt_for("Cũ"));
    assert_eq!(stored.acceptance, None);
}

// ... > drops an item whose priority is outside P0 to P3
#[test]
fn drops_an_item_with_a_priority_outside_p0_to_p3() {
    let parsed = parse(
        &json!({ "version": 1, "items": [stored_raw(ID_1, json!({ "priority": 4 }))], "roles": [] }),
    );
    assert_eq!(parsed.file.items.len(), 0);
    assert_eq!(parsed.dropped, 1);
}

// ... > drops an item that waits on itself, or lists one wait twice
#[test]
fn drops_an_item_waiting_on_itself_or_twice() {
    let parsed = parse(&json!({
        "version": 1,
        "items": [
            stored_raw(ID_1, json!({ "dependsOn": [ID_1] })),
            stored_raw(ID_2, json!({ "dependsOn": [ID_1, ID_1] })),
        ],
        "roles": [],
    }));
    assert_eq!(parsed.file.items.len(), 0);
    assert_eq!(parsed.dropped, 2);
}

// ... > clears the first wait of a loop left by an older build, so the items can be sent
#[test]
fn clears_the_first_wait_of_an_old_loop() {
    let parsed = parse(&json!({
        "version": 1,
        "items": [
            stored_raw(ID_1, json!({ "sequence": 1, "dependsOn": [ID_2] })),
            stored_raw(ID_2, json!({ "sequence": 2, "dependsOn": [ID_1] })),
        ],
        "roles": [],
    }));
    assert_eq!(parsed.file.items[0].depends_on.len(), 0);
    assert_eq!(parsed.file.items[1].depends_on, [ID_1]);
    assert_eq!(parsed.dropped, 0);
}

// ... > keeps a wait on an item no longer on the board, with the #n it had
#[test]
fn keeps_a_wait_on_a_removed_item_with_its_sequence() {
    let parsed = parse(&json!({
        "version": 1,
        "items": [stored_raw(ID_1, json!({ "dependsOn": [ID_4], "waitSequences": { ID_4: 4 } }))],
        "roles": [],
    }));
    let stored = &parsed.file.items[0];
    assert_eq!(stored.depends_on, [ID_4]);
    assert_eq!(stored.wait_sequences, vec![(ID_4.to_owned(), 4)]);
}

// ... > clips criteria over the length limit and drops blank criteria
#[test]
fn clips_long_criteria_and_drops_blank_ones() {
    let parsed = parse(&json!({
        "version": 1,
        "items": [
            stored_raw(ID_1, json!({ "acceptance": "x".repeat(WORK_ITEM_ACCEPTANCE_MAX_CHARS + 50) })),
            stored_raw(ID_2, json!({ "acceptance": "   " })),
        ],
        "roles": [],
    }));
    assert_eq!(
        parsed.file.items[0].acceptance.as_deref().map(utf16_len),
        Some(WORK_ITEM_ACCEPTANCE_MAX_CHARS)
    );
    assert_eq!(parsed.file.items[1].acceptance, None);
}

// ... > sends the wire shape without the owed prompt or the wait #n map
#[test]
fn sends_the_wire_shape_without_server_fields() {
    let parsed = parse(
        &json!({ "version": 1, "items": [stored_raw(ID_1, json!({ "priority": 0 }))], "roles": [] }),
    );
    let wire = serde_json::to_value(to_work_item(&parsed.file.items[0])).unwrap();
    assert_eq!(wire["priority"], 0);
    assert_eq!(wire["dependsOn"], json!([]));
    assert!(wire.get("pendingPrompt").is_none());
    assert!(wire.get("waitSequences").is_none());
}

// TC-WORKITEMS-FILES-01: a file Node parsed and wrote reads back here and is written byte for byte
// as Node wrote it; the fixtures come from Node's own parseWorkItemsFile and JSON.stringify(_, null, 2).
#[test]
fn writes_what_node_writes_for_the_same_input() {
    let input: Value = serde_json::from_str(include_str!("fixtures/node_input.json")).unwrap();
    let expected = include_str!("fixtures/node_parsed.json");
    let parsed = parse(&input);
    assert_eq!(parsed.dropped, 0);
    assert!(!parsed.corrupt);
    assert_eq!(serialize_work_items_file(&parsed.file), expected);
    // And Node's output reads back to the same file.
    let again = parse(&serde_json::from_str(expected).unwrap());
    assert_eq!(again.file, parsed.file);
    assert_eq!(serialize_work_items_file(&again.file), expected);
}
