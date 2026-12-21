//! The company roles' correlated requests over the real bridge (`companyRuntime.ts` 2694-2862,
//! 3436-3467): the tool gate, the native child gate and the company tools.

use std::path::Path;

use serde_json::{Value, json};

use super::{Fixture, rpc_results, turns_of};
use crate::company::coordinator as co;

fn put(entity: &str, id: &str, value: &Value) -> Value {
    json!({ "entity": entity, "op": "put", "id": id, "value": value })
}

fn seed(f: &Fixture, changes: Vec<Value>) {
    let changes = changes
        .into_iter()
        .map(|c| serde_json::from_value(c).expect("change"))
        .collect();
    co::commit(&f.folder, changes).expect("seed");
}

pub(super) fn task(id: &str, contract: &str, status: &str) -> Value {
    json!({
        "id": id, "code": "PA-T0001", "contractId": contract, "phaseId": "p1", "title": "Trang chủ",
        "requirementIds": ["r1"], "dependsOn": [], "workstreamId": "ws-a",
        "readScopes": [], "writeScopes": [ { "path": "src", "kind": "directory", "operations": ["create", "modify"] } ],
        "sharedResources": [], "acceptance": ["ac1"], "executionMode": "session", "status": status,
        "attemptIds": [], "routeReason": "",
    })
}

pub(super) fn contract(id: &str, status: &str, tasks: &[Value]) -> Value {
    json!({
        "id": id, "code": "PA-C0001", "revision": 1, "promptIds": [], "requirements": [],
        "phases": [ { "id": "p1", "ordinal": 1, "title": "Một", "taskIds": [], "acceptanceIds": [] } ], "tasks": tasks,
        "assumptions": [], "decisions": [], "acceptance": [], "status": status,
    })
}

fn worker(id: &str, task: Option<&str>) -> Value {
    let mut session = json!({
        "id": id, "code": "S7", "name": "Nhân viên S7", "role": "worker", "workstreamId": "ws-a",
        "workspaceKey": "k", "requestedModel": "m", "runEpoch": 1, "status": "idle",
        "lastUsedAt": "2026-01-01T00:00:00.000Z",
    });
    if let Some(task) = task {
        session["activeTaskId"] = json!(task);
    }
    session
}

/// A worker session `id` on task `t1` (write scope `src`) of a running Contract. Ids are unique
/// per test: the fake extensions' turns are kept in one list.
fn worker_world(f: &Fixture, id: &str) {
    let t1 = task("t1", "c1", "running");
    seed(
        f,
        vec![
            put(
                "contract",
                "c1",
                &contract("c1", "running", std::slice::from_ref(&t1)),
            ),
            put("task", "t1", &t1),
            put("session", id, &worker(id, Some("t1"))),
        ],
    );
}

/// One turn of `session` that makes the extension send `method`; the answer it got.
async fn call(f: &Fixture, session: &str, method: &str, params: &Value) -> String {
    let before = rpc_results(f).len();
    let sent = f.sent.lock().expect("sent").len();
    let text = format!("@rpc {}", json!({ "method": method, "params": params }));
    f.folder
        .runs
        .dispatch(&f.folder, session, &text, "prompt", &[], Path::new(""))
        .await
        .expect("turn");
    f.until("rpc answered", |f| rpc_results(f).len() > before)
        .await;
    // The turn's end is read from its broadcast, not the live row: the scheduler may park the
    // session the moment it idles (to make room for the reviewer its verdict asked for).
    f.until("idle", |f| went_idle(f, session, sent)).await;
    rpc_results(f)[before].clone()
}

/// A state broadcast after the first `from` frames recorded `session` idle.
fn went_idle(f: &Fixture, session: &str, from: usize) -> bool {
    f.sent.lock().expect("sent").iter().skip(from).any(|frame| {
        frame["type"] == "companyStateChanged"
            && frame["changes"].as_array().is_some_and(|changes| {
                changes.iter().any(|c| {
                    c["entity"] == "session" && c["id"] == session && c["value"]["status"] == "idle"
                })
            })
    })
}

fn write_call(id: &str, path: &str) -> Value {
    json!({ "toolCallId": id, "toolName": "write", "input": { "path": path, "content": "x" } })
}

fn questions(f: &Fixture) -> Vec<Value> {
    f.folder
        .store()
        .state()
        .questions
        .values()
        .map(co::to_json)
        .collect()
}

// TC-ROLE-TOOL-01 (companyRuntime.ts:2694-2808): a worker writes inside its task's scope; a write
// outside raises one approval bound to the exact call and is refused meanwhile; asking again
// raises nothing new; the board's answer releases the call without a turn; a native child is
// judged as a read-only role.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_tool_gate_follows_the_policy_and_binds_approvals_to_the_call() {
    let f = Fixture::open("role-tool");
    let w = "w-tool";
    worker_world(&f, w);
    let inside = call(&f, w, "authorize_tool", &write_call("c1", "src/a.ts")).await;
    assert_eq!(
        inside,
        r#"rpc:{"allow":true,"reason":"Write is inside an approved scope."}"#
    );
    let outside = call(&f, w, "authorize_tool", &write_call("c2", "README.md")).await;
    let reason = "Đường dẫn nằm ngoài mọi phạm vi ghi đã duyệt; cần một bản Hợp đồng sửa đổi.";
    let waiting =
        format!(r#"rpc:{{"allow":false,"reason":"Waiting for the user to answer: {reason}"}}"#);
    assert_eq!(outside, waiting);
    f.until("approval recorded", |f| questions(f).len() == 1)
        .await;
    let question = questions(&f).remove(0);
    let digest = question["actionDigest"]
        .as_str()
        .expect("digest")
        .to_owned();
    assert_eq!(question["id"], format!("q_{}", &digest[..24]));
    assert_eq!(
        (
            &question["kind"],
            &question["title"],
            &question["taskId"],
            &question["nativeToolCallId"]
        ),
        (
            &json!("approval"),
            &json!("Duyệt write"),
            &json!("t1"),
            &json!("c2")
        )
    );
    assert_eq!(question["questions"][0]["question"], reason);
    assert_eq!(
        call(&f, w, "authorize_tool", &write_call("c2", "README.md")).await,
        waiting
    );
    assert_eq!(
        questions(&f).len(),
        1,
        "the same call raises no second question"
    );
    f.until("approval log", |f| {
        f.logged().contains("Chờ người dùng duyệt write")
    })
    .await;

    let turns = turns_of(w).len();
    let answer = json!({ "answer": {
        "requestId": "a1", "questionId": question["id"], "runEpoch": 1, "actionDigest": digest,
        "answers": { "approve": { "selectedIndices": [0], "isOther": false } },
    } });
    f.run("companyQuestionAnswer", answer)
        .await
        .expect("answer");
    f.until("answer log", |f| {
        f.logged().contains("Người dùng đã trả lời câu hỏi.")
    })
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(turns_of(w).len(), turns, "an answered approval is no turn");

    let mut child = write_call("c3", "src/a.ts");
    child["agentKind"] = json!("subagent");
    let refused = call(&f, w, "authorize_tool", &child).await;
    assert!(
        refused.starts_with(r#"rpc:{"allow":false,"reason":"#),
        "{refused}"
    );
    assert!(refused.contains("not approvable"), "{refused}");
}

// TC-ROLE-SUB-01 (companyRuntime.ts:2816-2862): only a task invocation; one lease per spawn key;
// the live runs and the admitted children share the four model calls.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_children_share_the_model_call_budget() {
    let f = Fixture::open("role-sub");
    let w = "w-sub";
    worker_world(&f, w);
    let spawn = |key: &str, kind: &str| json!({ "agent": "explore", "invocationKind": kind, "patterns": [], "spawnKey": key });
    let eval = call(&f, w, "authorize_subagent", &spawn("e", "eval")).await;
    assert!(
        eval.contains(r#""allow":false"#) && eval.contains("Only task invocations"),
        "{eval}"
    );
    for key in ["k1", "k2", "k3"] {
        let admitted = call(&f, w, "authorize_subagent", &spawn(key, "task")).await;
        assert_eq!(
            admitted,
            format!(
                r#"rpc:{{"allow":true,"note":"{key}","reason":"A read-only native child was admitted within the shared model-call budget."}}"#
            )
        );
    }
    let again = call(&f, w, "authorize_subagent", &spawn("k2", "task")).await;
    assert!(again.contains("already admitted"), "{again}");
    let full = call(&f, w, "authorize_subagent", &spawn("k4", "task")).await;
    assert_eq!(
        full,
        r#"rpc:{"allow":false,"reason":"No shared model-call capacity is free, so a native child spawn is refused."}"#
    );
}

// TC-ROLE-ASK-01 (companyRuntime.ts:3436-3467, 481-490, 3796-3819): a role asks the user through
// the board; an unknown payload field or a question with no option is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_role_asks_the_user_through_the_board() {
    let f = Fixture::open("role-ask");
    let w = "w-ask";
    worker_world(&f, w);
    let tool = |payload: Value| json!({ "toolCallId": "t", "toolName": "company_ask_user", "role": "worker", "payload": payload });
    let unknown = call(
        &f,
        w,
        "company_tool",
        &tool(json!({ "title": "T", "questions": [], "extra": 1 })),
    )
    .await;
    assert_eq!(unknown, r#"rpc:"company_payload_unknown_field""#);
    let bare = json!({ "title": "T", "questions": [ { "question": "Màu?", "options": [] } ] });
    assert_eq!(
        call(&f, w, "company_tool", &tool(bare)).await,
        r#"rpc:"company_payload_invalid""#
    );
    let asked = json!({ "title": "Chọn màu", "questions": [ { "id": "c", "question": "Màu?",
        "options": [ { "label": "Xanh", "description": "  " }, { "label": "Đỏ", "description": "nóng" } ] } ] });
    let answer = call(&f, w, "company_tool", &tool(asked)).await;
    let question = questions(&f).remove(0);
    assert_eq!(
        answer,
        format!(r#"rpc:{{"accepted":true,"questionId":{}}}"#, question["id"])
    );
    assert_eq!(
        (
            &question["kind"],
            &question["title"],
            &question["taskId"],
            &question["status"]
        ),
        (
            &json!("clarification"),
            &json!("Chọn màu"),
            &json!("t1"),
            &json!("pending")
        )
    );
    assert_eq!(
        question["questions"],
        json!([ { "id": "c", "question": "Màu?", "options": [ { "label": "Xanh" }, { "label": "Đỏ", "description": "nóng" } ] } ])
    );
}

fn sessions_of(f: &Fixture, role: &str) -> Vec<Value> {
    f.folder
        .store()
        .state()
        .sessions
        .values()
        .filter(|s| co::wire(&s.role) == role)
        .map(co::to_json)
        .collect()
}

// TC-COMPANY-APPROVE-01 (companyCoordinatorRuntime.ts:602-649, companyRuntime.ts:2082-2225):
// approving a Contract releases its runnable task to a Worker: the approval is durable, the task
// runs under one attempt in a minted worker session, and that session's real run gets the brief
// with the task's identity. Going idle frees the lock and starts nothing twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_approved_contract_starts_its_task_on_a_worker_run() {
    let f = Fixture::open("approve");
    let t1 = task("t1", "c1", "planned");
    seed(
        &f,
        vec![
            put(
                "contract",
                "c1",
                &contract("c1", "awaiting_approval", std::slice::from_ref(&t1)),
            ),
            put("task", "t1", &t1),
        ],
    );
    let decision = json!({ "contractId": "c1", "revision": 1, "decision": "approve" });
    f.run("companyContractDecision", decision)
        .await
        .expect("approve");
    assert_eq!(
        co::wire(&f.folder.store().state().contracts["c1"].status),
        "approved"
    );
    f.until("worker session", |f| sessions_of(f, "worker").len() == 1)
        .await;
    let worker = sessions_of(&f, "worker").remove(0);
    let id = worker["id"].as_str().expect("id").to_owned();
    f.until("worker turn", |_| !turns_of(&id).is_empty()).await;
    let state = co::to_json(f.folder.store().state());
    let task = &state["tasks"]["t1"];
    let attempt_id = task["attemptIds"][0].as_str().expect("attempt").to_owned();
    assert_eq!(
        (&task["status"], &task["sessionId"], &task["routeReason"]),
        (
            &json!("running"),
            &json!(id),
            &json!(format!(
                "đã được phân phối tới {}",
                worker["code"].as_str().unwrap_or_default()
            ))
        )
    );
    let attempt = &state["attempts"][&attempt_id];
    assert_eq!(
        (
            &attempt["taskId"],
            &attempt["sessionId"],
            &attempt["status"]
        ),
        (&json!("t1"), &json!(id), &json!("running"))
    );
    assert_eq!(f.session(&id)["activeTaskId"], "t1");
    let turn = turns_of(&id).remove(0);
    assert!(
        turn.starts_with("# Company rules\n"),
        "the role brief comes first: {turn}"
    );
    let instruction = format!(
        "Implement task PA-T0001 (task id t1, attempt id {attempt_id}): Trang chủ. Report the outcome with company_task_result."
    );
    assert!(turn.contains(&instruction), "{turn}");
    f.until("worker idle", |f| f.session(&id)["status"] == "idle")
        .await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let attempts = f.folder.store().state().tasks["t1"].attempt_ids.len();
    assert_eq!(attempts, 1, "a running task is not started twice");
    assert_eq!(turns_of(&id).len(), 1);
}

// TC-COMPANY-APPROVE-02 (companyRuntime.ts:2101-2126): a task that cannot start stops the pass;
// the task that failed and the tasks after it give back the locks and leases the plan granted, so
// they are planned again instead of waiting as already dispatched forever.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_that_cannot_start_leaks_no_lock() {
    let f = Fixture::open("approve-leak");
    let (mut t1, mut t2) = (task("t1", "c1", "planned"), task("t2", "c1", "planned"));
    t1["writeScopes"][0]["path"] = json!("src");
    t2["code"] = json!("PA-T0002");
    t2["writeScopes"][0]["path"] = json!("docs");
    let mut settings = co::to_json(&f.folder.store().state().settings);
    settings["roleProfiles"]
        .as_object_mut()
        .expect("profiles")
        .remove("worker");
    seed(
        &f,
        vec![
            put(
                "contract",
                "c1",
                &contract("c1", "awaiting_approval", &[t1.clone(), t2.clone()]),
            ),
            put("task", "t1", &t1),
            put("task", "t2", &t2),
            put("settings", "settings", &settings),
        ],
    );
    let decision = json!({ "contractId": "c1", "revision": 1, "decision": "approve" });
    f.run("companyContractDecision", decision)
        .await
        .expect("approve");
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(
        sessions_of(&f, "worker").len(),
        0,
        "no worker profile, no worker"
    );
    let mut live = f.folder.store().state().contracts["c1"].clone();
    live.tasks = vec![
        serde_json::from_value(t1).expect("t1"),
        serde_json::from_value(t2).expect("t2"),
    ];
    let plan = f
        .folder
        .runs
        .with_scheduler(&f.folder, |s| s.plan(&live, &[]));
    assert_eq!(plan.dispatch, ["t1", "t2"], "{:?}", plan.waiting);
}

// TC-COMPANY-APPROVE-03: after a restart no command has named the board's dist/ yet, so an idle
// run's dispatch pass starts nothing (it would resolve the extension against the process cwd).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_dispatch_before_a_command_names_the_dist_dir() {
    let f = Fixture::open("approve-dist");
    let t1 = task("t1", "c1", "planned");
    seed(
        &f,
        vec![
            put(
                "contract",
                "c1",
                &contract("c1", "approved", std::slice::from_ref(&t1)),
            ),
            put("task", "t1", &t1),
        ],
    );
    f.folder.runs.request_dispatch(None);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(sessions_of(&f, "worker").len(), 0);
    f.folder
        .runs
        .request_dispatch(Some(std::path::Path::new("dist")));
    f.until("worker session", |f| sessions_of(f, "worker").len() == 1)
        .await;
}

/// A proposal answering `prompt` (one requirement per fragment): one task in one phase, a required
/// command criterion bound to the discovered profile `frontend-unit`, an optional review one.
fn proposal(prompt: &Value) -> Value {
    let uuid = || crate::discovery::random_uuid().expect("uuid");
    let requirements: Vec<Value> = prompt["fragments"]
        .as_array()
        .expect("fragments")
        .iter()
        .map(|fragment| {
            json!({ "id": uuid(), "promptId": prompt["id"], "fragmentIds": [fragment["id"]],
                                "text": "Render the standings.", "kind": "goal", "status": "planned" })
        })
        .collect();
    let all: Vec<Value> = requirements.iter().map(|r| r["id"].clone()).collect();
    let (command, review, task, phase) = (uuid(), uuid(), uuid(), uuid());
    json!({
        "title": "Team standings",
        "requirements": requirements,
        "phases": [ { "id": phase, "title": "Standings", "ordinal": 0, "taskIds": [], "acceptanceIds": [] } ],
        "tasks": [ { "id": task, "phaseId": phase, "title": "Implement standings", "requirementIds": all,
                     "dependsOn": [], "workstreamId": "frontend",
                     "readScopes": [ { "path": "src", "kind": "directory", "operations": ["read", "list", "search"] } ],
                     "writeScopes": [ { "path": "src/standings.tsx", "kind": "file", "operations": ["create", "modify"] } ],
                     "sharedResources": [], "acceptance": [command, review], "executionMode": "session",
                     "routeReason": "One independent UI slice." } ],
        "assumptions": [], "decisions": [],
        "acceptance": [
            { "id": command, "requirementIds": [all[0]], "description": "The focused unit tests pass.", "kind": "command", "required": true },
            { "id": review, "requirementIds": [all[all.len() - 1]], "description": "Reviewed.", "kind": "review", "required": false },
        ],
        "verificationProfiles": { command: "frontend-unit" },
    })
}

/// The workspace's discovered profile `frontend-unit`.
fn discover_profile(f: &Fixture) {
    let mut settings = co::to_json(&f.folder.store().state().settings);
    settings["verificationProfiles"] = json!({ "frontend-unit": {
        "id": "frontend-unit", "criterionIds": [],
        "commands": [ { "id": "unit", "executable": "npm", "argv": ["test"], "cwd": "server", "timeoutSeconds": 600 } ],
        "prerequisites": [], "outputScopes": [] } });
    seed(f, vec![put("settings", "settings", &settings)]);
}

// TC-CONTRACT-SUBMIT-01 (companyRuntime.ts:2903-2928, companyCoordinatorRuntime.ts:333-353,541-588,
// contractDraft.ts:281-397): the Director's draft is committed with server-owned codes, derived
// phase membership and the discovered profile bound to its criterion; the Advisor gets the draft;
// a second submit for the same prompt is the next revision of the same Contract.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_director_draft_is_committed_and_reviewed_by_the_advisor() {
    let f = Fixture::open("contract-submit");
    discover_profile(&f);
    let replies = f
        .run(
            "companyPromptSubmit",
            super::company_prompt("Render team standings.\n\nRank by points.", "prompt", None),
        )
        .await
        .expect("submit");
    let director = replies[0]["sessionId"].as_str().expect("routed").to_owned();
    f.until("idle", |f| f.session(&director)["status"] == "idle")
        .await;
    let prompt = co::to_json(
        f.folder
            .store()
            .state()
            .prompts
            .values()
            .next()
            .expect("prompt"),
    );
    let tool = |payload: Value| json!({ "toolCallId": "t", "toolName": "company_submit_contract", "role": "director", "payload": payload });
    assert_eq!(
        call(
            &f,
            &director,
            "company_tool",
            &tool(json!({ "contract": {}, "x": 1 }))
        )
        .await,
        r#"rpc:"company_payload_unknown_field""#
    );
    assert_eq!(
        call(
            &f,
            &director,
            "company_tool",
            &tool(json!({ "contract": { "tasks": [] } }))
        )
        .await,
        r#"rpc:"company_payload_invalid""#
    );
    let first = proposal(&prompt);
    let answer = call(
        &f,
        &director,
        "company_tool",
        &tool(json!({ "contract": first })),
    )
    .await;
    assert_eq!(answer, r#"rpc:{"accepted":true}"#);
    let state = co::to_json(f.folder.store().state());
    let contracts: Vec<&Value> = state["contracts"]
        .as_object()
        .expect("contracts")
        .values()
        .collect();
    assert_eq!(contracts.len(), 1);
    let contract = contracts[0].clone();
    let command = first["acceptance"][0]["id"].clone();
    assert_eq!(
        (
            &contract["code"],
            &contract["revision"],
            &contract["status"],
            &contract["promptIds"]
        ),
        (
            &json!("PA-C0001"),
            &json!(1),
            &json!("architecture_review"),
            &json!([prompt["id"]])
        )
    );
    assert_eq!(contract["tasks"][0]["code"], "PA-T0001");
    assert_eq!(contract["tasks"][0]["status"], "planned");
    assert_eq!(
        contract["phases"][0]["taskIds"],
        json!([first["tasks"][0]["id"]])
    );
    assert_eq!(
        contract["phases"][0]["acceptanceIds"],
        first["tasks"][0]["acceptance"]
    );
    let bound = &state["settings"]["verificationProfiles"][command.as_str().expect("id")];
    assert_eq!(
        (&bound["id"], &bound["criterionIds"]),
        (&command, &json!([command]))
    );
    assert_eq!(
        bound["commands"][0]["argv"],
        json!(["test"]),
        "the command comes from discovery"
    );
    assert_eq!(
        (&state["counters"]["contract"], &state["counters"]["task"]),
        (&json!(1), &json!(1))
    );

    the_advisor_reads_the_draft(&f, &contract).await;
    a_resubmit_is_the_next_revision(&f, &director, &prompt, &contract).await;
}
/// TC-CONTRACT-SUBMIT-01: the Advisor's first turn carries the draft under review.
async fn the_advisor_reads_the_draft(f: &Fixture, contract: &Value) {
    f.until("advisor session", |f| sessions_of(f, "advisor").len() == 1)
        .await;
    let advisor = sessions_of(f, "advisor").remove(0);
    let advisor_id = advisor["id"].as_str().expect("id").to_owned();
    f.until("advisor turn", |_| !turns_of(&advisor_id).is_empty())
        .await;
    let turn = turns_of(&advisor_id).remove(0);
    let head = format!(
        "Contract PA-C0001, id {}, revision 1. Review this Contract and record the verdict with company_architecture_review.\n\nThe draft under review:\n{{\"title\":\"Team standings\"",
        contract["id"].as_str().expect("id")
    );
    assert!(turn.contains(&head), "{turn}");
    assert!(
        !turn.contains("\"attemptIds\""),
        "a task travels without its attempts: {turn}"
    );
    f.until("advisor idle", |f| {
        f.session(&advisor_id)["status"] == "idle"
    })
    .await;
}

/// The second half of TC-CONTRACT-SUBMIT-01: a resubmit for the same prompt revises the Contract.
async fn a_resubmit_is_the_next_revision(
    f: &Fixture,
    director: &str,
    prompt: &Value,
    contract: &Value,
) {
    let tool = |payload: Value| json!({ "toolCallId": "t", "toolName": "company_submit_contract", "role": "director", "payload": payload });
    let again = call(
        f,
        director,
        "company_tool",
        &tool(json!({ "contract": proposal(prompt) })),
    )
    .await;
    assert_eq!(again, r#"rpc:{"accepted":true}"#);
    let state = co::to_json(f.folder.store().state());
    let revised = &state["contracts"][contract["id"].as_str().expect("id")];
    assert_eq!(
        (&revised["code"], &revised["revision"]),
        (&json!("PA-C0001"), &json!(2))
    );
    assert_eq!(revised["tasks"][0]["code"], "PA-T0002", "fresh task codes");
    assert_eq!(
        state["tasks"].as_object().expect("tasks").len(),
        1,
        "the old task is removed"
    );
    assert_eq!(
        (&state["counters"]["contract"], &state["counters"]["task"]),
        (&json!(1), &json!(2))
    );
}

// TC-CONTRACT-SUBMIT-02 (contractDraft.ts:100-123, companyCoordinatorRuntime.ts:548-555): ids that
// are not UUIDs, and a session that is not a Director, are refused with nothing written.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_draft_with_bad_ids_or_from_another_role_is_refused() {
    let f = Fixture::open("contract-refused");
    let replies = f
        .run(
            "companyPromptSubmit",
            super::company_prompt("Một việc.", "prompt", None),
        )
        .await
        .expect("submit");
    let director = replies[0]["sessionId"].as_str().expect("routed").to_owned();
    f.until("idle", |f| f.session(&director)["status"] == "idle")
        .await;
    let prompt = co::to_json(
        f.folder
            .store()
            .state()
            .prompts
            .values()
            .next()
            .expect("prompt"),
    );
    let mut bad = proposal(&prompt);
    bad["requirements"][0]["id"] = json!("r1");
    let tool = |payload: Value| json!({ "toolCallId": "t", "toolName": "company_submit_contract", "role": "director", "payload": payload });
    assert_eq!(
        call(
            &f,
            &director,
            "company_tool",
            &tool(json!({ "contract": bad }))
        )
        .await,
        r#"rpc:"contract_draft_id_invalid""#
    );
    let w = "w-contract";
    worker_world(&f, w);
    // The bridge refuses a Director tool from a worker run before the coordinator would.
    assert_eq!(
        call(
            &f,
            w,
            "company_tool",
            &tool(json!({ "contract": proposal(&prompt) }))
        )
        .await,
        r#"rpc:"omp_bridge_role_mismatch""#
    );
    assert!(f.folder.store().state().contracts.contains_key("c1"));
    assert_eq!(
        f.folder.store().state().contracts.len(),
        1,
        "no draft was written"
    );
}

/// A Contract `c1` (requirement `R`) in architecture review for prompt `p1` of Director `d`, and
/// an Advisor session `a`. Ids are unique per test (the fake extensions share one turn list).
fn review_world(f: &Fixture, d: &str, a: &str) {
    let mut c1 = contract("c1", "architecture_review", &[]);
    c1["promptIds"] = json!(["p1"]);
    c1["requirements"] = json!([ { "id": REQ, "promptId": "p1", "fragmentIds": [], "text": "Trang chủ",
                                   "kind": "goal", "status": "planned" } ]);
    let prompt = json!({ "id": "p1", "rawTextArtifactId": "x", "preview": "Trang chủ",
                         "createdAt": "2026-01-01T00:00:00.000Z", "fragments": [], "targetSessionId": d });
    let session = |id: &str, role: &str, code: &str| {
        let mut s = worker(id, None);
        s["role"] = json!(role);
        s["code"] = json!(code);
        s
    };
    seed(
        f,
        vec![
            put("contract", "c1", &c1),
            put("prompt", "p1", &prompt),
            put("session", d, &session(d, "director", "S1")),
            put("session", a, &session(a, "advisor", "S2")),
        ],
    );
}

const REQ: &str = "0b9c7a52-5b35-4b52-9d1c-2f6a4c3a8e11";

fn review(verdict: &str, severity: &str) -> Value {
    json!({ "toolCallId": "t", "toolName": "company_architecture_review", "role": "advisor", "payload": {
        "contractId": "c1", "revision": 1, "verdict": verdict, "advisorNotes": ["ổn"],
        "issues": [ { "severity": severity, "message": "Thêm kiểm thử", "requirementIds": [REQ], "evidence": ["thiếu test"] } ] } })
}

// TC-ARCH-REVIEW-01 (companyRuntime.ts:2947-3006, companyCoordinatorRuntime.ts:651-697,
// contractWorkflow.ts:28-121): a blocking review is recorded, keeps the draft in review and sends
// the findings back to its Director as a follow-up; a second review of the revision is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_blocking_review_goes_back_to_the_director() {
    let f = Fixture::open("arch-review");
    let (d, a) = ("d-review", "a-review");
    review_world(&f, d, a);
    let mut bad = review("maybe", "P1");
    bad["payload"]["verdict"] = json!("maybe");
    assert_eq!(
        call(&f, a, "company_tool", &bad).await,
        r#"rpc:"company_payload_invalid""#
    );
    let answer = call(&f, a, "company_tool", &review("changes_requested", "P1")).await;
    assert_eq!(answer, r#"rpc:{"accepted":true}"#);
    let c1 = co::to_json(&f.folder.store().state().contracts["c1"]);
    assert_eq!(c1["status"], "architecture_review");
    assert_eq!(
        c1["architectureReviews"][0]["issues"][0],
        json!({ "severity": "P1", "requirementIds": [REQ], "evidence": ["thiếu test"], "fix": "Thêm kiểm thử" })
    );
    f.until("director turn", |_| !turns_of(d).is_empty()).await;
    assert_eq!(
        turns_of(d)[0],
        format!(
            "The Advisor asked for changes to Contract PA-C0001 revision 1:\n- P1 [{REQ}] Thêm kiểm thử\nFix these and submit the whole Contract again with company_submit_contract; it becomes the next revision of the same Contract."
        )
    );
    f.until("director idle", |f| f.session(d)["status"] == "idle")
        .await;
    assert_eq!(
        call(&f, a, "company_tool", &review("changes_requested", "P1")).await,
        r#"rpc:"contract_review_duplicate""#
    );
}

// TC-ARCH-REVIEW-02 (contractWorkflow.ts:56-65,114-120): an approval may not carry a P0/P1 finding;
// a review with only minor findings sends the draft to the user, and its Director hears nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_minor_review_sends_the_draft_to_the_user() {
    let f = Fixture::open("arch-approve");
    let (d, a) = ("d-approve", "a-approve");
    review_world(&f, d, a);
    assert_eq!(
        call(&f, a, "company_tool", &review("approve", "P0")).await,
        r#"rpc:"contract_review_invalid""#
    );
    assert_eq!(
        call(&f, a, "company_tool", &review("approve", "P2")).await,
        r#"rpc:{"accepted":true}"#
    );
    assert_eq!(
        co::wire(&f.folder.store().state().contracts["c1"].status),
        "awaiting_approval"
    );
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(turns_of(d).is_empty(), "no follow-up for an approved draft");
}

/// Worker `w` on task `t1` with its running attempt `a1`.
fn attempt_world(f: &Fixture, w: &str) {
    worker_world(f, w);
    let mut t1 = task("t1", "c1", "running");
    t1["attemptIds"] = json!(["a1"]);
    let attempt = json!({ "id": "a1", "taskId": "t1", "sessionId": w, "runEpoch": 1,
                          "startedAt": "2026-01-01T00:00:00.000Z", "status": "running",
                          "changes": [], "evidenceIds": [] });
    seed(
        f,
        vec![put("task", "t1", &t1), put("attempt", "a1", &attempt)],
    );
}

fn result_call(path: &str) -> Value {
    json!({ "toolCallId": "t", "toolName": "company_task_result", "role": "worker", "payload": {
        "taskId": "t1", "attemptId": "a1", "summary": "xong",
        "changes": [ { "path": path, "kind": "create", "summary": "thêm trang" } ] } })
}

// TC-TASK-RESULT-01 (companyRuntime.ts:3011-3108, companyCoordinatorRuntime.ts:753-841,
// 1094-1147): a change outside the task's scope or the workspace is refused; a result moves the
// task to verifying, frees the Worker's assignment and sends the attempt to a QA session bound to
// the task; the Worker can no longer report on it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_worker_result_is_recorded_and_goes_to_qa() {
    let f = Fixture::open("task-result");
    let w = "w-result";
    attempt_world(&f, w);
    assert_eq!(
        call(&f, w, "company_tool", &result_call("README.md")).await,
        r#"rpc:"change_outside_write_scope""#
    );
    assert_eq!(
        call(&f, w, "company_tool", &result_call("../x.ts")).await,
        r#"rpc:"change_path_outside_workspace""#
    );
    let answer = call(&f, w, "company_tool", &result_call("src/a.ts")).await;
    assert!(
        answer.starts_with(r#"rpc:{"accepted":true,"revision":"#)
            && answer.ends_with(r#","taskStatus":"verifying"}"#),
        "{answer}"
    );
    let state = co::to_json(f.folder.store().state());
    assert_eq!(state["tasks"]["t1"]["status"], "verifying");
    assert_eq!(state["attempts"]["a1"]["changes"][0]["path"], "src/a.ts");
    assert!(state["sessions"][w].get("activeTaskId").is_none());
    f.until("qa turn", |f| {
        sessions_of(f, "qa")
            .iter()
            .any(|s| !turns_of(s["id"].as_str().unwrap_or_default()).is_empty())
    })
    .await;
    let qa = sessions_of(&f, "qa")[0].clone();
    assert_eq!(qa["activeTaskId"], "t1");
    let turn = &turns_of(qa["id"].as_str().unwrap_or_default())[0];
    assert!(
        turn.contains("Contract PA-C0001, id c1, revision 1. Verify task PA-T0001 (task id t1, attempt id a1). No command proves these criteria: read the files the task changed and judge them against the criteria yourself. Criteria: ac1. Submit the verdict with company_qa_result."),
        "{turn}"
    );
    assert_eq!(
        call(&f, w, "company_tool", &result_call("src/a.ts")).await,
        r#"rpc:"task_not_active_for_session""#
    );
}

/// `attempt_world` once the Worker reported: task `t1` verifying (attempts `attempts`, the
/// last one live), and a QA session `q` reviewing it. `worker` is the task's Worker.
fn review_task_world(f: &Fixture, w: &str, q: &str, attempts: &[&str]) {
    attempt_world(f, w);
    let mut t1 = task("t1", "c1", "verifying");
    t1["attemptIds"] = json!(attempts);
    t1["sessionId"] = json!(w);
    let mut changes = Vec::new();
    for id in attempts {
        let attempt = json!({ "id": id, "taskId": "t1", "sessionId": w, "runEpoch": 1,
                              "startedAt": "2026-01-01T00:00:00.000Z", "status": "running",
                              "changes": [ { "path": "src/a.ts", "kind": "create", "summary": "x" } ],
                              "evidenceIds": [] });
        changes.push(put("attempt", id, &attempt));
    }
    let mut qa = worker(q, Some("t1"));
    qa["role"] = json!("qa");
    qa["code"] = json!("S8");
    changes.extend([put("task", "t1", &t1), put("session", q, &qa)]);
    seed(f, changes);
}

fn verdict_call(verdict: &str, attempt: &str) -> Value {
    json!({ "toolCallId": "t", "toolName": "company_qa_result", "role": "qa", "payload": {
        "taskId": "t1", "attemptId": attempt, "verdict": verdict, "notes": ["thiếu test"] } })
}

// TC-REVIEW-RESULT-01 (companyRuntime.ts:3166-3240, 3297-3388; companyCoordinatorRuntime.ts:
// 963-1041): a QA pass needs the server's own evidence; a fail closes the attempt, frees QA and
// sends the same live Worker a repair on a new attempt; QA can no longer judge the task.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_review_goes_back_to_the_worker() {
    let f = Fixture::open("qa-repair");
    let (w, q) = ("w-repair", "q-repair");
    review_task_world(&f, w, q, &["a1"]);
    // The Worker's run is live (the repair goes to the same session).
    call(
        &f,
        w,
        "company_tool",
        &json!({ "toolCallId": "t", "toolName": "company_report",
                                          "role": "worker", "payload": {} }),
    )
    .await;
    assert_eq!(
        call(&f, q, "company_tool", &verdict_call("maybe", "a1")).await,
        r#"rpc:"company_payload_invalid""#
    );
    assert_eq!(
        call(&f, q, "company_tool", &verdict_call("pass", "a1")).await,
        r#"rpc:"qa_evidence_incomplete""#
    );
    let answer = call(&f, q, "company_tool", &verdict_call("fail", "a1")).await;
    assert!(
        answer.starts_with(r#"rpc:{"accepted":true,"revision":"#),
        "{answer}"
    );
    let state = co::to_json(f.folder.store().state());
    assert_eq!(state["attempts"]["a1"]["status"], "failed");
    assert_eq!(
        state["attempts"]["a1"]["qaVerdict"]["notes"],
        json!(["thiếu test"])
    );
    assert!(state["sessions"][q].get("activeTaskId").is_none());
    // The fixture's Worker answers its repair turn at once, and that turn's idle gives the task
    // back to the scheduler, which starts it again (Node's onRunIdle + drainDispatch): by now the
    // task may read `running`. What the repair committed is the broadcast that put it.
    let committed = f
        .frames("companyStateChanged")
        .iter()
        .flat_map(|frame| frame["changes"].as_array().cloned().unwrap_or_default())
        .filter(|change| change["entity"] == "task" && change["id"] == "t1")
        .map(|change| change["value"].clone())
        .find(|task| {
            task["status"] == "changes_requested"
                && task["attemptIds"]
                    .as_array()
                    .is_some_and(|ids| ids.len() == 2)
        })
        .expect("the repair's task commit");
    let t1 = &committed;
    assert_eq!(t1["routeReason"], "được QA yêu cầu sửa chữa");
    let a2 = t1["attemptIds"][1]
        .as_str()
        .expect("repair attempt")
        .to_owned();
    assert_eq!(state["attempts"][&a2]["sessionId"], w);
    assert_eq!(state["attempts"][&a2]["status"], "running");
    f.until("repair turn", |_| turns_of(w).len() >= 2).await;
    assert_eq!(
        turns_of(w)[1],
        format!(
            "The reviewers asked for changes on PA-T0001 (task id t1, attempt id {a2}). Repair the work inside the same write scopes and report again with company_task_result."
        )
    );
    assert_eq!(
        call(&f, q, "company_tool", &verdict_call("fail", &a2)).await,
        r#"rpc:"task_not_active_for_session""#
    );
}

// TC-REVIEW-RESULT-02 (companyRuntime.ts:3304-3327): the third failed attempt fails the task.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_last_failed_repair_fails_the_task() {
    let f = Fixture::open("qa-exhausted");
    let (w, q) = ("w-exhausted", "q-exhausted");
    review_task_world(&f, w, q, &["a1", "a2", "a3"]);
    let answer = call(&f, q, "company_tool", &verdict_call("fail", "a3")).await;
    assert!(answer.starts_with(r#"rpc:{"accepted":true,"#), "{answer}");
    let t1 = co::to_json(&f.folder.store().state().tasks["t1"]);
    assert_eq!(t1["status"], "failed");
    assert_eq!(t1["routeReason"], "đã hết 3 lần thử sửa chữa");
    assert!(turns_of(w).is_empty(), "no repair for an exhausted task");
}

/// `review_task_world` with criterion `ac1` required and proven: the profile `unit` binds
/// command `cmd-1` to it, and attempt `a1` carries its evidence `e1`, which exited 0.
fn proven_world(f: &Fixture, w: &str, q: &str) {
    review_task_world(f, w, q, &["a1"]);
    let state = co::to_json(f.folder.store().state());
    let mut contract = state["contracts"]["c1"].clone();
    contract["acceptance"] = json!([{ "id": "ac1", "requirementIds": ["r1"], "description": "tests pass",
                                      "kind": "command", "required": true }]);
    let command = json!({ "id": "cmd-1", "executable": "npm", "argv": ["test"], "cwd": ".", "timeoutSeconds": 600 });
    let mut settings = state["settings"].clone();
    settings["verificationProfiles"] = json!({ "unit": { "id": "unit", "criterionIds": ["ac1"],
        "commands": [command], "prerequisites": [], "outputScopes": [] } });
    let evidence = json!({ "id": "e1", "command": command, "startedAt": "2026-01-01T00:00:01.000Z",
                           "endedAt": "2026-01-01T00:00:09.000Z", "exitCode": 0, "criterionIds": ["ac1"] });
    let mut attempt = state["attempts"]["a1"].clone();
    attempt["evidenceIds"] = json!(["e1"]);
    seed(
        f,
        vec![
            put("contract", "c1", &contract),
            put("settings", "settings", &settings),
            put("evidence", "e1", &evidence),
            put("attempt", "a1", &attempt),
        ],
    );
}

fn pass_call(tool: &str, role: &str) -> Value {
    json!({ "toolCallId": "t", "toolName": tool, "role": role, "payload": {
        "taskId": "t1", "attemptId": "a1", "verdict": "pass", "criterionIds": ["ac1"],
        "evidenceIds": ["e1"], "notes": [] } })
}

/// The id of the first `role` session that got a turn.
fn first_with_turn(f: &Fixture, role: &str) -> Option<String> {
    sessions_of(f, role)
        .iter()
        .filter_map(|s| s["id"].as_str().map(str::to_owned))
        .find(|id| !turns_of(id).is_empty())
}

/// QA passes the proven attempt, then the Judge it hands the task to passes it: the Judge's id.
async fn judged_done(f: &Fixture, w: &str, q: &str) -> String {
    proven_world(f, w, q);
    let answer = call(f, q, "company_tool", &pass_call("company_qa_result", "qa")).await;
    assert!(
        answer.starts_with(r#"rpc:{"accepted":true,"revision":"#)
            && answer.ends_with(r#","taskStatus":"verifying"}"#),
        "{answer}"
    );
    let state = co::to_json(f.folder.store().state());
    assert_eq!(state["attempts"]["a1"]["qaVerdict"]["verdict"], "pass");
    assert_eq!(
        state["attempts"]["a1"]["status"], "running",
        "a QA pass does not close the attempt"
    );
    assert!(state["sessions"][q].get("activeTaskId").is_none());
    f.until("judge turn", |f| first_with_turn(f, "judge").is_some())
        .await;
    let judge = first_with_turn(f, "judge").expect("judge");
    assert_eq!(f.session(&judge)["activeTaskId"], "t1");
    let turn = &turns_of(&judge)[0];
    assert!(
        turn.contains("Contract PA-C0001, id c1, revision 1. Judge task PA-T0001 (task id t1, attempt id a1). Evidence: e1. Criteria: ac1. Submit both with the verdict to company_judge_result."),
        "{turn}"
    );
    f.until("judge idle", |f| f.session(&judge)["status"] == "idle")
        .await;
    let answer = call(
        f,
        &judge,
        "company_tool",
        &pass_call("company_judge_result", "judge"),
    )
    .await;
    assert!(
        answer.starts_with(r#"rpc:{"accepted":true,"revision":"#)
            && answer.ends_with(r#","taskStatus":"done"}"#),
        "{answer}"
    );
    judge
}

// TC-REVIEW-PASS-01 (companyRuntime.ts:3166-3263, 3242-3280; companyCoordinatorRuntime.ts:
// 963-1041; recordQaVerdict/recordJudgeVerdict): a QA pass backed by the attempt's own passing
// evidence keeps the task verifying and hands it to a Judge bound to the task; the Judge's pass
// closes the attempt, marks the task done and frees the Judge.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_qa_pass_goes_to_the_judge_and_its_pass_closes_the_task() {
    let f = Fixture::open("review-pass");
    let judge = judged_done(&f, "w-pass", "q-pass").await;
    let state = co::to_json(f.folder.store().state());
    assert_eq!(state["tasks"]["t1"]["status"], "done");
    assert_eq!(state["attempts"]["a1"]["status"], "passed");
    assert_eq!(state["attempts"]["a1"]["judgeVerdict"]["verdict"], "pass");
    assert!(state["sessions"][&judge].get("activeTaskId").is_none());
}

// TC-REVIEW-PASS-02 (companyRuntime.ts:3236-3243, 3388-3397 maybePublishReport): once the last task
// of the Contract is done, a Judge is asked for the final report. The task rows decide, not the
// Contract's embedded copies, which keep the status the Contract was approved with (deliberate
// deviation: Node 3391 reads the copies and never asks; 2111-2118 already reads `state.tasks`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_last_done_task_asks_a_judge_for_the_report() {
    let f = Fixture::open("review-report");
    judged_done(&f, "w-report", "q-report").await;
    let asked = "Every task in PA-C0001 is done. Publish the final report with company_report.";
    f.until("report turn", |f| {
        sessions_of(f, "judge").iter().any(|s| {
            turns_of(s["id"].as_str().unwrap_or_default())
                .iter()
                .any(|t| t.contains(asked))
        })
    })
    .await;
}

// TC-REVIEW-REPORT-QUEUE-01 (companyRuntime.ts:3388-3397, 3114-3131): the report request waits for
// a Judge like any reviewer dispatch. When the only Judge is still in the turn that passed the
// last task and no live runner slot is free, an idle run is parked to make room (or the request
// is queued, TC-REVIEW-REPORT-QUEUE-02) instead of being dropped (deliberate deviation: Node's
// maybePublishReport uses dispatchReviewer and drops it).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_report_request_waits_for_a_judge() {
    let f = Fixture::open("review-report-queue");
    // Two busy sessions hold live runner slots; with the Worker, QA and the Judge's own run every
    // slot is taken when the Judge passes the task.
    let fillers: Vec<Value> = (1..=2)
        .map(|i| {
            let id = format!("busy-report-{i}");
            let mut session = worker(&id, None);
            session["status"] = json!("busy");
            session["code"] = json!(format!("S{}", 40 + i));
            put("session", &id, &session)
        })
        .collect();
    seed(&f, fillers);
    judged_done(&f, "w-report-q", "q-report-q").await;
    let asked = "Every task in PA-C0001 is done. Publish the final report with company_report.";
    f.until("report turn", |f| {
        sessions_of(f, "judge").iter().any(|s| {
            turns_of(s["id"].as_str().unwrap_or_default())
                .iter()
                .any(|t| t.contains(asked))
        })
    })
    .await;
}

// TC-REVIEW-REPORT-QUEUE-02: a queued report request goes out on the next drain: a Judge (the pool
// picks or mints it) is asked for the report, and the queue empties.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_queued_report_request_goes_out_on_the_next_drain() {
    let f = Fixture::open("review-report-drain");
    let j = "j-report-drain";
    let mut judge = worker(j, None);
    judge["role"] = json!("judge");
    judge["code"] = json!("S9");
    seed(
        &f,
        vec![
            put(
                "contract",
                "c1",
                &contract("c1", "running", &[task("t1", "c1", "running")]),
            ),
            put("task", "t1", &task("t1", "c1", "done")),
            put("session", j, &judge),
        ],
    );
    let pending = crate::company::results::PendingReviewer {
        role: "report",
        task_id: "t1".to_owned(),
        attempt_id: "a1".to_owned(),
    };
    f.folder.runs.queue_reviewer(pending);
    crate::company::results::drain_pending(&f.folder).await;
    assert_eq!(f.folder.runs.next_reviewer(), None);
    let asked = "Every task in PA-C0001 is done. Publish the final report with company_report.";
    f.until("report turn", |f| {
        sessions_of(f, "judge").iter().any(|s| {
            turns_of(s["id"].as_str().unwrap_or_default())
                .iter()
                .any(|t| t.contains(asked))
        })
    })
    .await;
}

/// The judge turns, across every Judge session, that asked for the final report.
fn report_asks(f: &Fixture) -> usize {
    let asked = "Every task in PA-C0001 is done. Publish the final report with company_report.";
    sessions_of(f, "judge")
        .iter()
        .map(|s| {
            turns_of(s["id"].as_str().unwrap_or_default())
                .iter()
                .filter(|t| t.contains(asked))
                .count()
        })
        .sum()
}

/// A running Contract whose two tasks are both done, with no report yet, and one idle Judge.
fn two_done_world(f: &Fixture, j: &str) {
    let mut judge = worker(j, None);
    judge["role"] = json!("judge");
    judge["code"] = json!("S9");
    let mut t2 = task("t2", "c1", "done");
    t2["code"] = json!("PA-T0002");
    seed(
        f,
        vec![
            put(
                "contract",
                "c1",
                &contract("c1", "running", &[task("t1", "c1", "running"), t2.clone()]),
            ),
            put("task", "t1", &task("t1", "c1", "done")),
            put("task", "t2", &t2),
            put("session", j, &judge),
        ],
    );
}

// TC-REVIEW-REPORT-ONCE-01: the last two tasks of a Contract pass at the same time; each pass asks
// for the report, but one request per Contract waits or runs at a time, so a Judge is asked once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_last_passes_at_once_ask_for_the_report_once() {
    let f = Fixture::open("review-report-once");
    two_done_world(&f, "j-report-once");
    let report = crate::company::results::dispatch_or_queue;
    let (first, second) = tokio::join!(
        report(&f.folder, "report", "t1", "a1"),
        report(&f.folder, "report", "t2", "a2"),
    );
    assert!(first.expect("first") && second.expect("second"));
    f.until("report turn", |f| report_asks(f) >= 1).await;
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    crate::company::results::drain_pending(&f.folder).await;
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert_eq!(report_asks(&f), 1);
}

// TC-REVIEW-REPORT-ONCE-02: the claim lasts while the request waits or its Judge turn runs; a turn
// that ended without a report leaves the Contract free to be asked again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_report_turn_that_ended_lets_the_report_be_asked_again() {
    let f = Fixture::open("review-report-again");
    let j = "j-report-again";
    two_done_world(&f, j);
    let report = crate::company::results::dispatch_or_queue;
    assert!(
        report(&f.folder, "report", "t1", "a1")
            .await
            .expect("first")
    );
    // The pool may give the request to a new Judge rather than `j`: wait for every Judge.
    f.until("asked, then idle", |f| {
        report_asks(f) == 1
            && sessions_of(f, "judge")
                .iter()
                .all(|s| s["status"] != "busy")
    })
    .await;
    assert!(
        report(&f.folder, "report", "t2", "a2")
            .await
            .expect("again")
    );
    f.until("asked again", |f| report_asks(f) == 2).await;
}

// TC-REVIEW-REPORT-ONCE-03: the claim ends with the report turn itself. A Judge that went idle
// without publishing and is busy again with another turn does not hold back the next request.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_judge_busy_after_its_report_turn_does_not_block_the_report() {
    let f = Fixture::open("review-report-busy-again");
    two_done_world(&f, "j-report-busy");
    let report = crate::company::results::dispatch_or_queue;
    assert!(
        report(&f.folder, "report", "t1", "a1")
            .await
            .expect("first")
    );
    f.until("asked, then idle", |f| {
        report_asks(f) == 1
            && sessions_of(f, "judge")
                .iter()
                .all(|s| s["status"] != "busy")
    })
    .await;
    // The Judge that was asked starts another turn (a task review, say).
    let asked = "Every task in PA-C0001 is done. Publish the final report with company_report.";
    let mut judge = sessions_of(&f, "judge")
        .into_iter()
        .find(|s| {
            turns_of(s["id"].as_str().unwrap_or_default())
                .iter()
                .any(|t| t.contains(asked))
        })
        .expect("the asked judge");
    judge["status"] = json!("busy");
    let id = judge["id"].as_str().unwrap_or_default().to_owned();
    seed(&f, vec![put("session", &id, &judge)]);
    assert!(
        report(&f.folder, "report", "t2", "a2")
            .await
            .expect("again")
    );
    f.until("asked again", |f| report_asks(f) == 2).await;
}

// TC-REVIEW-QUEUE-01 (companyRuntime.ts:1997-2028, 3114-3131): with every live runner slot taken
// and no idle session to park, QA waits in the queue instead of being dropped; once a slot frees,
// the next run that goes idle drains the queue (parking that idle run to make room) and QA goes out.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reviewer_waits_for_a_free_runner_slot() {
    let f = Fixture::open("review-queue");
    let w = "w-queue";
    attempt_world(&f, w);
    // Four busy sessions hold every live runner slot (`COMPANY_MAX_LIVE_RUNNERS`); busy, none parks.
    let busy = |i: usize| {
        let id = format!("busy-queue-{i}");
        let mut session = worker(&id, None);
        session["status"] = json!("busy");
        session["code"] = json!(format!("S{}", 20 + i));
        (id, session)
    };
    seed(
        &f,
        (1..=4)
            .map(&busy)
            .map(|(id, s)| put("session", &id, &s))
            .collect(),
    );
    let before = rpc_results(&f).len();
    let text = format!(
        "@rpc {}",
        json!({ "method": "company_tool", "params": result_call("src/a.ts") })
    );
    let dispatched = f
        .folder
        .runs
        .dispatch(&f.folder, w, &text, "prompt", &[], Path::new(""));
    dispatched.await.expect("turn");
    f.until("result answered", |f| rpc_results(f).len() > before)
        .await;
    assert!(
        rpc_results(&f)[before].contains(r#""taskStatus":"verifying""#),
        "{:?}",
        rpc_results(&f)
    );
    // The Worker's run went idle and was parked to make room; the four busy sessions still fill
    // every slot, so QA waits.
    f.until("worker parked", |f| f.session(w)["status"] == "parked")
        .await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let waiting = crate::company::results::PendingReviewer {
        role: "qa",
        task_id: "t1".to_owned(),
        attempt_id: "a1".to_owned(),
    };
    assert_eq!(f.folder.runs.next_reviewer(), Some(waiting));
    assert!(
        sessions_of(&f, "qa").is_empty(),
        "no QA while every slot is taken"
    );
    // A slot frees; the next run that goes idle drains the queue.
    let (freed, mut stopped) = busy(1);
    stopped["status"] = json!("stopped");
    let x = "x-queue";
    let mut other = worker(x, None);
    other["code"] = json!("S30");
    seed(
        &f,
        vec![put("session", &freed, &stopped), put("session", x, &other)],
    );
    let turn = f
        .folder
        .runs
        .dispatch(&f.folder, x, "hello", "prompt", &[], Path::new(""));
    turn.await.expect("turn");
    f.until("qa turn", |f| first_with_turn(f, "qa").is_some())
        .await;
    let qa = first_with_turn(&f, "qa").expect("qa");
    assert_eq!(f.session(&qa)["activeTaskId"], "t1");
    assert!(
        turns_of(&qa)[0].contains("Verify task PA-T0001 (task id t1, attempt id a1)."),
        "{:?}",
        turns_of(&qa)
    );
    f.until("queue drained", |f| f.folder.runs.next_reviewer().is_none())
        .await;
}

#[path = "verify_tests.rs"]
mod verify;
