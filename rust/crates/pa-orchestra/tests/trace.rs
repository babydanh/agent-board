//! Every command leaves a trace: the lines on a tile name it, and it is there after a restart.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use pa_orchestra::conductor::{Conductor, Effect};
use pa_orchestra::contract::trace::{Line, List};
use pa_orchestra::service::{Config, Service};
use pa_orchestra::trace::Ran;
use pa_orchestra::wire::{Command, LogKind, Orchestra, OrchestraState};
use serde_json::{Value, json};

fn feed(c: &mut Conductor, generation: u64, event: &Value, now: i64) {
    c.line(generation, event.to_string().as_bytes(), now);
}

fn running() -> (Conductor, u64) {
    let mut c = Conductor::new("o1", "Cáo", "/work/sporto", 0);
    let effects = c.send("Chào", None, 1).unwrap();
    let Effect::Spawn { generation, .. } = effects[0] else {
        panic!("{effects:?}")
    };
    (c, generation)
}

fn call(id: &str, name: &str, input: &Value) -> Value {
    json!({ "type": "assistant", "parent_tool_use_id": null, "message": { "content": [
        { "type": "tool_use", "id": id, "name": name, "input": input }] } })
}

fn back(id: &str, text: &str, failed: bool) -> Value {
    json!({ "type": "user", "parent_tool_use_id": null, "message": { "content": [
        { "type": "tool_result", "tool_use_id": id, "is_error": failed, "content": text }] } })
}

/// One call from its start at 10 to its result at 25.
fn ran(name: &str, input: &Value, result: &Value) -> Ran {
    let (mut c, g) = running();
    feed(&mut c, g, &call("t1", name, input), 10);
    assert_eq!(c.take_ran(), []);
    feed(&mut c, g, result, 25);
    let mut all = c.take_ran();
    assert_eq!((all.len(), c.take_ran()), (1, Vec::new()));
    all.remove(0)
}

#[test]
fn a_call_and_its_result_name_the_same_trace_and_the_whole_goes_there() {
    let (mut c, g) = running();
    let long = "dòng\n".repeat(500);
    feed(
        &mut c,
        g,
        &call("t1", "Bash", &json!({ "command": "cargo test\nls" })),
        10,
    );
    feed(&mut c, g, &back("t1", &long, false), 25);
    let steps = c.view().steps;
    let kinds: Vec<LogKind> = steps.iter().map(|step| step.kind).collect();
    assert_eq!(kinds, [LogKind::Tool, LogKind::Result]);
    assert!(steps[1].text.ends_with("… +497 dòng"), "{:?}", steps[1]);
    let all = c.take_ran();
    let id = format!("o1:{}", all[0].key);
    assert_eq!(steps[0].trace.as_ref(), Some(&id));
    assert_eq!(steps[1].trace.as_ref(), Some(&id));
    assert_eq!((all[0].at, all[0].ms, all[0].exit), (25, 15, Some(0)));
    assert_eq!(
        (all[0].what.as_str(), &all[0].output),
        ("cargo test\nls", &long)
    );
    assert_eq!(
        (all[0].folder.as_str(), &all[0].job),
        ("/work/sporto", &None)
    );
}

#[test]
fn the_exit_code_is_the_one_the_program_told_and_none_when_it_told_none() {
    let command = json!({ "command": "x" });
    let bash = |text: &str, failed: bool| ran("Bash", &command, &back("t1", text, failed)).exit;
    assert_eq!(bash("Exit code 101\nerror", true), Some(101));
    // As omp says it.
    assert_eq!(bash("error\n\nCommand exited with code 7", true), Some(7));
    assert_eq!(bash("The user did not allow this.", true), None);
    assert_eq!(bash("", false), Some(0));
    let read = ran(
        "Read",
        &json!({ "file_path": "/a/b.ts" }),
        &back("t1", "x", false),
    );
    assert_eq!((read.exit, read.what.as_str()), (None, "/a/b.ts"));
    // It answered before it had run.
    let sent = json!({ "command": "x", "run_in_background": true });
    assert_eq!(ran("Bash", &sent, &back("t1", "Running", false)).exit, None);
    let mut moved = back("t1", "Running", false);
    moved["tool_use_result"] = json!({ "stdout": "", "backgroundTaskId": "b1" });
    assert_eq!(ran("Bash", &command, &moved).exit, None);
    let other = ran(
        "mcp__board__ask",
        &json!({ "to": "Web" }),
        &back("t1", "", true),
    );
    assert_eq!(
        (other.what.as_str(), other.failed),
        (r#"{"to":"Web"}"#, true)
    );
}

/// Claude Code tells only the start of a long output, and where it put the whole.
#[test]
fn a_long_output_is_taken_from_where_the_program_put_it() {
    let file = std::env::temp_dir().join("tool-results").join("b1.txt");
    let command = json!({ "command": "x" });
    let with = |name: &str, file: &PathBuf| {
        let mut result = back("t1", "<persisted-output>\nđầu", false);
        result["tool_use_result"] =
            json!({ "stdout": "đầu và hơn nữa", "persistedOutputPath": file });
        ran(name, &command, &result)
    };
    let kept = with("Bash", &file);
    assert_eq!(
        (kept.output.as_str(), kept.file.as_ref()),
        ("đầu và hơn nữa", Some(&file))
    );
    // Not any file, and not on the word of a tool of the user.
    assert_eq!(
        with("Bash", &std::env::temp_dir().join("id_rsa")).file,
        None
    );
    assert_eq!(with("mcp__x__y", &file).file, None);
}

#[test]
fn what_a_child_ran_is_kept_with_its_title() {
    let (mut c, g) = running();
    let started = json!({ "type": "system", "subtype": "task_started", "task_id": "k1",
        "tool_use_id": "a1", "description": "Sửa giá", "subagent_type": "general-purpose" });
    feed(&mut c, g, &started, 5);
    let mut child = call("t1", "Bash", &json!({ "command": "ls" }));
    child["parent_tool_use_id"] = json!("a1");
    let mut result = back("t1", "a\nb", false);
    result["parent_tool_use_id"] = json!("a1");
    feed(&mut c, g, &child, 10);
    feed(&mut c, g, &result, 12);
    // A child of that child, which is no job here.
    let mut deeper = call("t2", "Bash", &json!({ "command": "pwd" }));
    deeper["parent_tool_use_id"] = json!("a2");
    deeper["task_description"] = json!("Tìm chỗ gọi");
    feed(&mut c, g, &deeper, 13);
    feed(&mut c, g, &back("t2", "/", false), 14);
    let all = c.take_ran();
    let titles: Vec<_> = all.iter().map(|one| one.job.as_deref().unwrap()).collect();
    assert_eq!(titles, ["Sửa giá", "Tìm chỗ gọi"]);
    let job = c.view().jobs[0].id.clone();
    let (_, log) = c.log_since(&job, 0).unwrap();
    let id = Some(format!("o1:{}", all[0].key));
    assert_eq!(
        log.iter().map(|line| &line.trace).collect::<Vec<_>>(),
        [&id, &id]
    );
    assert_eq!(c.view().steps, []);
}

#[test]
fn a_command_the_end_of_the_program_cut_off_is_kept_as_failed() {
    let (mut c, g) = running();
    feed(
        &mut c,
        g,
        &call("t1", "Bash", &json!({ "command": "sleep 99" })),
        10,
    );
    c.stop(40);
    let all = c.take_ran();
    assert_eq!(
        (all.len(), all[0].failed, all[0].exit, all[0].ms),
        (1, true, None, 30)
    );
    assert_ne!(all[0].output, "");
}

#[test]
fn a_question_is_told_by_its_words_and_has_not_failed_for_want_of_an_answer() {
    let (mut c, g) = running();
    let asked = json!({ "questions": [
        { "question": "Theo cách nào?", "options": [] },
        { "question": "Khi nào?", "options": [] },
    ] });
    feed(&mut c, g, &call("t1", "AskUserQuestion", &asked), 10);
    c.stop(40);
    let all = c.take_ran();
    assert_eq!(
        (all[0].what.as_str(), all[0].failed),
        ("Theo cách nào?\nKhi nào?", false)
    );
}

struct Lab {
    root: PathBuf,
}

impl Lab {
    fn new() -> Self {
        let id = pa_os::system::random_uuid().unwrap();
        let root = std::env::temp_dir().join(format!("pa-trace-service-{id}"));
        std::fs::create_dir_all(root.join("dự án")).unwrap();
        Self { root }
    }

    async fn start(&self, idle: Duration) -> Arc<Service> {
        let config = || Config {
            file: self.root.join("home").join("orchestra.json"),
            claude: env!("CARGO_BIN_EXE_pa-fake-claude").into(),
            extra_args: Vec::new(),
            idle,
            omp: None,
            sessions: None,
        };
        // A test beside this one may hold the lock for a moment, between its fork and its exec.
        for _ in 0..100 {
            if let Ok(service) = Service::start(config()).await {
                return service;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        Service::start(config()).await.unwrap()
    }

    /// Has `id` run `command` with this output, and waits for the end of the turn.
    async fn run(&self, service: &Arc<Service>, id: &str, command: &str, printed: &Value) {
        let over =
            json!({ "type": "result", "subtype": "success", "is_error": false, "result": "" });
        let key = format!("{id}-{}", command.len());
        let mut result = back(&key, "", printed["failed"] == true);
        result["message"]["content"][0]["content"] = printed["text"].clone();
        let lines = [
            call(&key, "Bash", &json!({ "command": command })),
            result,
            over,
        ];
        let lines: Vec<String> = lines.iter().map(Value::to_string).collect();
        let file = self.root.join(format!("{key}.jsonl"));
        std::fs::write(&file, lines.join("\n")).unwrap();
        let text = format!("REPLAY {}", file.display());
        let send = Command::Send {
            id: id.to_owned(),
            text,
            job_id: None,
        };
        service.run(send).await.unwrap();
        let wanted = format!("Bash {command}");
        until(service, &wanted, |one| {
            let ran = one.steps.iter().any(|step| step.text.starts_with(command));
            one.id == id && ran && one.state == OrchestraState::Idle
        })
        .await;
    }
}

async fn until(service: &Service, what: &str, done: impl Fn(&Orchestra) -> bool) {
    let mut changes = service.changes();
    let end = tokio::time::Instant::now() + Duration::from_secs(20);
    while !service.orchestras().iter().any(&done) {
        let next = tokio::time::timeout_at(end, changes.changed()).await;
        assert!(next.is_ok(), "{what}: {:?}", service.orchestras());
    }
}

/// The head o2 with the project o1 and its worker o3, and a second project o4.
async fn crew(lab: &Lab, service: &Arc<Service>) {
    let create = |name: &str, folder: PathBuf| Command::Create {
        name: name.to_owned(),
        folder: folder.to_string_lossy().into_owned(),
        engine: None,
        account: None,
        machine: None,
        model: None,
        mode: None,
    };
    std::fs::create_dir_all(lab.root.join("khác")).unwrap();
    service
        .run(create("Cáo", lab.root.join("dự án")))
        .await
        .unwrap();
    service.keep_head(lab.root.join("tổng")).await.unwrap();
    let hire = Command::Hire {
        id: "o1".to_owned(),
        name: "Web".to_owned(),
    };
    service.run(hire).await.unwrap();
    service
        .run(create("Cú", lab.root.join("khác")))
        .await
        .unwrap();
}

async fn listed(service: &Arc<Service>, wanted: Value) -> Vec<Line> {
    let wanted: List = serde_json::from_value(wanted).unwrap();
    service.trace_list(wanted).await.unwrap().items
}

fn ran_by(lines: &[Line]) -> Vec<(&str, &str)> {
    lines
        .iter()
        .map(|line| (line.who.as_str(), line.what.as_str()))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_trace_of_a_project_has_its_workers_and_outlives_sleep_and_restart() {
    let lab = Lab::new();
    // Its program leaves as soon as it rests.
    let service = lab.start(Duration::from_millis(50)).await;
    crew(&lab, &service).await;
    let long = "một dòng dài\n".repeat(2000);
    lab.run(&service, "o1", "git status", &json!({ "text": "sạch" }))
        .await;
    lab.run(&service, "o4", "ls", &json!({ "text": "README" }))
        .await;
    let failed = json!({ "text": format!("Exit code 3\n{long}"), "failed": true });
    lab.run(&service, "o3", "cargo test", &failed).await;

    let all = listed(&service, json!({})).await;
    assert_eq!(
        ran_by(&all),
        [("Web", "cargo test"), ("Cú", "ls"), ("Cáo", "git status")]
    );
    let below = listed(&service, json!({ "id": "o1" })).await;
    assert_eq!(
        ran_by(&below),
        [("Web", "cargo test"), ("Cáo", "git status")]
    );
    assert_eq!(
        (below[0].exit, below[0].failed, below[0].lines),
        (Some(3), true, 2001)
    );
    assert_eq!(listed(&service, json!({ "id": "o2" })).await.len(), 3);
    let only = json!({ "id": "o1", "owner": "o1" });
    assert_eq!(
        ran_by(&listed(&service, only).await),
        [("Cáo", "git status")]
    );
    assert_eq!(
        listed(&service, json!({ "words": "README Ls" })).await[0].who,
        "Cú"
    );
    assert_eq!(listed(&service, json!({ "failed": true })).await.len(), 1);

    let orchestras = service.orchestras();
    let web = orchestras.iter().find(|one| one.id == "o3").unwrap();
    let shown = web.steps.last().unwrap().trace.clone().unwrap();
    assert_eq!(shown, below[0].id);
    until(&service, "it sleeps", |one| one.id == "o3" && one.asleep).await;
    service.shutdown().await;
    let service = lab.start(Duration::from_mins(1)).await;
    let whole = service.trace_read(&shown).await.unwrap();
    assert_eq!(whole.output, format!("Exit code 3\n{}", long.trim_end()));
    assert_eq!(listed(&service, json!({})).await, all);
    // Written on in the same file.
    lab.run(&service, "o3", "ls -la", &json!({ "text": "" }))
        .await;
    assert_eq!(listed(&service, json!({ "owner": "o3" })).await.len(), 2);

    // Gone with its conductor, as the record is: the file stays, nobody's id reaches it.
    let remove = Command::Remove {
        id: "o3".to_owned(),
    };
    service.run(remove).await.unwrap();
    assert!(service.trace_read(&shown).await.is_err());
    assert_eq!(listed(&service, json!({ "id": "o1" })).await.len(), 1);
    assert!(lab.root.join("home/trace/o3.ndjson").exists());
    service.shutdown().await;
    std::fs::remove_dir_all(&lab.root).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_id_a_page_made_up_opens_no_file() {
    let lab = Lab::new();
    let service = lab.start(Duration::from_mins(1)).await;
    crew(&lab, &service).await;
    let trace = lab.root.join("home/trace");
    std::fs::create_dir_all(&trace).unwrap();
    let line = r#"{"id":"1-1","at":1,"tool":"Bash","what":"x","folder":"","failed":false,"lines":0,"output":"bí mật"}"#;
    std::fs::write(lab.root.join("home/x.ndjson"), format!("{line}\n")).unwrap();
    std::fs::write(trace.join("o1.ndjson"), format!("{line}\n")).unwrap();
    assert!(service.trace_read("o1:1-1").await.is_ok());
    for id in [
        "../x:1-1",
        "o1/../../x:1-1",
        "o9:1-1",
        "o1:2-1",
        "o1",
        "",
        ":",
        "o1:-",
    ] {
        assert!(service.trace_read(id).await.is_err(), "{id}");
    }
    for wanted in [
        json!({ "id": "../x" }),
        json!({ "owner": "../x" }),
        json!({ "id": "o3", "owner": "o1" }),
        json!({ "after": "x" }),
        json!({ "words": "x".repeat(300) }),
    ] {
        let list: List = serde_json::from_value(wanted.clone()).unwrap();
        assert!(service.trace_list(list).await.is_err(), "{wanted}");
    }
    service.shutdown().await;
    std::fs::remove_dir_all(&lab.root).unwrap();
}
