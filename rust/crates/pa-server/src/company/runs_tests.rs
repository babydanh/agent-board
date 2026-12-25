//! Runs end to end over the real bridge: a fake PTY host whose "process" is an in-process
//! extension speaking the bridge protocol on the run's own pipe, with the nonce from its env.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

use crate::company::core::{self, Env};
use crate::company::error::Failure;
use crate::company::folder::Folder;
use crate::company::proc::{BoxFuture, PortEvent, ProcessPort, SpawnSpec};
use crate::company::runs::{Launch, Setup};

const NATIVE_FILE: &str = "C:/omp/sessions/native-1.jsonl";

type Spawned = Arc<Mutex<Vec<(String, SpawnSpec)>>>;

type Keys = Arc<Mutex<std::collections::HashSet<String>>>;

/// Every turn a fake extension received, as (board session, text); session ids are unique, so
/// tests running at once never read each other's turns.
static TURNS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

fn record_turn(session: &str, text: &str) {
    TURNS
        .lock()
        .expect("turns")
        .push((session.to_owned(), text.to_owned()));
}

fn turns_of(session: &str) -> Vec<String> {
    TURNS
        .lock()
        .expect("turns")
        .iter()
        .filter(|(s, _)| s == session)
        .map(|(_, text)| text.clone())
        .collect()
}

/// A PTY host that starts no process: each spawn runs a fake extension instead. Like the real
/// host it refuses a second live process under one key.
struct FakePort {
    events: mpsc::Sender<PortEvent>,
    spawned: Spawned,
    killed: Arc<Mutex<Vec<String>>>,
    live: Keys,
}

impl ProcessPort for FakePort {
    fn spawn(&self, key: &str, spec: &SpawnSpec) -> BoxFuture<Result<u32, Failure>> {
        if !self.live.lock().expect("live").insert(key.to_owned()) {
            return Box::pin(async {
                Err(Failure::new(
                    "pty_session_exists",
                    "a process runs under this key",
                ))
            });
        }
        self.spawned
            .lock()
            .expect("spawned")
            .push((key.to_owned(), spec.clone()));
        tokio::spawn(fake_extension(spec.env.clone()));
        Box::pin(async { Ok(4242) })
    }

    fn kill(&self, key: &str) -> BoxFuture<()> {
        self.killed.lock().expect("killed").push(key.to_owned());
        if !self.live.lock().expect("live").remove(key) {
            return Box::pin(async {});
        }
        let (events, key) = (self.events.clone(), key.to_owned());
        Box::pin(async move {
            let _ = events.send(PortEvent::Exit { key, code: 1 }).await;
        })
    }
}

#[cfg(windows)]
type Stream = tokio::net::windows::named_pipe::NamedPipeClient;
#[cfg(unix)]
type Stream = tokio::net::UnixStream;

#[cfg_attr(
    windows,
    expect(
        clippy::unused_async,
        reason = "the unix client connects asynchronously"
    )
)]
async fn connect(endpoint: &str) -> Stream {
    #[cfg(windows)]
    {
        tokio::net::windows::named_pipe::ClientOptions::new()
            .open(endpoint)
            .expect("pipe opens")
    }
    #[cfg(unix)]
    {
        tokio::net::UnixStream::connect(endpoint)
            .await
            .expect("socket")
    }
}

/// The extension side: hello, the native session, then one text delta and idle per prompt.
async fn fake_extension(env: std::collections::BTreeMap<String, String>) {
    let var = |k: &str| env.get(k).cloned().unwrap_or_default();
    let (session, epoch) = (
        var("PIXEL_AGENTS_OMP_BRIDGE_SESSION"),
        var("PIXEL_AGENTS_OMP_BRIDGE_EPOCH"),
    );
    let stream = connect(&var("PIXEL_AGENTS_OMP_BRIDGE_SOCKET")).await;
    let (read, mut write) = tokio::io::split(stream);
    let mut lines = BufReader::new(read).lines();
    let send = |frame: Value| format!("{frame}\n");
    let epoch_number: i64 = epoch.parse().expect("epoch");
    let hello = json!({ "v": 1, "t": "hello", "sessionId": session, "runEpoch": epoch_number, "nonce": var("PIXEL_AGENTS_OMP_BRIDGE_TOKEN") });
    write
        .write_all(send(hello).as_bytes())
        .await
        .expect("hello");
    let _ack = lines.next_line().await;
    let event = |e: Value| json!({ "v": 1, "t": "event", "event": e });
    let native = event(
        json!({ "k": "session", "nativeSessionId": "native-1", "nativeSessionPath": NATIVE_FILE }),
    );
    write
        .write_all(send(native).as_bytes())
        .await
        .expect("session");
    let mut seq = 0;
    // The question the last publish_question was given, and a counter for rpc ids and results.
    let (mut question, mut calls) = (String::new(), 0);
    while let Ok(Some(line)) = lines.next_line().await {
        let frame: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
        if frame["t"] == "rpc_result" {
            if let Some(id) = frame["result"]["questionId"].as_str() {
                question = id.to_owned();
            }
            let shown = if frame["ok"] == true {
                frame["result"].to_string()
            } else {
                frame["error"]["code"].to_string()
            };
            calls += 1;
            let text =
                event(json!({ "k": "text", "text": format!("rpc:{shown}"), "seq": 1000 + calls }));
            if write.write_all(send(text).as_bytes()).await.is_err() {
                return;
            }
            continue;
        }
        // What the host asked besides prompts comes back as text, for the tests to read.
        let reply = match frame["t"].as_str() {
            Some("abort") => vec![
                json!({ "v": 1, "t": "abort_result", "id": frame["id"], "sessionId": session, "runEpoch": epoch_number, "ok": true }),
                event(json!({ "k": "text", "text": "aborted", "seq": 900 })),
            ],
            Some("question_result") => vec![event(
                json!({ "k": "text", "text": format!("answered:{}", frame["answers"]), "seq": 901 }),
            )],
            _ => Vec::new(),
        };
        for frame in reply {
            if write.write_all(send(frame).as_bytes()).await.is_err() {
                return;
            }
        }
        if frame["t"] != "prompt" {
            continue;
        }
        seq += 1;
        let text = frame["text"].as_str().unwrap_or_default();
        record_turn(&session, text);
        let mut rpcs: Vec<Value> = scripted_rpc(text, &question, seq).into_iter().collect();
        rpcs.extend(line_rpcs(text, seq));
        for mut rpc in rpcs {
            rpc["params"]["sessionId"] = json!(session);
            rpc["params"]["runEpoch"] = json!(epoch_number);
            if write.write_all(send(rpc).as_bytes()).await.is_err() {
                return;
            }
        }
        let result = json!({ "v": 1, "t": "prompt_result", "id": frame["id"], "sessionId": session, "runEpoch": epoch_number, "ok": true });
        let mut extra = scripted_events(frame["text"].as_str().unwrap_or_default());
        if let Some(images) = frame["images"].as_array() {
            let kinds: Vec<&str> = images
                .iter()
                .filter_map(|i| i["mimeType"].as_str())
                .collect();
            let shown = format!("images:{}:{}", images.len(), kinds.join(","));
            extra.push(json!({ "k": "text", "text": shown, "seq": 903 }));
        }
        let text = event(json!({ "k": "text", "text": format!("Xin chào {seq}"), "seq": seq }));
        let quiet = event(json!({ "k": "quiescent", "idle": true }));
        if write.write_all(send(result).as_bytes()).await.is_err() {
            return;
        }
        // A model turn takes a while: the host records the run before the turn ends.
        tokio::time::sleep(Duration::from_millis(100)).await;
        for frame in extra.into_iter().map(event).chain([text, quiet]) {
            if write.write_all(send(frame).as_bytes()).await.is_err() {
                return;
            }
        }
    }
}

/// The calls a turn spells out, one per line `@rpc {"method": …, "params": {…}}`.
fn line_rpcs(text: &str, seq: i64) -> Vec<Value> {
    text.lines()
        .filter_map(|line| line.strip_prefix("@rpc "))
        .enumerate()
        .filter_map(|(n, call)| {
            let call: Value = serde_json::from_str(call).ok()?;
            Some(json!({ "v": 1, "t": "rpc", "id": format!("rpc-{seq}-{n}"),
                         "method": call["method"], "params": call["params"] }))
        })
        .collect()
}

/// The correlated call a prompt's text makes the fake extension send, as its native ask would.
fn scripted_rpc(text: &str, question: &str, seq: i64) -> Option<Value> {
    let (method, params) = match text {
        "ask" => (
            "publish_question",
            json!({ "toolCallId": "call-ask", "questions": [ { "id": "q", "question": "Làm tiếp không?",
                    "options": [ { "label": "Có" }, { "label": "Không", "description": "dừng" } ] } ] }),
        ),
        "terminal answer" => (
            "answer_question",
            json!({ "toolCallId": "call-ask", "questionId": question,
                    "answer": { "selectedOptions": ["Không"], "multi": false } }),
        ),
        "cancel ask" => (
            "cancel_question",
            json!({ "toolCallId": "call-ask", "questionId": question, "code": "aborted" }),
        ),
        _ => return None,
    };
    Some(
        json!({ "v": 1, "t": "rpc", "id": format!("rpc-{seq}"), "method": method, "params": params }),
    )
}

/// What a prompt's text makes the fake extension report before its reply.
fn scripted_events(text: &str) -> Vec<Value> {
    let usage = |entry: &str, input: i64| {
        json!({ "k": "usage", "responseId": entry, "model": "m/one", "provider": "p",
                "input": input, "output": 2, "cacheRead": 0, "cacheWrite": 1, "totalTokens": 13,
                "costUsd": 0.5, "contextTokens": 900 })
    };
    let insight = |phase: &str| {
        json!({ "k": "insight", "planMode": "plan",
                "todo": { "phases": [ { "name": phase, "tasks": [] } ] }, "subagents": [] })
    };
    match text {
        // The second u1 is a repeat of the same native entry: it must not count twice.
        "usage" => vec![usage("u1", 10), usage("u1", 10), usage("u2", 4)],
        "insight" => vec![insight("A"), insight("A"), insight("B")],
        _ if text.starts_with("The user answered") => {
            vec![json!({ "k": "text", "text": text, "seq": 902 })]
        }
        _ => Vec::new(),
    }
}

struct Fixture {
    folder: Arc<Folder>,
    home: PathBuf,
    sent: Arc<Mutex<Vec<Value>>>,
    spawned: Spawned,
    killed: Arc<Mutex<Vec<String>>>,
    events: Arc<Mutex<Option<mpsc::Sender<PortEvent>>>>,
    live: Keys,
}

impl Fixture {
    fn open(name: &str) -> Self {
        Self::open_with(name, Vec::new())
    }

    fn open_with(name: &str, catalog: Vec<Value>) -> Self {
        let root = std::env::temp_dir().join(format!("pa-runs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (home, workspace) = (root.join("home"), root.join("ws"));
        std::fs::create_dir_all(&home).expect("home");
        std::fs::create_dir_all(&workspace).expect("workspace");
        let folder = Arc::new(Folder::open(&home, &workspace.to_string_lossy()).expect("open"));
        folder.runs.bind(&folder);
        let sent: Arc<Mutex<Vec<Value>>> = Arc::default();
        let seen = Arc::clone(&sent);
        folder.coordinator.set_sink(Arc::new(move |m: &Value| {
            seen.lock().expect("sent").push(m.clone());
        }));
        let (spawned, killed): (Spawned, Arc<Mutex<Vec<String>>>) =
            (Arc::default(), Arc::default());
        let events: Arc<Mutex<Option<mpsc::Sender<PortEvent>>>> = Arc::default();
        let live: Keys = Arc::default();
        let (s, k, e, l) = (
            Arc::clone(&spawned),
            Arc::clone(&killed),
            Arc::clone(&events),
            Arc::clone(&live),
        );
        folder.runs.configure(Setup {
            factory: Arc::new(move |tx: mpsc::Sender<PortEvent>| {
                *e.lock().expect("events") = Some(tx.clone());
                Arc::new(FakePort {
                    events: tx,
                    spawned: Arc::clone(&s),
                    killed: Arc::clone(&k),
                    live: Arc::clone(&l),
                }) as Arc<dyn ProcessPort>
            }),
            launch: Some(Launch {
                file: "fake-omp".to_owned(),
                args: vec!["--fake".to_owned()],
                extension: "ext.js".to_owned(),
            }),
            catalog: Some(catalog),
        });
        Self {
            folder,
            home,
            sent,
            spawned,
            killed,
            events,
            live,
        }
    }

    async fn run(&self, kind: &str, msg: Value) -> Result<Vec<Value>, Failure> {
        let msg: Map<String, Value> = serde_json::from_value(msg).expect("msg");
        let env = Env {
            dist_dir: std::path::Path::new(""),
            home: &self.home,
        };
        core::run(kind, &msg, Some("r1"), &self.folder, env).await
    }

    fn session(&self, id: &str) -> Value {
        crate::company::coordinator::to_json(&self.folder.store().state().sessions.get(id).cloned())
    }

    fn frames(&self, kind: &str) -> Vec<Value> {
        self.sent
            .lock()
            .expect("sent")
            .iter()
            .filter(|f| f["type"] == kind)
            .cloned()
            .collect()
    }

    fn logged(&self) -> String {
        self.frames("companySessionLog")
            .iter()
            .map(|f| {
                f["entries"][0]["text"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect::<Vec<_>>()
            .join("|")
    }

    async fn until(&self, what: &str, check: impl Fn(&Self) -> bool) {
        // By the clock, not by counting naps: on a virtual machine whose clock steps
        // coarsely, two hundred 25 ms sleeps can end almost at once.
        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            if check(self) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!(
            "timed out waiting for {what}: {:?}",
            self.sent
                .lock()
                .expect("sent")
                .iter()
                .map(|f| f["type"].clone())
                .collect::<Vec<_>>()
        );
    }

    async fn exit(&self, key: &str, code: u32) {
        self.live.lock().expect("live").remove(key);
        let events = self
            .events
            .lock()
            .expect("events")
            .clone()
            .expect("port made");
        events
            .send(PortEvent::Exit {
                key: key.to_owned(),
                code,
            })
            .await
            .expect("exit");
    }
}

fn chat_prompt(text: &str, target: Option<&str>) -> Value {
    let mut prompt =
        json!({ "text": text, "delivery": "prompt", "mode": "chat", "requestId": "p1" });
    if let Some(target) = target {
        prompt["targetSessionId"] = json!(target);
    }
    json!({ "prompt": prompt })
}

// TC-RUNS-01: a chat prompt mints a session, starts omp in a contained PTY through the bridge,
// streams its text, idles it with a handoff; the next prompt reuses the run; a dead child crashes it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_chat_prompt_runs_omp_and_a_dead_child_crashes_its_session() {
    let f = Fixture::open("prompt");
    let replies = f
        .run("companyPromptSubmit", chat_prompt("hello", None))
        .await
        .expect("submit");
    let id = replies[0]["sessionId"]
        .as_str()
        .expect("routed session")
        .to_owned();
    assert_eq!(replies[0]["requestId"], "p1");
    assert_eq!(replies[0]["ok"], true);
    f.until("idle", |f| f.session(&id)["status"] == "idle")
        .await;
    let session = f.session(&id);
    assert_eq!(session["role"], "chat");
    assert_eq!(session["nativeSessionId"], "native-1");
    assert_eq!(session["nativeSessionPath"], NATIVE_FILE);
    assert!(session["handoffArtifactId"].is_string(), "{session}");
    let prompt = f
        .folder
        .store()
        .state()
        .prompts
        .values()
        .next()
        .cloned()
        .expect("prompt");
    assert_eq!(prompt.target_session_id.as_deref(), Some(id.as_str()));
    let deltas = f.frames("companyTextDelta");
    assert_eq!(deltas[0]["text"], "Xin chào 1");
    assert_eq!(deltas[0]["runEpoch"], 1);
    assert_ne!(f.frames("companyStateChanged").len(), 0);
    f.until("idle log", |f| f.logged().contains("Phiên đang rảnh"))
        .await;
    assert!(
        f.logged().starts_with("Phiên đã khởi động."),
        "{}",
        f.logged()
    );
    assert!(f.logged().contains("Xin chào 1"), "{}", f.logged());
    let (key, spec) = f.spawned.lock().expect("spawned")[0].clone();
    assert_eq!(key, format!("{id}:1"));
    assert_eq!(spec.file, "fake-omp");
    assert_eq!(
        &spec.args[..5],
        [
            "--fake",
            "--extension",
            "ext.js",
            "--model",
            session["requestedModel"].as_str().expect("model")
        ]
    );
    assert_eq!(spec.env.get("PIXEL_AGENTS_OMP_BRIDGE_SESSION"), Some(&id));
    assert_eq!(
        spec.env.get("TERM").map(String::as_str),
        Some("xterm-256color")
    );
    assert_eq!(
        spec.env
            .get("PIXEL_AGENTS_OMP_BRIDGE_TOKEN")
            .map(String::len),
        Some(64)
    );

    f.run("companyPromptSubmit", chat_prompt("again", Some(&id)))
        .await
        .expect("again");
    f.until("second delta", |f| f.frames("companyTextDelta").len() == 2)
        .await;
    f.until("idle again", |f| f.session(&id)["status"] == "idle")
        .await;
    assert_eq!(
        f.spawned.lock().expect("spawned").len(),
        1,
        "the live run took the prompt"
    );

    f.exit(&key, 3).await;
    f.until("crashed", |f| f.session(&id)["status"] == "crashed")
        .await;
    f.until("crash log", |f| {
        f.logged().contains("Phiên đã sập (mã thoát 3).")
    })
    .await;
    assert_eq!(
        f.frames("terminalClosed")[0]["reason"],
        "the native process exited with code 3"
    );
    assert!(f.folder.runs.of(&id).is_none());
}

// TC-RUNS-02: a kill stops the live run on purpose (no crash), a restart of the crashed chat
// reopens its OMP file at the next epoch.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kill_is_not_a_crash_and_a_restart_resumes_the_omp_file() {
    let f = Fixture::open("kill");
    let replies = f.run("companyChatNew", json!({})).await.expect("new chat");
    let id = replies[0]["sessionId"]
        .as_str()
        .expect("session")
        .to_owned();
    f.until("live", |f| {
        f.session(&id)["nativeSessionPath"] == NATIVE_FILE
    })
    .await;
    assert_eq!(f.session(&id)["status"], "idle");
    f.run(
        "companySessionControl",
        json!({ "sessionId": id, "action": "kill", "runEpoch": 1 }),
    )
    .await
    .expect("kill");
    assert_eq!(f.session(&id)["status"], "stopped");
    assert_eq!(f.session(&id)["runEpoch"], 2);
    assert_eq!(
        f.killed.lock().expect("killed").as_slice(),
        [format!("{id}:1")]
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        f.session(&id)["status"],
        "stopped",
        "the exit of a stopped run is no crash"
    );
    assert!(
        f.logged()
            .contains("Phiên đã dừng theo yêu cầu của người dùng."),
        "{}",
        f.logged()
    );

    f.run(
        "companySessionControl",
        json!({ "sessionId": id, "action": "restart", "runEpoch": 2 }),
    )
    .await
    .expect("restart");
    assert_eq!(f.session(&id)["runEpoch"], 3);
    let (key, spec) = f.spawned.lock().expect("spawned")[1].clone();
    assert_eq!(key, format!("{id}:3"));
    let resume = spec
        .args
        .iter()
        .position(|a| a == "--resume")
        .expect("resumes");
    assert_eq!(spec.args[resume + 1], NATIVE_FILE);
    f.until("reopened", |f| f.session(&id)["status"] == "idle")
        .await;
    assert!(
        f.logged()
            .contains("Phiên đã được mở lại từ file phiên OMP đã lưu."),
        "{}",
        f.logged()
    );
}

// TC-RUNS-03: two prompts racing to a session with no run start one run; the second waits for
// it and is delivered to it (no second PTY under the same key, no prompt lost).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_double_submit_starts_one_run_and_delivers_both_prompts() {
    let f = Fixture::open("double");
    let replies = f.run("companyChatNew", json!({})).await.expect("new chat");
    let id = replies[0]["sessionId"]
        .as_str()
        .expect("session")
        .to_owned();
    f.until("live", |f| {
        f.session(&id)["nativeSessionPath"] == NATIVE_FILE
    })
    .await;
    f.run(
        "companySessionControl",
        json!({ "sessionId": id, "action": "kill", "runEpoch": 1 }),
    )
    .await
    .expect("kill");
    let dist = std::path::Path::new("");
    let (a, b) = tokio::join!(
        f.folder
            .runs
            .dispatch(&f.folder, &id, "a", "prompt", &[], dist),
        f.folder
            .runs
            .dispatch(&f.folder, &id, "b", "prompt", &[], dist),
    );
    a.expect("first prompt");
    b.expect("second prompt");
    f.until("two deltas", |f| f.frames("companyTextDelta").len() == 2)
        .await;
    assert_eq!(
        f.spawned.lock().expect("spawned").len(),
        2,
        "one run per start"
    );
    f.until("idle", |f| f.session(&id)["status"] == "idle")
        .await;
}
// TC-RUNS-START-RACE-01: a prompt that found no run, because the session's own start had not
// registered it yet, goes to that run; it is not refused with its session left busy.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_prompt_that_loses_the_start_race_goes_to_the_run_that_won() {
    let f = Fixture::open("start-race");
    let id = live_chat(&f).await;
    let mut busy = f.folder.store().state().sessions[&id].clone();
    busy.status = super::CompanySessionStatus::Busy;
    let change = json!({ "entity": "session", "op": "put", "id": id,
                         "value": crate::company::coordinator::to_json(&busy) });
    crate::company::coordinator::commit(
        &f.folder,
        vec![serde_json::from_value(change).expect("change")],
    )
    .expect("busy");
    let prompt = json!({ "requestId": "r-late", "text": "late", "runEpoch": 1 });
    f.folder
        .runs
        .start_with(&f.folder, &busy, prompt, std::path::Path::new(""))
        .await
        .expect("the live run takes the prompt");
    f.until("idle", |f| f.session(&id)["status"] == "idle")
        .await;
    assert_eq!(turns_of(&id), ["late"]);
    assert_eq!(f.spawned.lock().expect("spawned").len(), 1);
}
// TC-RUNS-JOBS-01: the same write for the same run waits once in the folder's job queue (it
// reads the run when it runs), so a burst of events cannot grow the queue.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_burst_of_identical_run_writes_waits_once() {
    let f = Fixture::open("jobs");
    let replies = f.run("companyChatNew", json!({})).await.expect("new chat");
    let id = replies[0]["sessionId"]
        .as_str()
        .expect("session")
        .to_owned();
    // Its queued identity write would count as a second waiting job below.
    identity_settled(&f, &id).await;
    let run = f.folder.runs.of(&id).expect("run");
    let turn = f.folder.coordinator.turn().await;
    for _ in 0..100 {
        f.folder
            .runs
            .enqueue(super::job(&run, "idle", super::record_idle));
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(f.folder.runs.queued_jobs(), 1);
    drop(turn);
    for _ in 0..40 {
        if f.folder.runs.queued_jobs() == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the queued write never ran");
}
// TC-RUNS-IDENTITY-01: a turn can end while an identity write still waits for the queue; that write
// leaves the turn to the idle write behind it, which records the handoff and frees the session's work.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_identity_write_does_not_swallow_the_end_of_a_turn() {
    let f = Fixture::open("late-identity");
    let id = live_chat(&f).await;
    let run = f.folder.runs.of(&id).expect("run");
    let turn = f.folder.coordinator.turn().await;
    let mut busy = f.session(&id);
    busy["status"] = json!("busy");
    let change = json!({ "entity": "session", "op": "put", "id": id, "value": busy });
    crate::company::coordinator::commit(
        &f.folder,
        vec![serde_json::from_value(change).expect("change")],
    )
    .expect("busy");
    // The turn has ended; the identity write is ahead of the idle one.
    run.set_busy(false);
    for (kind, write) in [
        ("identity", super::record_identity as fn(&_, &_) -> _),
        ("idle", super::record_idle),
    ] {
        f.folder.runs.enqueue(super::job(&run, kind, write));
    }
    drop(turn);
    f.until("handoff recorded", |f| {
        f.session(&id)["handoffArtifactId"].is_string()
    })
    .await;
    assert_eq!(f.session(&id)["status"], "idle");
}
// TC-RUNS-USAGE-01 (companyRuntime.ts:1784-1853): usage the run reports is journaled once per
// native entry, in order, on the session's usage record; a repeat changes nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn usage_is_journaled_once_per_native_entry() {
    let f = Fixture::open("usage");
    let replies = f
        .run("companyPromptSubmit", chat_prompt("usage", None))
        .await
        .expect("submit");
    let id = replies[0]["sessionId"]
        .as_str()
        .expect("session")
        .to_owned();
    f.until("idle", |f| f.session(&id)["status"] == "idle")
        .await;
    f.until("usage", |f| {
        f.folder
            .store()
            .state()
            .usage_index
            .get(&id)
            .map_or(0, Vec::len)
            == 2
    })
    .await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let records = crate::company::coordinator::to_json(&f.folder.store().state().usage_index[&id]);
    assert_eq!(records.as_array().map(Vec::len), Some(2), "{records}");
    let first = &records[0];
    assert_eq!(first["nativeSessionId"], "native-1");
    assert_eq!(first["nativeEntryId"], "u1");
    assert_eq!(first["role"], "chat");
    assert_eq!(first["model"], "m/one");
    assert_eq!(first["provider"], "p");
    assert_eq!(first["purpose"], "model_usage");
    assert_eq!(first["input"], 10);
    assert_eq!(first["cacheWrite"], 1);
    assert_eq!(first["totalTokens"], 13);
    assert_eq!(first["costUsd"], 0.5);
    assert_eq!(first["availability"], "cost_reported");
    assert_eq!(first["source"], "provider");
    assert_eq!(first["provenance"], "own_turn");
    assert_eq!(first["runEpoch"], 1);
    assert_eq!(records[1]["nativeEntryId"], "u2");
}

// TC-RUNS-INSIGHT-01 (companyRuntime.ts:1858-1893): the newest insight lands on the session;
// a push with the same content is not journaled again (Node chains every push; here a push that
// arrives while the write waits replaces it).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_newest_insight_lands_on_the_session_once() {
    let f = Fixture::open("insight");
    let replies = f
        .run("companyPromptSubmit", chat_prompt("insight", None))
        .await
        .expect("submit");
    let id = replies[0]["sessionId"]
        .as_str()
        .expect("session")
        .to_owned();
    f.until("insight B", |f| {
        f.session(&id)["insight"]["todo"]["phases"][0]["name"] == "B"
    })
    .await;
    // The store is written before the change is pushed: wait for the push as well.
    f.until("insight B pushed", |f| {
        f.frames("companyStateChanged")
            .iter()
            .any(|frame| frame.to_string().contains(r#""name":"B""#))
    })
    .await;
    let insight = &f.session(&id)["insight"];
    assert_eq!(insight["planMode"], "plan");
    assert!(insight["observedAt"].is_string());
    // Every later session write carries the insight along, so count the writes that change it.
    let mut seen: Vec<String> = Vec::new();
    for frame in f.frames("companyStateChanged") {
        let text = frame.to_string();
        let Some(at) = text.find("\"insight\":") else {
            continue;
        };
        let insight = text[at..]
            .split("\"planMode\"")
            .next()
            .unwrap_or_default()
            .to_owned();
        if seen.last() != Some(&insight) {
            seen.push(insight);
        }
    }
    // A push that arrives while the write waits replaces it (newest wins), so A may be skipped.
    assert!(
        (1..=2).contains(&seen.len()),
        "the repeat of A is not journaled: {seen:?}"
    );
}
/// A pending question the live run of `session` asked at epoch 1.
fn ask(f: &Fixture, session: &str, native_call: Option<&str>) {
    let mut question = json!({
        "id": "qa", "sessionId": session, "runEpoch": 1, "kind": "clarification", "title": "Q",
        "questions": [ { "id": "q1", "question": "Chọn?", "options": [ { "label": "A" }, { "label": "B" } ] } ],
        "status": "pending", "createdAt": "2026-12-20T00:00:00.000Z"
    });
    if let Some(call) = native_call {
        question["nativeToolCallId"] = json!(call);
    }
    let change = json!({ "entity": "question", "op": "put", "id": "qa", "value": question });
    let change = serde_json::from_value(change).expect("change");
    crate::company::coordinator::commit(&f.folder, vec![change]).expect("seed");
}

fn deltas(f: &Fixture) -> Vec<String> {
    f.frames("companyTextDelta")
        .iter()
        .map(|d| d["text"].as_str().unwrap_or_default().to_owned())
        .collect()
}

/// Waits until a newly opened session's run wrote its identity twice: once by the start, once by
/// the job its native `session` event queued. The start's own write may already carry the native
/// path, so seeing the path does not mean the job ran; it would then put a fresh `lastUsedAt`
/// over one a test has backdated ([`age`]).
async fn identity_settled(f: &Fixture, id: &str) {
    f.until("both identity writes", |f| {
        f.frames("companyStateChanged")
            .iter()
            .filter_map(|frame| frame["changes"].as_array())
            .flatten()
            .filter(|change| change["id"] == id && change["value"]["effectiveModel"].is_string())
            .count()
            >= 2
    })
    .await;
    assert_eq!(f.session(id)["nativeSessionPath"], NATIVE_FILE);
}

async fn live_chat(f: &Fixture) -> String {
    let replies = f.run("companyChatNew", json!({})).await.expect("new chat");
    let id = replies[0]["sessionId"]
        .as_str()
        .expect("session")
        .to_owned();
    identity_settled(f, &id).await;
    f.until("idle", |f| f.session(&id)["status"] == "idle")
        .await;
    id
}

fn answer() -> Value {
    json!({ "answer": { "requestId": "a1", "questionId": "qa", "runEpoch": 1,
                        "answers": { "q1": { "selectedIndices": [1], "text": "thêm", "isOther": false } } } })
}

// TC-RUNS-ANSWER-01 (companyRuntime.ts:2292-2320): a board answer to a native ask closes that
// dialog in the live run with the chosen labels; no second turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_board_answer_closes_the_native_dialog_of_the_live_run() {
    let f = Fixture::open("answer-native");
    let id = live_chat(&f).await;
    ask(&f, &id, Some("call-1"));
    f.run("companyQuestionAnswer", answer())
        .await
        .expect("answer");
    f.until("answer delivered", |f| {
        deltas(f).iter().any(|d| d.starts_with("answered:"))
    })
    .await;
    let delivered = deltas(&f)
        .into_iter()
        .find(|d| d.starts_with("answered:"))
        .expect("answer");
    let answers: Value = serde_json::from_str(&delivered["answered:".len()..]).expect("json");
    assert_eq!(
        answers,
        json!([ { "id": "q1", "selectedOptions": ["B"], "customInput": "thêm", "multi": false } ])
    );
    f.until("log", |f| {
        f.logged().contains("Người dùng đã trả lời câu hỏi.")
    })
    .await;
    assert!(
        !deltas(&f)
            .iter()
            .any(|d| d.starts_with("The user answered"))
    );
}

// TC-RUNS-ANSWER-02 (companyRuntime.ts:2321-2337): an answer to a board question reaches the live
// run as a follow-up turn naming the chosen labels.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_board_question_answer_is_a_follow_up_turn() {
    let f = Fixture::open("answer-turn");
    let id = live_chat(&f).await;
    ask(&f, &id, None);
    f.run("companyQuestionAnswer", answer())
        .await
        .expect("answer");
    f.until("follow-up", |f| {
        deltas(f).iter().any(|d| d.starts_with("The user answered"))
    })
    .await;
    assert!(
        deltas(&f).contains(&"The user answered Q:\nq1: B — thêm".to_owned()),
        "{:?}",
        deltas(&f)
    );
    f.until("idle again", |f| f.session(&id)["status"] == "idle")
        .await;
}

// TC-RUNS-PAUSE-01 (companyRuntime.ts:2385-2393, processSupervisor pause): a live run is aborted
// and, once quiet, recorded paused; resume hands the same process its next turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_live_run_pauses_and_resumes_on_its_own_process() {
    let f = Fixture::open("pause");
    let id = live_chat(&f).await;
    f.run(
        "companySessionControl",
        json!({ "sessionId": id, "action": "pause", "runEpoch": 1 }),
    )
    .await
    .expect("pause");
    assert_eq!(f.session(&id)["status"], "paused");
    f.until("abort reached the run", |f| {
        deltas(f).contains(&"aborted".to_owned())
    })
    .await;
    f.until("pause log", |f| f.logged().contains("Phiên đã tạm dừng."))
        .await;
    let before = deltas(&f).len();
    f.run(
        "companySessionControl",
        json!({ "sessionId": id, "action": "resume", "runEpoch": 1 }),
    )
    .await
    .expect("resume");
    f.until("resumed turn", |f| deltas(f).len() > before).await;
    f.until("idle", |f| f.session(&id)["status"] == "idle")
        .await;
    assert_eq!(
        f.spawned.lock().expect("spawned").len(),
        1,
        "the same process"
    );
    assert_eq!(f.session(&id)["runEpoch"], 1);
    f.until("resume log", |f| f.logged().contains("Phiên đã tiếp tục."))
        .await;
}
/// Backdates a session's last use so the pool counts it idle long enough.
fn age(f: &Fixture, id: &str) {
    let mut value = f.session(id);
    value["lastUsedAt"] = json!("2020-01-01T00:00:00.000Z");
    let change = json!({ "entity": "session", "op": "put", "id": id, "value": value });
    crate::company::coordinator::commit(
        &f.folder,
        vec![serde_json::from_value(change).expect("change")],
    )
    .expect("age");
}

// TC-RUNS-PARK-01 (companyRuntime.ts:3532-3583): the sweep parks a live run that is idle long
// enough with nothing outstanding; a recently used one stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_sweep_parks_only_runs_idle_long_enough() {
    let f = Fixture::open("park");
    let old = live_chat(&f).await;
    let fresh = live_chat(&f).await;
    age(&f, &old);
    crate::company::sweep::park_idle_sessions(&f.folder).await;
    assert_eq!(f.session(&old)["status"], "parked");
    assert!(f.folder.runs.of(&old).is_none());
    assert_eq!(f.session(&fresh)["status"], "idle");
    assert!(f.folder.runs.of(&fresh).is_some());
    f.until("park log", |f| {
        f.logged().contains("Phiên đã đậu sau thời gian rảnh.")
    })
    .await;
}

// TC-RUNS-PARK-02: the sweep runs on its own every interval while the folder is open.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_park_sweep_runs_on_a_timer() {
    let f = Fixture::open("park-timer");
    let id = live_chat(&f).await;
    age(&f, &id);
    crate::company::sweep::start_park_sweep(&f.folder, Duration::from_millis(50));
    f.until("parked", |f| f.session(&id)["status"] == "parked")
        .await;
}

/// Gives the folder's terminal gateway a fake PTY whose runs are live exactly while the folder
/// holds them, then attaches a viewer to the session's run at epoch 1; the lease it was granted.
async fn view(f: &Fixture, id: &str) -> String {
    let weak = Arc::downgrade(&f.folder);
    f.folder.terminal.configure(
        Arc::new(crate::company::gateway::tests::FakeControl::default()),
        Arc::new(move |s: &str, e: f64| {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "test epochs are small integers"
            )]
            let epoch = e as i64;
            weak.upgrade()
                .is_some_and(|f| f.runs.live(s, epoch).is_some())
        }),
    );
    f.folder
        .terminal
        .attach(&f.folder, id, 1.0, (None, None), |_| {})
        .await
        .expect("attach")
        .lease_id
}

// TC-RUNS-PARK-03 (companyRuntime.ts:3556-3564): the sweep leaves a run alone while a viewer holds
// its terminal (parking kills the process the user is typing into); once detached it parks.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_sweep_does_not_park_a_run_someone_is_viewing() {
    let f = Fixture::open("park-viewed");
    let id = live_chat(&f).await;
    age(&f, &id);
    let lease = view(&f, &id).await;
    crate::company::sweep::park_idle_sessions(&f.folder).await;
    assert_eq!(f.session(&id)["status"], "idle");
    assert!(
        f.folder.runs.of(&id).is_some(),
        "the viewed run keeps its process"
    );
    f.folder.terminal.detach(&id, 1.0, &lease).expect("detach");
    crate::company::sweep::park_idle_sessions(&f.folder).await;
    assert_eq!(f.session(&id)["status"], "parked");
}

// TC-RUNS-PARK-04 (companyRuntime.ts:2050): parking one idle session to free a PTY slot skips a
// session whose terminal has a viewer.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn parking_for_a_slot_skips_a_viewed_session() {
    let f = Fixture::open("park-one-viewed");
    let id = live_chat(&f).await;
    let _lease = view(&f, &id).await;
    assert!(!f.folder.runs.park_one_idle(&f.folder).await);
    assert_eq!(f.session(&id)["status"], "idle");
    assert!(f.folder.runs.of(&id).is_some());
}

// TC-RUNS-LOCK-01 (review P1, fixed in 8af364fd): the sweep's viewer check (`Runs::viewed`) and a
// terminal attach (`Gateway::attach` re-checks the held leases against the live runs) take the run
// map and the lease map; many rounds of both at once must finish, whatever the order.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_viewer_check_and_an_attach_never_deadlock() {
    const ROUNDS: usize = 3000;
    let f = Fixture::open("lock-order");
    let id = live_chat(&f).await;
    // A held lease: every attach below checks it against the runs.
    let _ = view(&f, &id).await;
    let (done, finished) = std::sync::mpsc::channel();
    let sweep = {
        let (folder, done) = (Arc::clone(&f.folder), done.clone());
        move || {
            for _ in 0..ROUNDS {
                let _ = folder.runs.viewed(&folder);
            }
            let _ = done.send("sweep");
        }
    };
    let attach = {
        let (folder, id) = (Arc::clone(&f.folder), id.clone());
        move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime");
            runtime.block_on(async {
                for _ in 0..ROUNDS {
                    let attached = folder
                        .terminal
                        .attach(&folder, &id, 1.0, (None, None), |_| {});
                    attached.await.expect("attach");
                }
            });
            let _ = done.send("attach");
        }
    };
    // Plain threads: a deadlock blocks them, not the runtime that has to report it.
    std::thread::spawn(sweep);
    std::thread::spawn(attach);
    for _ in 0..2 {
        finished
            .recv_timeout(Duration::from_secs(30))
            .expect("the sweep and the attach both finish (no lock-order deadlock)");
    }
}

// TC-RUNS-FORGET-01 (companyRuntime.ts:1527,1638 `forgetRun`): a run that exits takes its viewer
// lease with it, and the host's viewer claim goes once `terminalClosed` was sent; a run stopped on
// purpose drops its lease before the kill.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_ended_run_forgets_its_viewers() {
    let f = Fixture::open("forget-viewers");
    let id = live_chat(&f).await;
    let _ = view(&f, &id).await;
    let ask = |command: &'static str, body: Value| {
        let mut params =
            json!({ "privileged": true, "executionAllowed": true, "clientId": "follower-1" });
        for (key, value) in body.as_object().cloned().unwrap_or_default() {
            params[key] = value;
        }
        let (folder, home) = (Arc::clone(&f.folder), f.home.clone());
        async move {
            let env = Env {
                dist_dir: std::path::Path::new(""),
                home: &home,
            };
            folder.host.answer(&folder, env, command, &params).await
        }
    };
    ask("company.events.subscribe", json!({ "leaseId": "sub-1" }))
        .await
        .expect("subscribe");
    let attached = ask(
        "terminal.attach",
        json!({ "sessionId": id, "runEpoch": 1, "leaseId": "sub-1" }),
    )
    .await
    .expect("attach");
    let lease = attached["leaseId"].as_str().expect("lease").to_owned();
    f.exit(&crate::company::gateway::key(&id, 1.0), 3).await;
    f.until("crashed", |f| f.session(&id)["status"] == "crashed")
        .await;
    assert!(
        !f.folder.terminal.has_viewer(&id, 1.0),
        "the lease went with the run"
    );
    let write = json!({ "sessionId": id, "runEpoch": 1, "data": "ls", "leaseId": lease });
    assert_eq!(
        ask("terminal.write", write)
            .await
            .expect_err("claim dropped"),
        "company_terminal_lease_denied"
    );

    let other = live_chat(&f).await;
    let _ = view(&f, &other).await;
    let run = f.folder.runs.of(&other).expect("live");
    f.folder.runs.stop(&f.folder, &run).await;
    assert!(!f.folder.terminal.has_viewer(&other, 1.0));
}

/// The owner's broker command `command` from a follower, as `host.rs` answers it.
async fn host_ask(f: &Fixture, command: &str, body: Value) -> Result<Value, String> {
    let mut params =
        json!({ "privileged": true, "executionAllowed": true, "clientId": "follower-1" });
    for (key, value) in body.as_object().cloned().unwrap_or_default() {
        params[key] = value;
    }
    let env = Env {
        dist_dir: std::path::Path::new(""),
        home: &f.home,
    };
    f.folder.host.answer(&f.folder, env, command, &params).await
}

// TC-SQUAD-CHAT-01 (workspaceCompanyHost.ts:787-810, companyRuntime.ts:1210-1222,3545-3555): a
// follower opens a squad session for a role in a named workstream; it parks once idle long enough,
// and the same key reopens the same session; a plain chat is no squad session and does not park.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_squad_session_opens_for_its_role_parks_and_reopens_by_key() {
    let f = Fixture::open("squad-chat");
    let opened = host_ask(
        &f,
        "company.chat.new",
        json!({ "role": "worker", "workstreamKey": "squad:repo:worker" }),
    )
    .await
    .expect("open squad");
    let id = opened["sessionId"].as_str().expect("session").to_owned();
    assert_eq!(f.session(&id)["role"], "worker");
    assert_eq!(f.session(&id)["workstreamId"], "squad:repo:worker");
    identity_settled(&f, &id).await;
    f.until("idle", |f| f.session(&id)["status"] == "idle")
        .await;
    assert!(
        f.folder.runs.of(&id).is_some(),
        "a run waits for the first prompt"
    );
    let early = host_ask(&f, "company.session.parkSquad", json!({ "id": id }))
        .await
        .expect("park");
    assert_eq!(early, json!({ "parked": false }), "not idle long enough");
    age(&f, &id);
    let parked = host_ask(&f, "company.session.parkSquad", json!({ "id": id }))
        .await
        .expect("park");
    assert_eq!(parked, json!({ "parked": true }));
    assert_eq!(f.session(&id)["status"], "parked");
    assert!(f.folder.runs.of(&id).is_none());
    let again = host_ask(
        &f,
        "company.chat.new",
        json!({ "role": "worker", "workstreamKey": "squad:repo:worker" }),
    )
    .await
    .expect("reopen");
    assert_eq!(
        again["sessionId"],
        json!(id),
        "the key reuses the parked session"
    );
    f.until("live again", |f| f.folder.runs.of(&id).is_some())
        .await;

    let unnamed = host_ask(&f, "company.chat.new", json!({ "role": "qa" }))
        .await
        .expect("open qa");
    let qa = unnamed["sessionId"].as_str().expect("session").to_owned();
    let workstream = f.session(&qa)["workstreamId"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    assert!(workstream.starts_with("squad-"), "{workstream}");

    let chat = live_chat(&f).await;
    age(&f, &chat);
    let refused = host_ask(&f, "company.session.parkSquad", json!({ "id": chat }))
        .await
        .expect("park chat");
    assert_eq!(
        refused,
        json!({ "parked": false }),
        "a chat is no squad session"
    );
    assert_eq!(f.session(&chat)["status"], "idle");
}

// TC-SQUAD-REVERSE-01 (rust/workItems.ts:285-318,354-364): the slices' submit, openChat, park
// and wake reach the folder's runtime: a compact squad's chat takes a prompt; a role session
// parks and wakes as the same session in its checkout.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_squad_slice_reverse_calls_drive_the_runtime() {
    let f = Fixture::open("squad-reverse");
    let dist = std::path::Path::new("");
    let call = |method: &'static str, params: Value| {
        let folder = Arc::clone(&f.folder);
        async move { crate::company::chat::squad_reverse(&folder, dist, method, &params).await }
    };
    // A compact squad works in a chat session under its item's role key (no contract).
    let opened = call(
        "openChat",
        json!({ "cwd": f.folder.path, "role": "chat", "workstreamKey": "squad:worker:r" }),
    )
    .await
    .expect("openChat");
    let chat = opened.as_str().expect("session id").to_owned();
    f.until("idle", |f| f.session(&chat)["status"] == "idle")
        .await;
    call(
        "submit",
        json!({ "sessionId": chat, "text": "hello", "mode": "chat", "requestId": "sq-1" }),
    )
    .await
    .expect("submit");
    f.until("delta", |f| !f.frames("companyTextDelta").is_empty())
        .await;

    let cwd =
        crate::company::chat::resolve_folder_cwd(&f.folder.path, &f.folder.path).expect("cwd");
    let key = pa_domain::company::work_items::scheduler::squad_workstream_key(
        pa_protocol::messages::CompanyRole::Worker,
        &cwd,
    );
    let opened = call(
        "openChat",
        json!({ "cwd": cwd, "role": "worker", "workstreamKey": key }),
    )
    .await
    .expect("openChat worker");
    let id = opened.as_str().expect("session id").to_owned();
    // The run's identity is recorded before the session counts as idle long enough.
    identity_settled(&f, &id).await;
    f.until("worker idle", |f| f.session(&id)["status"] == "idle")
        .await;
    age(&f, &id);
    let parked = call("park", json!({ "sessionId": id }))
        .await
        .expect("park");
    assert_eq!(parked, json!(true));
    assert_eq!(f.session(&id)["status"], "parked");
    call("wake", json!({ "sessionId": id }))
        .await
        .expect("wake");
    f.until("woken", |f| f.folder.runs.of(&id).is_some()).await;
    assert_ne!(f.session(&id)["status"], "parked");
    assert_eq!(
        call("wake", json!({ "sessionId": "unknown" }))
            .await
            .expect("unknown"),
        Value::Null,
        "a session that is not parked is left alone"
    );
}

// TC-SEED-01 (companyRuntime.ts:3479-3500): a folder with no verification profile gets the ones
// its workspace offers; one that has profiles keeps them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn verification_profiles_are_seeded_once_from_the_workspace() {
    let f = Fixture::open("seed");
    let root = std::path::PathBuf::from(&f.folder.path);
    std::fs::write(
        root.join("package.json"),
        r#"{"name":"d","scripts":{"build":"node b.mjs"}}"#,
    )
    .expect("manifest");
    crate::company::sweep::seed_verification_profiles(&f.folder).await;
    let profiles = |f: &Fixture| {
        crate::company::coordinator::to_json(
            &f.folder.store().state().settings.verification_profiles,
        )
    };
    assert_eq!(
        profiles(&f)["build"]["commands"][0]["argv"],
        json!(["b.mjs"])
    );
    std::fs::write(
        root.join("package.json"),
        r#"{"name":"d","scripts":{"test":"node t.mjs"}}"#,
    )
    .expect("manifest");
    crate::company::sweep::seed_verification_profiles(&f.folder).await;
    assert!(
        profiles(&f).get("test").is_none(),
        "seeded only while empty"
    );
}

/// A catalog whose one model takes images with its credentials set.
fn image_catalog() -> Vec<Value> {
    vec![
        json!({ "id": "p/vision", "provider": "p", "model": "vision", "thinking": [],
                 "acceptsImages": true, "credentialsConfigured": true }),
    ]
}

fn attach(f: &Fixture, media_type: &str, bytes: &[u8]) -> Value {
    let id = f
        .folder
        .store()
        .write_artifact(bytes, media_type)
        .expect("artifact");
    json!({ "artifactId": id, "fileName": "a.png", "mediaType": media_type,
            "byteLength": bytes.len(), "sha256": "0".repeat(64) })
}

fn with_attachments(text: &str, attachments: &[Value]) -> Value {
    let mut prompt = chat_prompt(text, None);
    prompt["prompt"]["attachments"] = json!(attachments);
    prompt
}

// TC-RUNS-ATTACH-01 (companyRuntime.ts:1240-1324): an image attachment reaches the run as
// content of its turn, read back from the store.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_image_attachment_reaches_the_run_with_its_turn() {
    let f = Fixture::open_with("attach", image_catalog());
    // The bridge checks the bytes against the media type: a real PNG signature.
    let image = attach(&f, "image/png", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR");
    f.run("companyPromptSubmit", with_attachments("xem ảnh", &[image]))
        .await
        .expect("submit");
    f.until("images", |f| {
        deltas(f).iter().any(|d| d.starts_with("images:"))
    })
    .await;
    assert!(
        deltas(&f).contains(&"images:1:image/png".to_owned()),
        "{:?}",
        deltas(&f)
    );
}

// TC-RUNS-ATTACH-02 (companyCoordinatorRuntime.ts:1635-1643, companyRuntime.ts:1302): with no
// model that takes images nothing is written; a file the run cannot take is refused unsent.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn attachments_the_runtime_cannot_carry_are_refused() {
    let f = Fixture::open("attach-none");
    let image = attach(&f, "image/png", b"PNG");
    let refused = f
        .run("companyPromptSubmit", with_attachments("xem", &[image]))
        .await
        .expect_err("no model takes images");
    assert_eq!(refused.code, "attachments_unsupported");
    assert_eq!(f.folder.store().state().prompts.len(), 0);

    let f = Fixture::open_with("attach-text", image_catalog());
    let text = attach(&f, "text/plain", b"hi");
    let refused = f
        .run("companyPromptSubmit", with_attachments("đọc", &[text]))
        .await
        .expect_err("not an image");
    assert_eq!(refused.code, "attachment_delivery_unsupported");
    assert!(
        f.spawned.lock().expect("spawned").is_empty(),
        "nothing was sent"
    );
}

/// Sends one chat turn to a live session and waits until the run is idle again.
async fn turn(f: &Fixture, id: &str, text: &str) {
    let mut prompt = chat_prompt(text, Some(id));
    prompt["prompt"]["requestId"] = json!(format!("turn-{text}"));
    prompt["prompt"]["delivery"] = json!("follow_up");
    f.run("companyPromptSubmit", prompt).await.expect("turn");
    f.until("idle", |f| f.session(id)["status"] == "idle").await;
}

fn rpc_results(f: &Fixture) -> Vec<String> {
    deltas(f)
        .into_iter()
        .filter(|d| d.starts_with("rpc:"))
        .collect()
}

fn the_question(f: &Fixture) -> Value {
    let questions = f.folder.store().state().questions.clone();
    assert_eq!(questions.len(), 1, "{questions:?}");
    serde_json::to_value(questions.values().next().expect("question")).expect("json")
}

// TC-RUNS-RPC-01 (companyRuntime.ts:2539-2598): a chat run's native ask is recorded as the one
// pending clarification both surfaces share, before the dialog hears its id.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_native_ask_is_recorded_before_the_dialog_hears_its_id() {
    let f = Fixture::open("rpc-ask");
    let id = live_chat(&f).await;
    turn(&f, &id, "ask").await;
    f.until("rpc answered", |f| !rpc_results(f).is_empty())
        .await;
    let question = the_question(&f);
    assert_eq!(
        rpc_results(&f),
        vec![format!("rpc:{{\"questionId\":{}}}", question["id"])]
    );
    assert_eq!(question["status"], "pending");
    assert_eq!(question["kind"], "clarification");
    assert_eq!(question["sessionId"], json!(id));
    assert_eq!(question["runEpoch"], 1);
    assert_eq!(question["nativeToolCallId"], "call-ask");
    assert_eq!(question["title"], "Làm tiếp không?");
    assert_eq!(
        question["questions"],
        json!([ { "id": "q", "question": "Làm tiếp không?",
                  "options": [ { "label": "Có" }, { "label": "Không", "description": "dừng" } ] } ])
    );
    f.until("log", |f| {
        f.logged().contains("Hỏi người dùng: Làm tiếp không?")
    })
    .await;
}

// TC-RUNS-RPC-02 (companyRuntime.ts:2607-2661): an answer typed in the terminal is recorded once
// and not sent back to the dialog that gave it; a second answer learns the stored one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_terminal_answer_is_recorded_once_and_not_echoed() {
    let f = Fixture::open("rpc-answer");
    let id = live_chat(&f).await;
    turn(&f, &id, "ask").await;
    f.until("asked", |f| rpc_results(f).len() == 1).await;
    turn(&f, &id, "terminal answer").await;
    f.until("recorded", |f| rpc_results(f).len() == 2).await;
    assert_eq!(rpc_results(&f)[1], r#"rpc:{"status":"recorded"}"#);
    let question = the_question(&f);
    assert_eq!(question["status"], "answered");
    assert_eq!(
        question["answer"]["answers"]["q"]["selectedIndices"],
        json!([1])
    );
    f.until("log", |f| {
        f.logged().contains("Người dùng đã trả lời câu hỏi.")
    })
    .await;
    let mut again = chat_prompt("terminal answer", Some(&id));
    again["prompt"]["requestId"] = json!("turn-again");
    again["prompt"]["delivery"] = json!("follow_up");
    f.run("companyPromptSubmit", again).await.expect("turn");
    f.until("resolved", |f| rpc_results(f).len() == 3).await;
    assert_eq!(
        rpc_results(&f)[2],
        r#"rpc:{"answers":[{"id":"q","multi":false,"selectedOptions":["Không"]}],"status":"already_resolved"}"#
    );
    assert!(
        !deltas(&f).iter().any(|d| d.starts_with("answered:")),
        "no echo"
    );
}

// TC-RUNS-RPC-03 (companyRuntime.ts:2663-2692): a dialog withdrawn unanswered cancels its
// question; a withdrawal is never a yes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_withdrawn_dialog_cancels_its_question() {
    let f = Fixture::open("rpc-cancel");
    let id = live_chat(&f).await;
    turn(&f, &id, "ask").await;
    f.until("asked", |f| rpc_results(f).len() == 1).await;
    turn(&f, &id, "cancel ask").await;
    f.until("cancelled", |f| rpc_results(f).len() == 2).await;
    assert_eq!(rpc_results(&f)[1], r#"rpc:{"cancelled":true}"#);
    let question = the_question(&f);
    assert_eq!(question["status"], "cancelled");
    assert!(question["resolvedAt"].is_string());
    assert!(question.get("answer").is_none());
}

// TC-RUNS-PARK-03 (companyRuntime.ts:1276): a turn that waited for the queue while the sweep
// parked its run starts a fresh run instead of writing busy over parked on a stopped one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_queued_behind_a_park_starts_a_fresh_run() {
    let f = Fixture::open("park-race");
    let id = live_chat(&f).await;
    let run = f.folder.runs.live(&id, 1).expect("live run");
    let turn = f.folder.coordinator.turn().await;
    let (folder, session) = (Arc::clone(&f.folder), id.clone());
    let queued = tokio::spawn(async move {
        let dist = std::path::Path::new("");
        folder
            .runs
            .dispatch(&folder, &session, "sau khi đậu", "prompt", &[], dist)
            .await
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    // What the sweep's park does under the queue, while the turn above waits for it.
    f.folder.runs.stop(&f.folder, &run).await;
    let mut parked = f.session(&id);
    parked["status"] = json!("parked");
    let change = json!({ "entity": "session", "op": "put", "id": id, "value": parked });
    crate::company::coordinator::commit(
        &f.folder,
        vec![serde_json::from_value(change).expect("change")],
    )
    .expect("parked");
    drop(turn);
    queued.await.expect("join").expect("the turn is delivered");
    f.until("fresh run idle", |f| f.session(&id)["status"] == "idle")
        .await;
    assert_eq!(f.spawned.lock().expect("spawned").len(), 2, "a fresh run");
}

// TC-RUNS-USAGE-02: a negative token count is not a count; the record keeps 0 for it.
#[test]
fn a_negative_token_count_is_no_count() {
    let event = json!({ "input": -5, "output": 7.9 });
    assert_eq!(super::count_field(&event, "input"), None);
    assert_eq!(super::count_field(&event, "output"), Some(7));
}

pub(super) fn company_prompt(text: &str, delivery: &str, target: Option<&str>) -> Value {
    let mut prompt =
        json!({ "text": text, "delivery": delivery, "mode": "company", "requestId": "p1" });
    if let Some(target) = target {
        prompt["targetSessionId"] = json!(target);
    }
    json!({ "prompt": prompt })
}

// TC-COMPANY-PROMPT-01: a company prompt opens a workstream at the Director, whose first turn is
// the role brief, the fragment table and the verbatim prompt; a follow-up to that Director is a
// planning turn too (Node plans every company prompt a Director takes), after its idle handoff.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_company_prompt_reaches_the_director_with_its_role_brief() {
    let f = Fixture::open("company-prompt");
    let replies = f
        .run(
            "companyPromptSubmit",
            company_prompt("Làm trang chủ", "prompt", None),
        )
        .await
        .expect("submit");
    let id = replies[0]["sessionId"].as_str().expect("routed").to_owned();
    f.until("idle", |f| f.session(&id)["status"] == "idle")
        .await;
    let session = f.session(&id);
    assert_eq!(session["role"], "director");
    let prompt = f
        .folder
        .store()
        .state()
        .prompts
        .values()
        .next()
        .cloned()
        .expect("prompt");
    let short: String = prompt.id.chars().take(8).collect();
    assert_eq!(session["workstreamId"], format!("ws-{short}"));
    assert_eq!(
        prompt.routing_reason.as_deref(),
        Some(
            "Không có hợp đồng hay workstream đã duyệt nào khớp với prompt này, nên Director mở một workstream mới."
        )
    );
    let first = turns_of(&id).first().cloned().expect("first turn");
    let fragment = &prompt.fragments[0];
    assert!(
        first.starts_with(&format!(
            "{}\n\n# Role: director\n",
            crate::company::briefs::COMMON
        )),
        "{first}"
    );
    assert!(
        first.contains("\n## Current work\n\nPlan the Contract for prompt "),
        "{first}"
    );
    assert!(
        first.contains(&format!("\n\n- fragment {} (chars 0-13): Làm trang chủ\n\nVerification profiles: none were discovered", fragment.id)),
        "{first}"
    );
    assert!(
        first.ends_with(&format!(
            "\n\n--- user prompt {} (verbatim) ---\nLàm trang chủ\n",
            prompt.id
        )),
        "{first}"
    );

    a_director_follow_up_is_a_planning_turn_after_its_handoff(&f, &id, &session, &prompt.id).await;
}

/// The second half of TC-COMPANY-PROMPT-01.
async fn a_director_follow_up_is_a_planning_turn_after_its_handoff(
    f: &Fixture,
    id: &str,
    session: &Value,
    first_prompt: &str,
) {
    f.run(
        "companyPromptSubmit",
        company_prompt("tiếp", "follow_up", Some(id)),
    )
    .await
    .expect("follow-up");
    f.until("second turn", |_| turns_of(id).len() == 2).await;
    let artifact = session["handoffArtifactId"]
        .as_str()
        .expect("handoff")
        .to_owned();
    let page = f
        .folder
        .store()
        .read_artifact(&artifact, 0.0, 65536.0)
        .expect("artifact");
    let handoff = String::from_utf8(
        base64::Engine::decode(
            &base64::engine::general_purpose::STANDARD,
            &page.data_base64,
        )
        .expect("base64"),
    )
    .expect("utf8");
    let second = turns_of(id)[1].clone();
    let follow = f
        .folder
        .store()
        .state()
        .prompts
        .values()
        .find(|p| p.id != first_prompt)
        .cloned()
        .expect("second prompt");
    assert!(
        second.starts_with(crate::company::briefs::COMMON),
        "{second}"
    );
    assert!(
        second.contains(&format!(
            "\n## Current work\n\n{handoff}\n\nPlan the Contract for prompt {}.",
            follow.id
        )),
        "{second}"
    );
    assert!(
        second.ends_with(&format!(
            "--- user prompt {} (verbatim) ---\ntiếp\n",
            follow.id
        )),
        "{second}"
    );
}

#[path = "roles_tests.rs"]
mod roles;
