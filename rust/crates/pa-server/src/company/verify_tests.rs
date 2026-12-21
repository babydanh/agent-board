//! `company_verify`, `company_report` and the dispatch pass's seeding under `--engine rust`
//! (`companyRuntime.ts` 2101-2107, 3133-3164, 3399-3434, 663-704, 342-410;
//! `companyCoordinatorRuntime.ts` 837-956, 1061-1083, 1987-1998; `companyReport.ts`;
//! `verificationRunner.ts` `runChild`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use pa_domain::company::verification::{ProcessSpec, VerificationProcess};
use serde_json::{Map, Value, json};

use super::super::Fixture;
use super::{call, contract, put, review_task_world, seed, task};
use crate::company::coordinator as co;
use crate::company::prerequisite::check_declared_prerequisite;
use crate::company::report::build_company_report;
use crate::company::verify::company_verify;
use crate::company::verify_proc::{OsProcess, filtered_env};

/// Profile `p1` proves `ac1` with one command `cmd`: node running `script`.
fn profile_world(f: &Fixture, script: &str, timeout_seconds: i64) {
    let mut settings = co::to_json(&f.folder.store().state().settings);
    settings["verificationProfiles"] = json!({ "p1": {
        "id": "p1", "criterionIds": ["ac1"], "prerequisites": [], "outputScopes": [],
        "commands": [ { "id": "cmd", "executable": "node", "argv": ["-e", script], "cwd": ".",
                        "timeoutSeconds": timeout_seconds } ] } });
    seed(f, vec![put("settings", "settings", &settings)]);
}

fn verify_call(command: &str, attempt: &str) -> Value {
    json!({ "toolCallId": "t", "toolName": "company_verify", "role": "qa", "payload": {
        "taskId": "t1", "attemptId": attempt, "commandId": command } })
}

fn answer_body(answer: &str) -> Value {
    let raw = answer
        .strip_prefix("rpc:")
        .unwrap_or_else(|| panic!("{answer}"));
    serde_json::from_str(raw).unwrap_or_else(|e| panic!("{answer}: {e}"))
}

fn artifact_text(f: &Fixture, id: &Value) -> String {
    use base64::Engine as _;
    let page = f
        .folder
        .store()
        .read_artifact(id.as_str().expect("artifact id"), 0.0, 65536.0)
        .expect("artifact");
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(page.data_base64)
        .expect("base64");
    String::from_utf8_lossy(&bytes).into_owned()
}

fn log_entries(f: &Fixture, session: &str) -> Vec<Value> {
    f.frames("companySessionLog")
        .into_iter()
        .filter(|m| m["sessionId"] == session)
        .flat_map(|m| m["entries"].as_array().cloned().unwrap_or_default())
        .collect()
}

// TC-VERIFY-01 (companyRuntime.ts:3133-3164, 663-704; companyCoordinatorRuntime.ts:845-956): QA
// runs an approved command for real; the evidence and the attempt land in one commit, the output
// is stored, the session log shows the command line and its output's tail.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn qa_runs_an_approved_command_and_records_its_evidence() {
    let f = Fixture::open("verify-pass");
    let (w, q) = ("w-vpass", "q-vpass");
    review_task_world(&f, w, q, &["a1"]);
    profile_world(&f, "console.log('ok')", 60);
    let body = answer_body(&call(&f, q, "company_tool", &verify_call("cmd", "a1")).await);
    assert_eq!(body["status"], "passed", "{body}");
    assert_eq!(body["exitCode"], 0);
    assert_eq!(body["criterionIds"], json!(["ac1"]));
    assert_eq!(body["reason"], "Command exited 0.");
    let state = co::to_json(f.folder.store().state());
    let evidence = &state["evidence"][body["evidenceId"].as_str().expect("evidence id")];
    assert_eq!(evidence["exitCode"], 0);
    assert_eq!(evidence["command"]["id"], "cmd");
    assert_eq!(evidence["criterionIds"], json!(["ac1"]));
    assert_eq!(
        state["attempts"]["a1"]["evidenceIds"],
        json!([body["evidenceId"]])
    );
    assert_eq!(
        artifact_text(&f, &evidence["stdoutArtifactId"]).trim(),
        "ok"
    );
    assert_eq!(artifact_text(&f, &evidence["stderrArtifactId"]), "");
    f.until("command logged", |f| {
        log_entries(f, q).iter().any(|e| e["kind"] == "command")
    })
    .await;
    let entry = log_entries(&f, q)
        .into_iter()
        .find(|e| e["kind"] == "command")
        .expect("command entry");
    assert_eq!(entry["text"], "node -e console.log('ok')\nok");
    assert_eq!(entry["ok"], true);
    assert_eq!(entry["exitCode"], 0);
    assert_eq!(entry["taskId"], "t1");
}

// TC-VERIFY-02 (companyCoordinatorRuntime.ts:846-882, 1061-1083; companyRuntime.ts:3137-3146):
// only QA on the task it reviews may run a command, only one the approved profile lists, and
// nothing starts for a refused call.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_an_approved_command_of_the_reviewed_task_runs() {
    let f = Fixture::open("verify-refuse");
    let (w, q) = ("w-vrefuse", "q-vrefuse");
    review_task_world(&f, w, q, &["a1"]);
    profile_world(&f, "console.log('ok')", 60);
    let mut missing = verify_call("cmd", "a1");
    missing["payload"]
        .as_object_mut()
        .expect("payload")
        .remove("commandId");
    assert_eq!(
        call(&f, q, "company_tool", &missing).await,
        r#"rpc:"company_payload_invalid""#
    );
    let mut extra = verify_call("cmd", "a1");
    extra["payload"]["shell"] = json!(true);
    assert_eq!(
        call(&f, q, "company_tool", &extra).await,
        r#"rpc:"company_payload_unknown_field""#
    );
    assert_eq!(
        call(&f, q, "company_tool", &verify_call("rm-rf", "a1")).await,
        r#"rpc:"verification_command_not_approved""#
    );
    assert_eq!(
        call(&f, q, "company_tool", &verify_call("cmd", "a9")).await,
        r#"rpc:"attempt_not_found""#
    );
    // The bridge refuses a QA tool from another role's run; the coordinator refuses it as well.
    assert_eq!(
        call(&f, w, "company_tool", &verify_call("cmd", "a1")).await,
        r#"rpc:"omp_bridge_role_mismatch""#
    );
    assert_eq!(
        company_verify(&f.folder, w, 1, &qa_payload("cmd"))
            .await
            .expect_err("worker")
            .code,
        "company_role_forbidden"
    );
    assert!(f.folder.store().state().evidence.is_empty(), "nothing ran");
}

// TC-VERIFY-03 (verificationRunner.ts describeFailure): a non-zero exit is a failure with its code.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failing_command_is_recorded_as_failed() {
    let f = Fixture::open("verify-fail");
    let (w, q) = ("w-vfail", "q-vfail");
    review_task_world(&f, w, q, &["a1"]);
    profile_world(&f, "console.error('boom'); process.exit(3)", 60);
    let body = answer_body(&call(&f, q, "company_tool", &verify_call("cmd", "a1")).await);
    assert_eq!(body["status"], "failed", "{body}");
    assert_eq!(body["exitCode"], 3);
    assert_eq!(body["reason"], "Command cmd exited 3 instead of 0.");
    f.until("command logged", |f| {
        log_entries(f, q).iter().any(|e| e["kind"] == "command")
    })
    .await;
    let entry = log_entries(&f, q)
        .into_iter()
        .find(|e| e["kind"] == "command")
        .expect("command entry");
    assert_eq!(
        entry["text"],
        "node -e console.error('boom'); process.exit(3)\nboom"
    );
    assert_eq!(entry["ok"], false);
}

// TC-VERIFY-04 (verificationRunner.ts runChild): a command past its timeout is killed and has no
// exit code; a timeout is a failure, never a pass.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_command_past_its_timeout_is_killed() {
    let f = Fixture::open("verify-timeout");
    let (w, q) = ("w-vtime", "q-vtime");
    review_task_world(&f, w, q, &["a1"]);
    profile_world(&f, "setInterval(() => {}, 1000)", 1);
    let started = Instant::now();
    let body = answer_body(&call(&f, q, "company_tool", &verify_call("cmd", "a1")).await);
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "killed at its timeout"
    );
    assert_eq!(body["status"], "failed", "{body}");
    assert!(body.get("exitCode").is_none(), "{body}");
    assert_eq!(
        body["reason"],
        "Command cmd produced no exit code: it exceeded its timeout and was killed, which is a failure, never a pass."
    );
    let evidence = co::to_json(&f.folder.store().state().evidence)
        [body["evidenceId"].as_str().expect("id")]
    .clone();
    assert_eq!(evidence["signal"], "SIGKILL");
}

fn qa_payload(command: &str) -> Map<String, Value> {
    serde_json::from_value(json!({ "taskId": "t1", "attemptId": "a1", "commandId": command }))
        .expect("payload")
}

// TC-VERIFY-05 (companyCoordinatorRuntime.ts:1244-1249, 884-912): killing the QA session aborts
// its running command; an aborted run records nothing; the same command cannot run twice at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn killing_the_qa_session_aborts_its_command() {
    let f = Fixture::open("verify-abort");
    let (w, q) = ("w-vabort", "q-vabort");
    review_task_world(&f, w, q, &["a1"]);
    profile_world(&f, "setInterval(() => {}, 1000)", 600);
    let payload = qa_payload("cmd");
    let running = company_verify(&f.folder, q, 1, &payload);
    let second = async {
        tokio::time::sleep(Duration::from_millis(800)).await;
        let twice = company_verify(&f.folder, q, 1, &payload).await;
        // With no live run the kill is refused after its commit (TC-COORD-CONTROL-02); the
        // abort happens at the commit.
        let _ = co::control_session(&f.folder, &f.home, Path::new(""), q, "kill", 1.0).await;
        twice
    };
    let started = Instant::now();
    let (first, twice) = tokio::join!(running, second);
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "aborted, not timed out"
    );
    assert_eq!(
        twice.expect_err("already running").code,
        "verification_already_running"
    );
    assert_eq!(first.expect_err("aborted").code, "verification_cancelled");
    assert!(
        f.folder.store().state().evidence.is_empty(),
        "an aborted run records nothing"
    );
}

// TC-VERIFY-06 (ompBridge.ts:1864-1873, companyCoordinatorRuntime.ts:940-948): when the bridge's
// RPC deadline passes first, the extension gets omp_bridge_rpc_timeout but the command runs on and
// its evidence is still committed; only kill, restart and closing the folder abort it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_caller_deadline_does_not_kill_the_command() {
    let f = Fixture::open("verify-deadline");
    let (w, q) = ("w-vdeadline", "q-vdeadline");
    review_task_world(&f, w, q, &["a1"]);
    profile_world(&f, "setTimeout(() => console.log('late'), 1500)", 600);
    let payload = qa_payload("cmd");
    let gave_up = tokio::time::timeout(
        Duration::from_millis(300),
        company_verify(&f.folder, q, 1, &payload),
    )
    .await;
    assert!(gave_up.is_err(), "the caller's deadline passed first");
    let deadline = Instant::now() + Duration::from_secs(20);
    while f.folder.store().state().evidence.is_empty() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let state = f.folder.store().state().clone();
    assert_eq!(state.evidence.len(), 1, "the run committed its evidence");
    let evidence = state.evidence.values().next().expect("evidence");
    assert_eq!(evidence.exit_code, Some(0));
    assert_eq!(state.attempts["a1"].evidence_ids, vec![evidence.id.clone()]);
}

fn spec(script: &str, timeout_ms: u64, capture_limit: usize) -> ProcessSpec {
    ProcessSpec {
        executable: "node".to_owned(),
        argv: vec!["-e".to_owned(), script.to_owned()],
        cwd: std::env::temp_dir(),
        timeout_ms,
        capture_limit,
    }
}

// TC-VERIFY-PROC-01 (runChild): output beyond the ceiling is counted and dropped, never blocking
// the child; stderr is kept apart; the exit code is the child's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_host_bounds_output_and_keeps_draining() {
    let result = tokio::task::spawn_blocking(|| {
        let mut process = OsProcess::new(Arc::new(AtomicBool::new(false)));
        process.run(&spec(
            "process.stdout.write('x'.repeat(200000)); process.stderr.write('e'); process.exitCode = 2",
            30_000,
            1024,
        ))
    })
    .await
    .expect("join")
    .expect("run");
    assert_eq!(result.exit_code, Some(2));
    assert_eq!(result.signal, None);
    assert_eq!(result.stdout.bytes().len(), 1024);
    assert_eq!(result.stdout.dropped(), 200_000 - 1024);
    assert_eq!(result.stderr.bytes(), b"e");
    assert!(!result.timed_out && !result.aborted && result.spawn_error.is_none());
}

// TC-VERIFY-PROC-02 (runChild 'error' event): an executable that does not exist is a spawn error
// (blocked), not a thrown failure.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_executable_is_a_spawn_error() {
    let result = tokio::task::spawn_blocking(|| {
        let mut process = OsProcess::new(Arc::new(AtomicBool::new(false)));
        let mut missing = spec("", 5_000, 1024);
        "pa-verify-no-such-tool".clone_into(&mut missing.executable);
        process.run(&missing)
    })
    .await
    .expect("join")
    .expect("run");
    assert_eq!(result.spawn_error.as_deref(), Some("ENOENT"));
    assert_eq!(result.exit_code, None);
}

// TC-VERIFY-PROC-03 (runChild timer): past the timeout the child is killed and reports SIGKILL.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_host_kills_a_child_past_its_timeout() {
    let started = Instant::now();
    let result = tokio::task::spawn_blocking(|| {
        let mut process = OsProcess::new(Arc::new(AtomicBool::new(false)));
        process.run(&spec("setInterval(() => {}, 1000)", 500, 1024))
    })
    .await
    .expect("join")
    .expect("run");
    assert!(started.elapsed() < Duration::from_secs(15));
    assert!(result.timed_out);
    assert_eq!(result.exit_code, None);
    assert_eq!(result.signal.as_deref(), Some("SIGKILL"));
}

// TC-VERIFY-PROC-04 (Job Object): a cancelled command dies with everything it started.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancelled_command_dies_with_its_children() {
    let marker = std::env::temp_dir().join(format!("pa-verify-grandchild-{}", std::process::id()));
    let _ = std::fs::remove_file(&marker);
    let target = marker.to_string_lossy().replace('\\', "/");
    let script = format!(
        "require('child_process').spawn(process.execPath, ['-e', \"setTimeout(() => require('fs').writeFileSync('{target}', 'x'), 2500)\"], {{ stdio: 'ignore' }}); setInterval(() => {{}}, 1000)"
    );
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancel);
    let run =
        tokio::task::spawn_blocking(move || OsProcess::new(flag).run(&spec(&script, 60_000, 1024)));
    tokio::time::sleep(Duration::from_millis(1000)).await;
    cancel.store(true, std::sync::atomic::Ordering::SeqCst);
    let result = run.await.expect("join").expect("run");
    assert!(result.aborted);
    assert_eq!(result.signal.as_deref(), Some("SIGKILL"));
    tokio::time::sleep(Duration::from_millis(3000)).await;
    assert!(!marker.exists(), "the grandchild was killed with the job");
}

// TC-VERIFY-ENV-01: the child inherits the board's environment without the RPC secret Node strips.
#[test]
fn the_child_environment_drops_the_rpc_secret() {
    let vars = [
        ("PATH", "p"),
        ("PIXEL_AGENTS_RPC_SECRET", "s"),
        ("pixel_agents_rpc_endpoint", "e"),
        ("HOME", "h"),
    ]
    .map(|(k, v)| (k.into(), v.into()));
    let kept: Vec<String> = filtered_env(vars.into_iter())
        .into_iter()
        .map(|(k, _)| k.to_string_lossy().into_owned())
        .collect();
    assert_eq!(kept, ["PATH", "HOME"]);
}

// TC-PREREQ-01 (companyRuntime.ts:327-410 checkDeclaredPrerequisite): only file:, dir:,
// package.json: and a bare workspace path are decided, from facts on disk.
#[test]
fn prerequisites_are_decided_from_the_workspace_only() {
    let root = std::env::temp_dir().join(format!("pa-prereq-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).expect("dir");
    std::fs::write(root.join("package.json"), r#"{"name":"demo"}"#).expect("manifest");
    let check = |p: &str| check_declared_prerequisite(p, &root);
    assert_eq!(check("dir:src"), None);
    // A bare path names a file (wantDirectory is only true for dir:).
    assert_eq!(check("package.json"), None);
    assert_eq!(
        check("src"),
        Some(format!(
            "{} is not a file.",
            root.join("src").to_string_lossy()
        ))
    );
    assert_eq!(check("file:package.json"), None);
    assert_eq!(check("package.json:demo"), None);
    let target = |rel: &str| root.join(rel).to_string_lossy().into_owned();
    assert_eq!(
        check("file:src"),
        Some(format!("{} is not a file.", target("src")))
    );
    assert_eq!(
        check("dir:package.json"),
        Some(format!("{} is not a directory.", target("package.json")))
    );
    assert_eq!(
        check("file:missing.txt"),
        Some(format!("{} does not exist.", target("missing.txt")))
    );
    assert_eq!(
        check("package.json:other"),
        Some(format!(
            "{} declares demo, not other.",
            target("package.json")
        ))
    );
    assert_eq!(
        check("postgres:5432"),
        Some("postgres:5432 declares no checkable prerequisite kind; only file:, dir:, package.json: and a bare workspace path can be verified.".to_owned())
    );
    assert_eq!(
        check("dir:  "),
        Some("dir:   names nothing to check.".to_owned())
    );
}

fn requirement(id: &str) -> Value {
    json!({ "id": id, "promptId": "p1", "fragmentIds": [], "text": id, "kind": "goal", "status": "planned" })
}

fn criterion(id: &str, required: bool) -> Value {
    json!({ "id": id, "requirementIds": ["r1"], "description": "d", "kind": "command", "required": required })
}

fn evidence(id: &str, command: &str, exit: i64) -> Value {
    json!({ "id": id, "command": { "id": command, "executable": "node", "argv": [], "cwd": ".", "timeoutSeconds": 60 },
            "startedAt": "2026-01-01T00:00:00.000Z", "endedAt": "2026-01-01T00:00:01.000Z", "exitCode": exit,
            "stdoutArtifactId": "00000000-0000-4000-8000-000000000001",
            "stderrArtifactId": "00000000-0000-4000-8000-000000000002", "criterionIds": ["ac1"] })
}

fn attempt(id: &str, task: &str, status: &str, evidence: &[&str], path: &str) -> Value {
    json!({ "id": id, "taskId": task, "sessionId": "w1", "runEpoch": 1, "startedAt": "2026-01-01T00:00:00.000Z",
            "status": status, "changes": [ { "path": path, "kind": "modify", "summary": "x" } ], "evidenceIds": evidence })
}

/// Contract c1: r1 covered by t1 (done, passing evidence) and t2; r2 covered by nothing; r3 by t3
/// whose attempt failed.
fn report_state(t2_status: &str) -> pa_domain::company::state::CompanyState {
    let mut t1 = task("t1", "c1", "done");
    t1["attemptIds"] = json!(["a1"]);
    t1["sessionId"] = json!("w1");
    let mut t2 = task("t2", "c1", t2_status);
    t2["acceptance"] = json!([]);
    t2["attemptIds"] = json!(["a2"]);
    let mut t3 = task("t3", "c1", "done");
    t3["requirementIds"] = json!(["r3"]);
    t3["acceptance"] = json!([]);
    t3["attemptIds"] = json!(["a3"]);
    let mut c1 = contract("c1", "running", &[t1, t2, t3]);
    c1["revision"] = json!(4);
    c1["requirements"] = json!([requirement("r1"), requirement("r2"), requirement("r3"),]);
    c1["acceptance"] = json!([criterion("ac1", true)]);
    let mut settings = co::to_json(
        &pa_domain::company::state::create_initial_company_state("C:/w", None).settings,
    );
    settings["verificationProfiles"] = json!({});
    let raw = json!({
        "contracts": { "c1": c1 },
        "attempts": {
            "a1": attempt("a1", "t1", "passed", &["e1"], "src/a.ts"),
            "a2": attempt("a2", "t2", "running", &[], "src/a.ts"),
            "a3": attempt("a3", "t3", "failed", &[], "src/b.ts"),
        },
        "evidence": { "e1": evidence("e1", "cmd", 0) },
        "sessions": { "w1": { "id": "w1", "code": "S1", "name": "S1", "role": "worker", "workstreamId": "ws",
                              "workspaceKey": "k", "requestedModel": "m", "effectiveModel": "m2", "runEpoch": 2,
                              "status": "idle", "lastUsedAt": "2026-01-01T00:00:00.000Z" } },
    });
    let mut state = pa_domain::company::state::create_initial_company_state("C:/w", None);
    let mut merged = co::to_json(&state);
    for key in ["contracts", "attempts", "evidence", "sessions"] {
        merged[key] = raw[key].clone();
    }
    merged["settings"] = settings;
    state = serde_json::from_value(merged).expect("state");
    state
}

// TC-REPORT-01 (companyReport.ts): a requirement is satisfied only when its tasks are done and its
// required criteria have a command that exited 0; nothing planned is blocked; a failed attempt
// fails it; changes, evidence and sessions come from the recorded attempts.
#[test]
fn the_report_is_built_from_evidence() {
    let commands = BTreeMap::from([("ac1".to_owned(), vec!["cmd".to_owned()])]);
    let report = build_company_report(&report_state("done"), "c1", &commands).expect("report");
    assert_eq!(report["contractId"], "c1");
    assert_eq!(report["revision"], 4);
    let results: Vec<(&str, &str)> = report["requirements"]
        .as_array()
        .expect("requirements")
        .iter()
        .map(|r| {
            (
                r["requirementId"].as_str().unwrap_or(""),
                r["result"].as_str().unwrap_or(""),
            )
        })
        .collect();
    assert_eq!(
        results,
        [("r1", "satisfied"), ("r2", "blocked"), ("r3", "failed")]
    );
    assert_eq!(report["requirements"][0]["taskIds"], json!(["t1", "t2"]));
    assert_eq!(report["requirements"][0]["attemptIds"], json!(["a1", "a2"]));
    assert_eq!(report["requirements"][0]["evidenceIds"], json!(["e1"]));
    assert_eq!(
        report["relatedChanges"],
        json!([
            { "path": "src/a.ts", "kind": "modify", "summary": "x" },
            { "path": "src/b.ts", "kind": "modify", "summary": "x" },
        ])
    );
    assert_eq!(report["verificationEvidenceIds"], json!(["e1"]));
    assert_eq!(report["advisorNotes"], json!([]));
    assert_eq!(
        report["sessions"],
        json!([{ "sessionId": "w1", "role": "worker", "requestedModel": "m", "effectiveModel": "m2",
                 "runEpoch": 2, "status": "idle" }])
    );
    let in_progress =
        build_company_report(&report_state("running"), "c1", &commands).expect("report");
    assert_eq!(in_progress["requirements"][0]["result"], "in_progress");
    let unproven =
        build_company_report(&report_state("done"), "c1", &BTreeMap::new()).expect("report");
    assert_eq!(unproven["requirements"][0]["result"], "failed");
    assert_eq!(
        build_company_report(&report_state("done"), "c9", &commands)
            .expect_err("unknown")
            .code,
        "contract_not_found"
    );
}

fn report_call(payload: &Value) -> Value {
    json!({ "toolCallId": "t", "toolName": "company_report", "role": "judge", "payload": payload })
}

// TC-REPORT-02 (companyRuntime.ts:3399-3434): the Judge publishes the report of a Contract whose
// tasks are all done; anything else is refused and nothing is written.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_judge_publishes_the_report_of_a_finished_contract() {
    let f = Fixture::open("report");
    let j = "j-report";
    let t1 = task("t1", "c1", "running");
    let judge = json!({ "id": j, "code": "S9", "name": "Giám khảo", "role": "judge", "workstreamId": "ws-a",
                        "workspaceKey": "k", "requestedModel": "m", "runEpoch": 1, "status": "idle",
                        "lastUsedAt": "2026-01-01T00:00:00.000Z" });
    seed(
        &f,
        vec![
            put(
                "contract",
                "c1",
                &contract("c1", "running", std::slice::from_ref(&t1)),
            ),
            put("session", j, &judge),
        ],
    );
    assert_eq!(
        call(&f, j, "company_tool", &report_call(&json!({}))).await,
        r#"rpc:"company_payload_invalid""#
    );
    assert_eq!(
        call(
            &f,
            j,
            "company_tool",
            &report_call(&json!({ "contractId": "c1", "x": 1 }))
        )
        .await,
        r#"rpc:"company_payload_unknown_field""#
    );
    assert_eq!(
        call(
            &f,
            j,
            "company_tool",
            &report_call(&json!({ "contractId": "c9" }))
        )
        .await,
        r#"rpc:"contract_not_found""#
    );
    assert_eq!(
        call(
            &f,
            j,
            "company_tool",
            &report_call(&json!({ "contractId": "c1" }))
        )
        .await,
        r#"rpc:"contract_incomplete""#
    );
    assert!(f.folder.store().state().reports.is_empty());
    let done = task("t1", "c1", "done");
    seed(
        &f,
        vec![put("contract", "c1", &contract("c1", "running", &[done]))],
    );
    assert_eq!(
        call(
            &f,
            j,
            "company_tool",
            &report_call(&json!({ "contractId": "c1" }))
        )
        .await,
        r#"rpc:{"accepted":true,"contractId":"c1","revision":1}"#
    );
    let report = co::to_json(&f.folder.store().state().reports["c1"]);
    assert_eq!(report["contractId"], "c1");
    assert_eq!(report["requirements"], json!([]));
}

// TC-REPORT-03 (companyRuntime.ts:3399-3434, 2111-2118): the task rows, not the Contract's
// embedded copies frozen at approval, decide whether every task is done and which attempts and
// evidence the report cites (deliberate deviation: Node reads `contract.tasks` and refuses).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_report_reads_the_live_task_rows() {
    let f = Fixture::open("report-live");
    let j = "j-report-live";
    // The Contract embeds t1 as it was approved: running, no attempt yet.
    let mut c1 = contract("c1", "running", &[task("t1", "c1", "running")]);
    c1["requirements"] = json!([requirement("r1")]);
    c1["acceptance"] = json!([criterion("ac1", true)]);
    let mut row = task("t1", "c1", "done");
    row["attemptIds"] = json!(["a1"]);
    let mut settings = co::to_json(&f.folder.store().state().settings);
    let command =
        json!({ "id": "cmd", "executable": "node", "argv": [], "cwd": ".", "timeoutSeconds": 60 });
    settings["verificationProfiles"] = json!({ "unit": { "id": "unit", "criterionIds": ["ac1"],
        "commands": [command], "prerequisites": [], "outputScopes": [] } });
    let judge = json!({ "id": j, "code": "S9", "name": "Giám khảo", "role": "judge", "workstreamId": "ws-a",
                        "workspaceKey": "k", "requestedModel": "m", "runEpoch": 1, "status": "idle",
                        "lastUsedAt": "2026-01-01T00:00:00.000Z" });
    seed(
        &f,
        vec![
            put("contract", "c1", &c1),
            put("task", "t1", &row),
            put(
                "attempt",
                "a1",
                &attempt("a1", "t1", "passed", &["e1"], "src/a.ts"),
            ),
            put("evidence", "e1", &evidence("e1", "cmd", 0)),
            put("settings", "settings", &settings),
            put("session", j, &judge),
        ],
    );
    assert_eq!(
        call(
            &f,
            j,
            "company_tool",
            &report_call(&json!({ "contractId": "c1" }))
        )
        .await,
        r#"rpc:{"accepted":true,"contractId":"c1","revision":1}"#
    );
    let report = co::to_json(&f.folder.store().state().reports["c1"]);
    assert_eq!(report["requirements"][0]["result"], "satisfied");
    assert_eq!(report["requirements"][0]["attemptIds"], json!(["a1"]));
    assert_eq!(report["verificationEvidenceIds"], json!(["e1"]));
    assert_eq!(
        report["relatedChanges"],
        json!([{ "path": "src/a.ts", "kind": "modify", "summary": "x" }])
    );
}

// TC-DRAIN-SEED-01 (companyRuntime.ts:2101-2102, 3479-3500): every dispatch pass first seeds the
// verification profiles while the folder has none, even before a command named the board's dist/.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dispatch_pass_seeds_verification_profiles() {
    let f = Fixture::open("drain-seed");
    let root = PathBuf::from(&f.folder.path);
    std::fs::write(
        root.join("package.json"),
        r#"{"name":"d","scripts":{"test":"node t.mjs"}}"#,
    )
    .expect("manifest");
    assert!(
        f.folder
            .store()
            .state()
            .settings
            .verification_profiles
            .is_empty()
    );
    crate::company::drain::drain(&f.folder).await.expect("pass");
    let profiles = co::to_json(&f.folder.store().state().settings.verification_profiles);
    assert_eq!(profiles["test"]["commands"][0]["argv"], json!(["t.mjs"]));
}
