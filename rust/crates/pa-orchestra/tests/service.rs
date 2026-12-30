//! The service with real processes: the fake claude of `tests/support/fake_claude.rs`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pa_orchestra::RemoteUpdate;
use pa_orchestra::contract::defaults::Defaults;
use pa_orchestra::service::{Config, Moved, OmpProgram, Service, SessionCheck, View};
use pa_orchestra::wire::{
    App, ChatBody, ChatItem, Command, Engine, JobState, Orchestra, OrchestraState, ServerMessage,
};
use pa_os::supervisor::{NativeOs, ProbeResult, ProcessOs};
use serde_json::{Value, json};

const STREAM: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../contract/orchestra/claude-stream.jsonl"
);
const LONG: Duration = Duration::from_mins(1);

struct Lab {
    root: PathBuf,
    service: Arc<Service>,
    view: View,
    last: Vec<Orchestra>,
}

fn config(root: &std::path::Path, idle: Duration) -> Config {
    Config {
        file: root.join("home").join("orchestra.json"),
        claude: env!("CARGO_BIN_EXE_pa-fake-claude").into(),
        extra_args: vec!["--extra".to_owned()],
        idle,
        omp: Some(OmpProgram {
            program: env!("CARGO_BIN_EXE_pa-fake-claude").into(),
            args: vec!["--prefix".to_owned()],
        }),
        sessions: None,
    }
}

/// The same home started again. A test beside this one may be between its fork and its exec, and
/// holds the lock for that moment.
async fn restart(root: &std::path::Path) -> Arc<Service> {
    started_again(root, LONG).await
}

async fn started_again(root: &std::path::Path, idle: Duration) -> Arc<Service> {
    for _ in 0..100 {
        if let Ok(service) = Service::start(config(root, idle)).await {
            service.set_conductor_limit(3);
            return service;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    Service::start(config(root, idle)).await.unwrap()
}

impl Lab {
    async fn new(idle: Duration) -> Self {
        let id = pa_os::system::random_uuid().unwrap();
        let root = std::env::temp_dir().join(format!("pa-orchestra-service-{id}"));
        std::fs::create_dir_all(root.join("dự án")).unwrap();
        let service = Service::start(config(&root, idle)).await.unwrap();
        // Without a limit two starts are far apart; most of these tests do not wait for that.
        service.set_conductor_limit(3);
        let view = service.view();
        let lab = Self {
            root,
            service,
            view,
            last: Vec::new(),
        };
        lab.run(Command::Create {
            name: "Cáo".to_owned(),
            folder: lab.project(),
            engine: None,
            account: None,
            machine: None,
            model: None,
            mode: None,
        })
        .await
        .unwrap();
        lab
    }

    fn project(&self) -> String {
        self.root.join("dự án").to_string_lossy().into_owned()
    }

    async fn run(&self, command: Command) -> Result<(), String> {
        self.service.run(command).await
    }

    async fn send(&self, text: &str) {
        self.run(Command::Send {
            id: "o1".to_owned(),
            text: text.to_owned(),
            job_id: None,
        })
        .await
        .unwrap();
    }

    /// Follows the updates until the first conductor satisfies `done`.
    async fn until(&mut self, what: &str, done: impl Fn(&Orchestra) -> bool) -> Orchestra {
        let mut changes = self.service.changes();
        let end = tokio::time::Instant::now() + Duration::from_secs(20);
        loop {
            for message in self.view.poll() {
                match message {
                    ServerMessage::Snapshot { orchestras, .. } => self.last = orchestras,
                    ServerMessage::Update { orchestra } => {
                        self.last.retain(|o| o.id != orchestra.id);
                        self.last.push(orchestra);
                    }
                    ServerMessage::Removed { id } => self.last.retain(|o| o.id != id),
                    _ => {}
                }
            }
            if let Some(found) = self.last.first().filter(|o| done(o)) {
                return found.clone();
            }
            let next = tokio::time::timeout_at(end, changes.changed()).await;
            assert!(next.is_ok(), "{what}: {:?}", self.last);
        }
    }

    fn noted(&self, file: &str) -> Vec<Value> {
        let text = std::fs::read_to_string(self.root.join("dự án").join(file)).unwrap_or_default();
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    async fn end(self) {
        self.service.shutdown().await;
        std::fs::remove_dir_all(self.root).unwrap();
    }
}

fn words(orchestra: &Orchestra) -> Vec<&str> {
    let texts = orchestra.chat.iter().filter_map(|item| match &item.body {
        ChatBody::Text { text } => Some(text.as_str()),
        _ => None,
    });
    texts.collect()
}

fn says(text: &'static str) -> impl Fn(&Orchestra) -> bool {
    move |o| words(o).contains(&text) && o.state == OrchestraState::Idle
}

fn pid(orchestra: &Orchestra) -> u32 {
    words(orchestra)[0].parse().unwrap()
}

fn alive(pid: u32) -> bool {
    !matches!(NativeOs.probe(pid), ProbeResult::Absent)
}

async fn gone(pid: u32) -> bool {
    for _ in 0..200 {
        if !alive(pid) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

fn value_after(args: &Value, flag: &str) -> Option<String> {
    let args = args.as_array().unwrap();
    let at = args.iter().position(|a| a == flag)?;
    Some(args[at + 1].as_str().unwrap().to_owned())
}

#[tokio::test(flavor = "multi_thread")]
async fn an_idle_process_leaves_and_the_next_message_resumes_the_conversation() {
    let mut lab = Lab::new(Duration::from_millis(200)).await;
    lab.send("ECHO một").await;
    lab.until("the first turn", says("một")).await;
    // The process has left when a new one appears for the next message.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    lab.send("ECHO hai").await;
    lab.until("the second turn", says("hai")).await;
    let starts = lab.noted("argv.log");
    assert_eq!(starts.len(), 2, "one process per conversation burst");
    let first = value_after(&starts[0], "--session-id").unwrap();
    assert_eq!(value_after(&starts[1], "--resume"), Some(first));
    assert_eq!(
        value_after(&starts[0], "--permission-mode").as_deref(),
        Some("default")
    );
    assert_eq!(
        value_after(&starts[0], "--permission-prompt-tool").as_deref(),
        Some("stdio")
    );
    let settings: Value =
        serde_json::from_str(&value_after(&starts[0], "--settings").unwrap()).unwrap();
    assert!(settings["permissions"]["ask"].as_array().unwrap().len() > 10);
    assert_eq!(settings["worktree"]["baseRef"], "head");
    assert!(starts[0].as_array().unwrap().contains(&"--extra".into()));
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_recorded_stream_plays_through_a_process() {
    let mut lab = Lab::new(LONG).await;
    lab.send(&format!("REPLAY {STREAM}")).await;
    let asking = lab.until("the question", |o| o.ask.is_some()).await;
    let ask = asking.ask.unwrap().id;
    lab.run(Command::Answer {
        id: "o1".to_owned(),
        ask_id: ask,
        values: vec!["B".to_owned()],
    })
    .await
    .unwrap();
    let done = lab.until("the end", says("Finished.")).await;
    assert_eq!(
        done.jobs.iter().map(|j| j.state).collect::<Vec<_>>(),
        [JobState::Done, JobState::Done]
    );
    let answers = lab.noted("answers.log");
    assert_eq!(
        answers[0]["response"]["response"]["updatedInput"]["answers"]["Which wins?"],
        "B"
    );
    assert_eq!(answers.len(), 2);
    // The log of a job goes to the client that opened it.
    lab.view.open("o1", &done.jobs[0].id).unwrap();
    let log = lab.view.poll();
    assert!(
        matches!(&log[..], [ServerMessage::Log { reset: true, lines, .. }] if lines.len() == 3),
        "{log:?}"
    );
    assert_eq!(lab.view.poll(), Vec::new());
    assert!(lab.view.open("o1", "j999").is_err());
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_given_twice_at_once_is_sent_once() {
    let mut lab = Lab::new(LONG).await;
    lab.send("ASK git push").await;
    let ask = lab
        .until("the question", |o| o.ask.is_some())
        .await
        .ask
        .unwrap()
        .id;
    let answer = || Command::Answer {
        id: "o1".to_owned(),
        ask_id: ask.clone(),
        values: vec!["allow".to_owned()],
    };
    let (one, two) = tokio::join!(lab.run(answer()), lab.run(answer()));
    assert!(one.is_ok() != two.is_ok(), "{one:?} {two:?}");
    lab.until("the end", |o| o.state == OrchestraState::Idle)
        .await;
    lab.send("ECHO xong").await;
    lab.until("the next turn", says("xong")).await;
    assert_eq!(lab.noted("answers.log").len(), 1);
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_kills_the_whole_tree_and_the_conversation_goes_on() {
    let mut lab = Lab::new(LONG).await;
    lab.send("CHILD").await;
    let child = pid(&lab.until("the child", |o| !words(o).is_empty()).await);
    assert!(alive(child));
    lab.run(Command::Stop {
        id: "o1".to_owned(),
    })
    .await
    .unwrap();
    lab.until("stopped", |o| o.state == OrchestraState::Idle)
        .await;
    assert!(gone(child).await, "an orphan is left");
    lab.send("ECHO lại").await;
    lab.until("the next turn", says("lại")).await;
    assert!(value_after(&lab.noted("argv.log")[1], "--resume").is_some());
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_finished_process_left_running_is_stopped() {
    let mut lab = Lab::new(Duration::from_millis(200)).await;
    lab.send("LEAVE").await;
    let child = pid(&lab.until("the turn", |o| !words(o).is_empty()).await);
    assert!(gone(child).await, "an orphan is left");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_running_conductor_kills_it() {
    let mut lab = Lab::new(LONG).await;
    lab.send("CHILD").await;
    let child = pid(&lab.until("the child", |o| !words(o).is_empty()).await);
    lab.run(Command::Remove {
        id: "o1".to_owned(),
    })
    .await
    .unwrap();
    assert!(lab.view.poll().contains(&ServerMessage::Removed {
        id: "o1".to_owned()
    }));
    assert!(gone(child).await);
    assert!(
        lab.run(Command::Stop {
            id: "o1".to_owned()
        })
        .await
        .is_err()
    );
    // Its id is never given again: a late command cannot hit another conductor.
    lab.run(Command::Create {
        name: "Cú".to_owned(),
        folder: lab.project(),
        engine: None,
        account: None,
        machine: None,
        model: None,
        mode: None,
    })
    .await
    .unwrap();
    assert!(
        matches!(&lab.view.poll()[..], [ServerMessage::Update { orchestra }] if orchestra.id == "o2")
    );
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shutdown_kills_and_keeps_the_conversation() {
    let mut lab = Lab::new(LONG).await;
    lab.send("CHILD").await;
    let child = pid(&lab.until("the child", |o| !words(o).is_empty()).await);
    let own = lab.noted("pid.log")[0].as_u64().unwrap();
    lab.service.shutdown().await;
    assert!(
        !alive(u32::try_from(own).unwrap()),
        "the shutdown waits for the end"
    );
    // Its child got the same signal, but only the system waits for that one.
    assert!(gone(child).await, "an orphan is left");
    assert!(
        lab.run(Command::Stop {
            id: "o1".to_owned()
        })
        .await
        .is_err(),
        "nothing starts after it"
    );
    let again = restart(&lab.root).await;
    let snapshot = again.view().poll();
    let ServerMessage::Snapshot { orchestras, .. } = &snapshot[0] else {
        panic!("{snapshot:?}")
    };
    assert_eq!(
        (orchestras[0].name.as_str(), orchestras[0].chat.len()),
        ("Cáo", 2)
    );
    again.shutdown().await;
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conductor_that_takes_over_a_session_goes_on_with_it() {
    let lab = Lab::new(LONG).await;
    let folder = lab.root.join("khác");
    std::fs::create_dir_all(&folder).unwrap();
    let folder = folder.to_string_lossy().into_owned();
    let id = lab.service.adopt("Cú", folder, "s-1").await.unwrap();
    assert_eq!(id, "o2");
    assert_eq!(lab.service.orchestra(&id).unwrap().name, "Cú");
    assert_eq!(lab.service.orchestras().len(), 2);
    let text = "ECHO tiếp".to_owned();
    let send = Command::Send {
        id: id.clone(),
        text,
        job_id: None,
    };
    lab.run(send).await.unwrap();
    let mut changes = lab.service.changes();
    let answered = async {
        while words(&lab.service.orchestra(&id).unwrap()).is_empty() {
            changes.changed().await.unwrap();
        }
    };
    let waited = tokio::time::timeout(Duration::from_secs(20), answered).await;
    waited.expect("an answer");
    let argv = std::fs::read_to_string(lab.root.join("khác").join("argv.log")).unwrap();
    assert!(argv.contains(r#""--resume","s-1""#), "{argv}");
    lab.end().await;
}

/// TC-MOVE-01: a session of the project's folder becomes the talk of its conductor while that has
/// none, with what was said; the next one of that folder gets a tile of its own beside it.
#[tokio::test]
async fn a_session_moves_into_the_blank_conductor_of_its_folder_else_beside_it() {
    let mut lab = Lab::new(LONG).await;
    let moved = |session: &str| Moved {
        session: session.to_owned(),
        folder: lab.project(),
        account: None,
        said: vec![(
            7,
            ChatBody::User {
                text: "việc cũ".to_owned(),
            },
        )],
    };
    let (first, second) = (moved("s-1"), moved("s-2"));
    let project = lab.project();
    let into = |lab: &Lab| lab.service.blank_in(&project).map(|(id, _)| id);
    assert_eq!(into(&lab).as_deref(), Some("o1"));
    assert_eq!(lab.service.move_in(first).await.unwrap(), "o1");
    assert_eq!(into(&lab), None);
    lab.send("ECHO tiếp").await;
    let done = lab.until("the reply", says("tiếp")).await;
    assert_eq!(done.chat[0].at, 7);
    let argv = std::fs::read_to_string(lab.root.join("dự án").join("argv.log")).unwrap();
    assert!(argv.contains(r#""--resume","s-1""#), "{argv}");

    assert_eq!(lab.service.move_in(second).await.unwrap(), "o2");
    let beside = lab.service.orchestra("o2").unwrap();
    assert_eq!((beside.name.as_str(), beside.chat.len()), ("Cáo 2", 1));
    lab.end().await;
}

/// Notes what it is asked; free while the switch is on.
#[derive(Debug, Default)]
struct Watched {
    free: AtomicBool,
    asked: Mutex<Vec<String>>,
}

impl SessionCheck for Watched {
    fn is_free(&self, session: &str, _account: Option<&Path>) -> Result<(), String> {
        self.asked.lock().unwrap().push(session.to_owned());
        let free = self.free.load(Ordering::SeqCst);
        free.then_some(()).ok_or_else(|| "đang chạy".to_owned())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_taken_over_is_checked_before_its_first_start_only() {
    let mut lab = Lab::new(LONG).await;
    lab.run(Command::Remove {
        id: "o1".to_owned(),
    })
    .await
    .unwrap();
    let watched = Arc::new(Watched::default());
    let project = lab.project();
    lab.service.adopt("Cú", project, "s-1").await.unwrap();
    // Also when the app closed in between.
    lab.service.shutdown().await;
    lab.service = Service::start(Config {
        sessions: Some(watched.clone()),
        ..config(&lab.root, LONG)
    })
    .await
    .unwrap();
    lab.view = lab.service.view();
    let send = |text: &str| Command::Send {
        id: "o2".to_owned(),
        text: text.to_owned(),
        job_id: None,
    };

    assert_eq!(lab.run(send("ECHO một")).await, Err("đang chạy".to_owned()));
    let left = lab.until("untouched", |_| true).await;
    assert_eq!((left.chat.len(), left.state), (0, OrchestraState::Idle));
    assert!(lab.noted("argv.log").is_empty(), "nothing started");

    watched.free.store(true, Ordering::SeqCst);
    lab.run(send("ECHO hai")).await.unwrap();
    lab.until("the first reply", says("hai")).await;
    // From now on the session is this app's own.
    watched.free.store(false, Ordering::SeqCst);
    let stop = Command::Stop {
        id: "o2".to_owned(),
    };
    lab.run(stop).await.unwrap();
    lab.run(send("ECHO ba")).await.unwrap();
    lab.until("the second reply", says("ba")).await;
    assert_eq!(*watched.asked.lock().unwrap(), ["s-1", "s-1"]);
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_choice_that_is_not_built_yet_is_refused_not_ignored() {
    let lab = Lab::new(LONG).await;
    let create = |engine, account: Option<&str>, machine: Option<&str>| Command::Create {
        name: "Cú".to_owned(),
        folder: lab.root.to_string_lossy().into_owned(),
        engine,
        account: account.map(str::to_owned),
        machine: machine.map(str::to_owned),
        model: None,
        mode: None,
    };
    let unknown = create(None, Some("work"), None);
    assert_eq!(
        lab.run(unknown).await,
        Err("Không thấy tài khoản này".to_owned())
    );
    let machine = create(None, None, Some("danh3"));
    assert_eq!(lab.run(machine).await, Err("Chưa có".to_owned()));
    assert_eq!(lab.service.orchestras().len(), 1);
    lab.run(create(Some(Engine::Claude), None, None))
        .await
        .unwrap();
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crash_is_told_with_the_last_words() {
    let mut lab = Lab::new(LONG).await;
    lab.send("CRASH").await;
    let failed = lab
        .until("the error", |o| o.state == OrchestraState::Error)
        .await;
    assert!(failed.error.unwrap().contains("boom"));
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_program_is_told() {
    let id = pa_os::system::random_uuid().unwrap();
    let root = std::env::temp_dir().join(format!("pa-orchestra-missing-{id}"));
    std::fs::create_dir_all(&root).unwrap();
    let config = Config {
        claude: "pa-no-such-claude".into(),
        ..config(&root, LONG)
    };
    let service = Service::start(config).await.unwrap();
    let mut lab = Lab {
        view: service.view(),
        service,
        root: root.clone(),
        last: Vec::new(),
    };
    let folder = root.to_string_lossy().into_owned();
    lab.run(Command::Create {
        name: "Cáo".to_owned(),
        folder,
        engine: None,
        account: None,
        machine: None,
        model: None,
        mode: None,
    })
    .await
    .unwrap();
    lab.send("ECHO x").await;
    let failed = lab
        .until("the error", |o| o.state == OrchestraState::Error)
        .await;
    assert!(failed.error.unwrap().contains("Không tìm thấy Claude Code"));
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_huge_line_does_not_stop_the_stream() {
    let mut lab = Lab::new(LONG).await;
    lab.send("LONG").await;
    lab.until("the words after it", says("after")).await;
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_must_exist_be_absolute_and_have_one_conductor() {
    let mut lab = Lab::new(LONG).await;
    let create = |name: &str, folder: &str| Command::Create {
        name: name.to_owned(),
        folder: folder.to_owned(),
        engine: None,
        account: None,
        machine: None,
        model: None,
        mode: None,
    };
    let file = lab.root.join("tệp");
    std::fs::write(&file, "").unwrap();
    let missing = lab.root.join("không có");
    for (name, folder) in [
        ("A", "relative"),
        ("A", ""),
        ("A", missing.to_str().unwrap()),
        ("A", file.to_str().unwrap()),
        ("A", &lab.project()),
        ("A", &format!("{}/../dự án", lab.project())),
        ("  ", lab.root.to_str().unwrap()),
        (&"x".repeat(200), lab.root.to_str().unwrap()),
    ] {
        assert!(
            lab.run(create(name, folder)).await.is_err(),
            "{name} {folder}"
        );
    }
    lab.run(create(" Cú ", lab.root.to_str().unwrap()))
        .await
        .unwrap();
    let first = lab.until("created", |_| true).await;
    assert!(
        !first.folder.contains('?') && !first.folder.contains('\\'),
        "{}",
        first.folder
    );
    assert!(std::path::Path::new(&first.folder).is_dir());
    assert_eq!((lab.last[1].name.as_str(), lab.last[1].look), ("Cú", 1));
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_service_on_the_same_file_is_refused_until_the_first_ends() {
    let lab = Lab::new(LONG).await;
    let second = Service::start(config(&lab.root, LONG)).await;
    assert!(
        second.is_err(),
        "it would overwrite what the first one saves"
    );
    lab.service.shutdown().await;
    let third = Service::start(config(&lab.root, LONG)).await.unwrap();
    third.shutdown().await;
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_save_that_failed_is_tried_again() {
    let lab = Lab::new(LONG).await;
    let saved = lab.root.join("home").join("orchestra.json");
    // Nothing can take the place of a folder that is not empty.
    std::fs::create_dir_all(saved.join("x")).unwrap();
    tokio::time::sleep(Duration::from_secs(4)).await;
    std::fs::remove_dir_all(&saved).unwrap();
    let end = tokio::time::Instant::now() + Duration::from_secs(10);
    while !saved.is_file() {
        assert!(tokio::time::Instant::now() < end, "never saved");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    lab.end().await;
}

/// A second conductor on `engine`; the lab's own helpers look at the first one only.
async fn replace_conductor(lab: &mut Lab, engine: Engine) {
    lab.run(Command::Remove {
        id: "o1".to_owned(),
    })
    .await
    .unwrap();
    lab.run(Command::Create {
        name: "Cáo".to_owned(),
        folder: lab.project(),
        engine: Some(engine),
        account: None,
        machine: None,
        model: None,
        mode: None,
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conductor_on_omp_asks_and_resumes_like_one_on_claude() {
    let mut lab = Lab::new(Duration::from_millis(300)).await;
    replace_conductor(&mut lab, Engine::Omp).await;
    let send = |text: &str| Command::Send {
        id: "o2".to_owned(),
        text: text.to_owned(),
        job_id: None,
    };
    lab.run(send("ASK git push")).await.unwrap();
    let asking = lab.until("the question", |o| o.ask.is_some()).await;
    assert_eq!(asking.engine, Some(Engine::Omp));
    let answer = Command::Answer {
        id: "o2".to_owned(),
        ask_id: asking.ask.unwrap().id,
        values: vec!["allow".to_owned()],
    };
    lab.run(answer).await.unwrap();
    lab.until("the reply", says("ASK git push")).await;
    assert_eq!(lab.noted("answers.log")[0]["confirmed"], true);

    tokio::time::sleep(Duration::from_secs(3)).await;
    lab.run(send("Nữa")).await.unwrap();
    lab.until("the second reply", says("Nữa")).await;
    let starts = lab.noted("argv.log");
    assert_eq!(starts[0][0], "--prefix");
    assert_eq!(value_after(&starts[0], "--resume"), None);
    assert_eq!(
        value_after(&starts[1], "--resume").as_deref(),
        Some("omp-s1")
    );
    let gate = value_after(&starts[0], "-e").unwrap();
    assert!(
        std::fs::read_to_string(gate)
            .unwrap()
            .contains("orchestra:gate")
    );
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_omp_never_sees_the_gate_half_written() {
    let mut lab = Lab::new(LONG).await;
    replace_conductor(&mut lab, Engine::Omp).await;
    let home = lab.root.join("home");
    let gate = home.join("orchestra-omp-gate.js");
    std::fs::write(&gate, "of an older app").unwrap();
    let mut reader = std::fs::File::open(&gate).unwrap();
    let send = |text: &str| Command::Send {
        id: "o2".to_owned(),
        text: text.to_owned(),
        job_id: None,
    };
    lab.run(send("một")).await.unwrap();
    lab.until("the reply", says("một")).await;
    let mut seen = String::new();
    std::io::Read::read_to_string(&mut reader, &mut seen).unwrap();
    assert_eq!(seen, "of an older app", "whole, though replaced meanwhile");
    assert!(
        std::fs::read_to_string(&gate)
            .unwrap()
            .contains("orchestra:gate")
    );

    // The same text again is not written again.
    let written = |path: &std::path::Path| std::fs::metadata(path).unwrap().modified().unwrap();
    let settings = home.join("orchestra-omp-gate.yml");
    let before = (written(&gate), written(&settings));
    lab.run(Command::Stop {
        id: "o2".to_owned(),
    })
    .await
    .unwrap();
    lab.run(send("hai")).await.unwrap();
    lab.until("the second reply", says("hai")).await;
    assert_eq!((written(&gate), written(&settings)), before);
    let left = std::fs::read_dir(&home).unwrap();
    let left = left.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    let left: Vec<String> = left.filter(|name| name.contains("gate")).collect();
    assert_eq!(left.len(), 2, "{left:?}");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn without_the_gate_every_message_gets_its_error() {
    let mut lab = Lab::new(LONG).await;
    lab.service.shutdown().await;
    let mut config = config(&lab.root, LONG);
    config.omp.as_mut().unwrap().args = vec!["--no-gate".to_owned()];
    lab.service = Service::start(config).await.unwrap();
    lab.view = lab.service.view();
    replace_conductor(&mut lab, Engine::Omp).await;
    for count in 1..=2 {
        lab.run(Command::Send {
            id: "o2".to_owned(),
            text: "Chào".to_owned(),
            job_id: None,
        })
        .await
        .unwrap();
        lab.until("the error", |o| {
            let error = |item: &&_| {
                matches!(
                    item,
                    ChatItem {
                        body: ChatBody::Error { .. },
                        ..
                    }
                )
            };
            o.state == OrchestraState::Error && o.chat.iter().filter(error).count() == count
        })
        .await;
    }
    assert_eq!(lab.noted("argv.log").len(), 2, "a new try each time");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_list_of_accounts_that_cannot_be_read_is_told() {
    let lab = Lab::new(LONG).await;
    let file = lab.root.join("home").join("orchestra-accounts.json");
    let one = serde_json::json!([{ "name": "Công ty", "dir": lab.root }]);
    // As Notepad and PowerShell 5 save it.
    std::fs::write(&file, format!("\u{feff}{one}")).unwrap();
    let known = lab.service.accounts(Engine::Claude);
    assert_eq!((known.accounts.len(), known.trouble), (2, None));

    std::fs::write(&file, "[{\"name\": ").unwrap();
    let broken = lab.service.accounts(Engine::Claude);
    assert_eq!(broken.accounts.len(), 1);
    let trouble = broken.trouble.unwrap();
    assert!(trouble.contains("orchestra-accounts.json"), "{trouble}");
    assert_eq!(
        lab.service.choose_account("o1", Some("Công ty")),
        Err(trouble)
    );
    assert_eq!(lab.service.accounts(Engine::Omp).trouble, None);
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conductor_uses_the_account_chosen_for_it_in_a_new_conversation() {
    let mut lab = Lab::new(LONG).await;
    let other = lab.root.join("claude-work");
    std::fs::create_dir(&other).unwrap();
    let list = serde_json::json!([
        { "name": "Công ty", "dir": other },
        { "name": "Mất", "dir": lab.root.join("gone") },
    ]);
    std::fs::write(
        lab.root.join("home").join("orchestra-accounts.json"),
        list.to_string(),
    )
    .unwrap();
    let accounts = serde_json::to_value(lab.service.accounts(Engine::Claude).accounts).unwrap();
    assert_eq!(
        accounts,
        serde_json::json!([
            { "id": "standard", "name": "Đang đăng nhập", "engine": "claude", "state": "unknown", "standard": true },
            { "id": "Công ty", "name": "Công ty", "engine": "claude", "state": "unknown", "standard": false },
            { "id": "Mất", "name": "Mất", "engine": "claude", "state": "signed_out", "standard": false },
        ])
    );
    assert_eq!(lab.service.accounts(Engine::Omp).accounts.len(), 1);

    lab.send("ECHO một").await;
    lab.until("the first reply", says("một")).await;
    assert!(lab.service.choose_account("o1", Some("lạ")).is_err());
    lab.service.choose_account("o1", Some("Công ty")).unwrap();
    let chosen = lab.until("the account", |o| o.account.is_some()).await;
    assert_eq!(chosen.account.unwrap().name, "Công ty");
    lab.send("ECHO hai").await;
    lab.until("the second reply", says("hai")).await;
    let configs = lab.noted("config.log");
    assert_eq!(configs[1], other.to_str().unwrap());
    assert_eq!(value_after(&lab.noted("argv.log")[1], "--resume"), None);

    lab.send("ASK git push").await;
    lab.until("the question", |o| o.ask.is_some()).await;
    assert!(lab.service.choose_account("o1", None).is_err(), "it works");
    lab.end().await;
}

/// What a conductor asked the user for before: to pass a word on and to stop a stuck worker.
#[tokio::test(flavor = "multi_thread")]
async fn a_conductor_tells_and_stops_its_worker_by_itself() {
    let lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    lab.tell("o1", planning("Web", "ASK git push")).await;
    lab.press("o1").await;
    let all = lab
        .all("the worker at work", |all| {
            workers(all).first().is_some_and(|w| w.ask.is_some())
        })
        .await;
    let project = all.iter().find(|o| o.id == "o1").unwrap();
    let job = project.jobs[0].clone();
    lab.service
        .post("o1", "nhạc trưởng", &job.title, "commit rồi dừng")
        .unwrap();
    let all = lab.service.orchestras();
    let heard = |item: &ChatItem| matches!(&item.body, ChatBody::User { text } if text.contains("commit rồi dừng"));
    assert!(workers(&all)[0].chat.iter().any(heard));
    let project = all.iter().find(|o| o.id == "o1").unwrap();
    assert!(project.talk.iter().all(|one| one.delivered));

    lab.service.drop_own("o1", &job.id).unwrap();
    lab.all("the worker stopped", |all| {
        let project = all.iter().find(|o| o.id == "o1").unwrap();
        project.jobs[0].state == JobState::Stopped
            && workers(all)[0].ask.is_none()
            && workers(all)[0].state != OrchestraState::Running
    })
    .await;
    let late = lab
        .service
        .post("o1", "nhạc trưởng", &job.title, "còn đó không");
    assert!(late.is_err(), "nobody is there to read it");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_for_one_job_reaches_the_conductor() {
    let lab = Lab::new(LONG).await;
    let id = || "o1".to_owned();
    for command in [
        Command::StopJob {
            id: id(),
            job_id: "j9".to_owned(),
        },
        Command::ContinueJob {
            id: id(),
            job_id: "j9".to_owned(),
            home: None,
        },
    ] {
        assert_eq!(lab.run(command).await.unwrap_err(), "Không thấy việc này");
    }
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_conductors_worktrees_are_still_known_as_made_here() {
    let mut lab = Lab::new(LONG).await;
    let lines = [
        json!({ "type": "assistant", "parent_tool_use_id": null, "message": { "content": [
            { "type": "tool_use", "id": "tool1", "name": "Agent", "input": { "isolation": "worktree" } }] } }),
        json!({ "type": "system", "subtype": "task_started", "task_id": "task1", "tool_use_id": "tool1",
            "description": "Sửa", "subagent_type": "general-purpose", "is_backgrounded": true }),
        json!({ "type": "system", "subtype": "task_notification", "task_id": "task1", "tool_use_id": "tool1", "status": "completed" }),
        json!({ "type": "result", "subtype": "success", "is_error": false, "result": "ok" }),
    ];
    let text = lines.map(|line| line.to_string()).join("\n");
    let file = lab.root.join("replay.jsonl");
    std::fs::write(&file, text).unwrap();
    lab.send(&format!("REPLAY {}", file.display())).await;
    lab.until("done", |o| o.jobs.iter().any(|j| j.state == JobState::Done))
        .await;
    let before = lab.service.made();
    assert_eq!(before.len(), 1);
    assert_eq!(
        before[0].child.branch.as_deref(),
        Some("worktree-agent-task1")
    );
    assert_eq!(before[0].project, "Cáo");
    lab.run(Command::Remove {
        id: "o1".to_owned(),
    })
    .await
    .unwrap();
    assert_eq!(lab.service.made(), before);
    lab.service.shutdown().await;
    let again = restart(&lab.root).await;
    assert_eq!(again.made(), before);
    again.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_session_starts_from_the_remembered_defaults() {
    let lab = Lab::new(LONG).await;
    let chosen = Defaults {
        model: Some("sonnet".to_owned()),
        ask_plan: false,
        ..Defaults::default()
    };
    lab.service.set_defaults(chosen.clone()).await.unwrap();
    for bad in ["--dangerously-skip-permissions", "a b", ""] {
        let bad = Defaults {
            model: Some(bad.to_owned()),
            ..Defaults::default()
        };
        assert!(lab.service.set_defaults(bad).await.is_err());
    }
    assert_eq!(lab.service.defaults(), chosen);
    std::fs::create_dir_all(lab.root.join("khác")).unwrap();
    let create = |model: Option<&str>| Command::Create {
        name: "Sơn Ca".to_owned(),
        folder: lab.root.join("khác").to_string_lossy().into_owned(),
        engine: None,
        account: None,
        machine: None,
        model: model.map(str::to_owned),
        mode: None,
    };
    assert!(lab.run(create(Some("-x"))).await.is_err());
    lab.run(create(None)).await.unwrap();
    assert_eq!(
        lab.service.orchestra("o2").unwrap().model.as_deref(),
        Some("sonnet")
    );
    // The one made before keeps the program's own.
    assert_eq!(lab.service.orchestra("o1").unwrap().model, None);
    lab.service.shutdown().await;
    let again = restart(&lab.root).await;
    assert_eq!(again.defaults(), chosen);
    assert_eq!(
        again.orchestra("o2").unwrap().model.as_deref(),
        Some("sonnet")
    );
    again.shutdown().await;
}

#[tokio::test]
async fn a_new_session_runs_its_children_where_it_was_told_or_where_is_usual() {
    let lab = Lab::new(LONG).await;
    let usual = Defaults {
        mode: Some("cloud".to_owned()),
        ..Defaults::default()
    };
    lab.service.set_defaults(usual).await.unwrap();
    let create = |name: &str, mode: Option<&str>| {
        let folder = lab.root.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        Command::Create {
            name: name.to_owned(),
            folder: folder.to_string_lossy().into_owned(),
            engine: None,
            account: None,
            machine: None,
            model: None,
            mode: mode.map(str::to_owned),
        }
    };
    assert!(lab.run(create("xấu", Some("--x"))).await.is_err());
    for (name, mode) in [("một", None), ("hai", Some("danh3")), ("ba", Some(""))] {
        lab.run(create(name, mode)).await.unwrap();
    }
    let mode = |id: &str| lab.service.orchestra(id).unwrap().mode;
    assert_eq!(mode("o2").as_deref(), Some("cloud"));
    assert_eq!(mode("o3").as_deref(), Some("danh3"));
    // Said to be left to the app, over what is usual.
    assert_eq!(mode("o4"), None);
    lab.service.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_is_checked_and_starts_without_waiting_for_a_place() {
    let mut lab = Lab::new(LONG).await;
    lab.run(Command::Remove {
        id: "o1".to_owned(),
    })
    .await
    .unwrap();
    let watched = Arc::new(Watched::default());
    watched.free.store(true, Ordering::SeqCst);
    let project = lab.project();
    lab.service.adopt("Cú", project, "s-1").await.unwrap();
    lab.service.shutdown().await;
    lab.service = Service::start(Config {
        sessions: Some(watched.clone()),
        ..config(&lab.root, LONG)
    })
    .await
    .unwrap();
    lab.view = lab.service.view();
    // Opened again in a terminal meanwhile. Full places are no reason to wait: it is asked at once.
    lab.service.set_conductor_limit(0);
    watched.free.store(false, Ordering::SeqCst);
    let words = Command::Send {
        id: "o2".to_owned(),
        text: "ECHO một".to_owned(),
        job_id: None,
    };
    let refused = lab.run(words.clone()).await;
    assert_eq!(refused.unwrap_err(), "đang chạy");
    assert!(lab.noted("argv.log").is_empty(), "nothing started");
    watched.free.store(true, Ordering::SeqCst);
    lab.run(words).await.unwrap();
    lab.until("the answer", says("một")).await;
    lab.end().await;
}

/// The home with its first conductor's saved form changed while the app is closed.
async fn restarted_with(lab: &mut Lab, idle: Duration, change: impl FnOnce(&mut Value)) {
    lab.service.shutdown().await;
    let file = lab.root.join("home").join("orchestra.json");
    let mut content: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    change(&mut content["orchestras"][0]);
    std::fs::write(&file, content.to_string()).unwrap();
    lab.service = started_again(&lab.root, idle).await;
    lab.view = lab.service.view();
}

#[tokio::test(flavor = "multi_thread")]
async fn news_kept_over_a_restart_wakes_the_conductor_without_anyone_speaking() {
    let mut lab = Lab::new(LONG).await;
    lab.send("ECHO một").await;
    lab.until("the first turn", says("một")).await;
    restarted_with(&mut lab, Duration::from_millis(200), |saved| {
        saved["news"] = json!(["ECHO tin-da-den"]);
    })
    .await;
    lab.until("told", says("tin-da-den")).await;
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_part_ending_elsewhere_wakes_a_sleeping_conductor() {
    let mut lab = Lab::new(LONG).await;
    lab.send(&format!("REPLAY {STREAM}")).await;
    let ask = lab.until("the question", |o| o.ask.is_some()).await.ask;
    lab.run(Command::Answer {
        id: "o1".to_owned(),
        ask_id: ask.unwrap().id,
        values: vec!["B".to_owned()],
    })
    .await
    .unwrap();
    let done = lab.until("the end", says("Finished.")).await;
    let job_ids = vec![done.jobs[0].id.clone()];
    restarted_with(&mut lab, Duration::from_millis(200), |saved| {
        saved["jobs"][0]["machine"] = json!("may-1");
        saved["jobs"][0]["state"] = json!("run");
    })
    .await;
    // Nothing runs here, so nothing keeps the clock.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(lab.service.remote_update(
        "o1",
        &RemoteUpdate {
            job_ids,
            machine: "may-1".to_owned(),
            state: JobState::Done,
            reason: None,
            branch: Some("cloud/may-1-viec".to_owned()),
            consent: None,
            lines: Vec::new(),
            changes: None,
            silent: false,
            proofs: Vec::new(),
        }
    ));
    for _ in 0..200 {
        if lab.noted("argv.log").len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(lab.noted("argv.log").len(), 2, "woken once to be told");
    lab.end().await;
}

fn shape(service: &Service) -> Vec<(String, bool, Option<String>)> {
    let all = service.orchestras();
    all.into_iter()
        .map(|o| (o.name, o.role.is_some(), o.parent))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn one_head_stands_above_every_project_and_is_made_once() {
    let lab = Lab::new(LONG).await;
    let chat = lab.service.orchestras()[0].clone();
    assert_eq!(shape(&lab.service), [("Cáo".to_owned(), false, None)]);
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    let all = lab.service.orchestras();
    let head = all[1].id.clone();
    let child = ("Cáo".to_owned(), false, Some(head.clone()));
    let both = [child, ("Tổng".to_owned(), true, None)];
    assert_eq!(shape(&lab.service), both);
    assert!(all[1].folder.ends_with("tổng"), "{}", all[1].folder);
    // What was there is as it was.
    let mut kept = all[0].clone();
    kept.parent = None;
    assert_eq!(kept, chat);
    // Kept over a restart, and not made a second time.
    lab.service.shutdown().await;
    let service = restart(&lab.root).await;
    service.keep_head(lab.root.join("tổng")).await.unwrap();
    assert_eq!(shape(&service), both);
    // It leaves only after its projects.
    let remove = |id: &str| service.run(Command::Remove { id: id.to_owned() });
    assert!(remove(&head).await.unwrap_err().contains("dự án"));
    remove("o1").await.unwrap();
    remove(&head).await.unwrap();
    assert_eq!(shape(&service), []);
    service.shutdown().await;
    std::fs::remove_dir_all(lab.root).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_head_comes_with_the_first_project_and_can_change_no_file() {
    let lab = Lab::new(LONG).await;
    let remove = Command::Remove {
        id: "o1".to_owned(),
    };
    lab.run(remove).await.unwrap();
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    assert_eq!(shape(&lab.service), []);
    lab.run(Command::Create {
        name: "Sáo".to_owned(),
        folder: lab.project(),
        engine: None,
        account: None,
        machine: None,
        model: None,
        mode: None,
    })
    .await
    .unwrap();
    let all = lab.service.orchestras();
    let head = all.into_iter().find(|o| o.role.is_some()).unwrap();
    lab.run(Command::Send {
        id: head.id,
        text: "ECHO một".to_owned(),
        job_id: None,
    })
    .await
    .unwrap();
    let log = lab.root.join("tổng").join("argv.log");
    let started = async {
        loop {
            if let Ok(text) = std::fs::read_to_string(&log)
                && let Some(line) = text.lines().next()
            {
                return serde_json::from_str::<Value>(line).unwrap();
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let args = tokio::time::timeout(LONG, started).await.unwrap();
    let denied = value_after(&args, "--disallowed-tools").unwrap();
    // The names of other sessions are not its projects.
    for tool in [
        "Bash",
        "Edit",
        "Write",
        "NotebookEdit",
        "Agent",
        "Task",
        "ListAgents",
    ] {
        assert!(denied.split(',').any(|one| one == tool), "{tool}");
    }
    // Else a session taken up again keeps the words of its first start, whatever is given now.
    assert_eq!(
        value_after(&args, "--system-prompt-snapshot").as_deref(),
        Some("off")
    );
    let told = value_after(&args, "--append-system-prompt").unwrap();
    assert!(told.contains("head conductor"), "{told}");
    // Else it guesses which projects there are.
    let project = format!("- Sáo: {}", lab.project().replace('\\', "/"));
    assert!(told.contains(&project), "{told}");
    assert!(
        args.as_array()
            .unwrap()
            .contains(&"--strict-mcp-config".into())
    );
    lab.end().await;
}

fn repositories(under: &Path, names: &[&str]) {
    for name in names {
        std::fs::create_dir_all(under.join(name).join(".git")).unwrap();
    }
}

fn apps(orchestra: &Orchestra) -> Vec<&str> {
    orchestra.apps.iter().map(|app| app.name.as_str()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_workspace_lists_its_repositories_and_the_user_may_change_the_list() {
    let lab = Lab::new(LONG).await;
    let space = lab.root.join("Giải đấu");
    let copies = [
        "Web.worktrees",
        "site.run",
        "_OLD_Web",
        "_archive",
        "_stray2",
        "_release-1",
    ];
    repositories(&space, &["Web", "Backend", "App"]);
    repositories(&space, &copies);
    std::fs::create_dir_all(space.join("notes")).unwrap();
    let create = |name: &str, folder: &Path| Command::Create {
        name: name.to_owned(),
        folder: folder.to_string_lossy().into_owned(),
        engine: None,
        account: None,
        machine: None,
        model: None,
        mode: None,
    };
    lab.run(create("Gấu", &space)).await.unwrap();
    let made = lab.service.orchestras().remove(1);
    assert_eq!(apps(&made), ["App", "Backend", "Web"]);
    assert!(
        made.apps[1].folder.ends_with("Giải đấu/Backend"),
        "{:?}",
        made.apps
    );
    // A repository is one app: none are listed below it.
    let one = lab.root.join("one");
    repositories(&one, &[".", "vendor"]);
    lab.run(create("Sáo", &one)).await.unwrap();
    assert_eq!(apps(&lab.service.orchestras()[2]), [""; 0]);
    // Changed by the user, and kept.
    let named = |name: &str, folder: &Path| App {
        name: name.to_owned(),
        folder: folder.to_string_lossy().into_owned(),
    };
    let set = |apps: Vec<App>| Command::Apps {
        id: made.id.clone(),
        apps,
    };
    let web = named("Trang", &space.join("Web"));
    let no = named("Gì đó", &space.join("notes"));
    assert!(lab.run(set(vec![web.clone(), no])).await.is_err());
    let twice = set(vec![web.clone(), web.clone()]);
    assert!(lab.run(twice).await.is_err());
    lab.run(set(vec![web])).await.unwrap();
    lab.service.shutdown().await;
    let service = restart(&lab.root).await;
    assert_eq!(apps(&service.orchestras()[1]), ["Trang"]);
    service.shutdown().await;
    std::fs::remove_dir_all(lab.root).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conductor_saved_before_there_were_apps_finds_them_at_start() {
    let lab = Lab::new(LONG).await;
    lab.service.shutdown().await;
    repositories(Path::new(&lab.project()), &["Backend"]);
    // As an earlier version wrote it.
    let file = lab.root.join("home").join("orchestra.json");
    let text = std::fs::read_to_string(&file).unwrap();
    let mut saved: Value = serde_json::from_str(&text).unwrap();
    let first = saved["orchestras"][0].as_object_mut().unwrap();
    assert!(first.remove("apps").is_some(), "{text}");
    std::fs::write(&file, saved.to_string()).unwrap();
    let service = restart(&lab.root).await;
    assert_eq!(apps(&service.orchestras()[0]), ["Backend"]);
    service.shutdown().await;
    std::fs::remove_dir_all(lab.root).unwrap();
}

/// A message that makes the fake claude print a plan of one part.
/// Other work has another title: the same one again is the same part given twice.
fn planning(to: &str, task: &str) -> String {
    let part = json!([{ "id": "1", "title": format!("Phần {task}"), "after": [], "to": to, "done": "xong việc", "check": "không", "task": task }]);
    format!("ECHO ```plan\n{part}\n```")
}

impl Lab {
    async fn tell(&self, id: &str, text: String) {
        let command = Command::Send {
            id: id.to_owned(),
            text,
            job_id: None,
        };
        self.run(command).await.unwrap();
    }

    /// Waits until the conductors satisfy `done`.
    async fn all(&self, what: &str, done: impl Fn(&[Orchestra]) -> bool) -> Vec<Orchestra> {
        let mut changes = self.service.changes();
        let end = tokio::time::Instant::now() + Duration::from_secs(20);
        loop {
            let all = self.service.orchestras();
            if done(&all) {
                return all;
            }
            let next = tokio::time::timeout_at(end, changes.changed()).await;
            assert!(next.is_ok(), "{what}: {all:#?}");
        }
    }

    async fn press(&self, id: &str) {
        let all = self
            .all("a plan", |all| {
                all.iter().any(|o| o.id == id && o.plan.is_some())
            })
            .await;
        let plan = all.into_iter().find(|o| o.id == id).unwrap().plan.unwrap();
        let chosen = std::collections::BTreeMap::new();
        self.service
            .approve_plan(id, &plan.plan_id, &[], &chosen)
            .unwrap();
    }
}

fn workers(all: &[Orchestra]) -> Vec<&Orchestra> {
    let kind = |o: &&Orchestra| o.role == Some(pa_orchestra::wire::Role::Worker);
    all.iter().filter(kind).collect()
}

/// `id` answered `words` in its chat.
fn said(all: &[Orchestra], id: &str, words: &str) -> bool {
    let found = all.iter().find(|o| o.id == id);
    found.is_some_and(|o| {
        let mut chat = o.chat.iter();
        chat.any(|item| matches!(&item.body, ChatBody::Text { text } if text.contains(words)))
    })
}

/// The first job of `id` is done and says `words`.
fn reported(all: &[Orchestra], id: &str, words: &str) -> bool {
    let found = all.iter().find(|o| o.id == id);
    found.is_some_and(|o| {
        o.jobs
            .iter()
            .any(|job| job.state == JobState::Done && job.tail.iter().any(|l| l.contains(words)))
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_makes_a_worker_once_and_hears_back_from_it() {
    let lab = Lab::new(Duration::from_millis(200)).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    lab.tell("o1", planning("Backend", "ECHO đã sửa API")).await;
    lab.press("o1").await;
    let all = lab
        .all("the first report", |all| reported(all, "o1", "đã sửa API"))
        .await;
    let [worker] = workers(&all)[..] else {
        panic!("one worker: {all:#?}");
    };
    assert_eq!(
        (worker.name.as_str(), worker.parent.as_deref()),
        ("Backend", Some("o1"))
    );
    let id = worker.id.clone();
    let job = &all.iter().find(|o| o.id == "o1").unwrap().jobs[0];
    assert_eq!(job.to.as_deref(), Some(id.as_str()));
    // Off with nothing to do, then the same one again: other work starts in a new session, once the
    // old one wrote its notes.
    lab.all("off", |all| workers(all)[0].asleep).await;
    lab.tell("o1", planning("backend", "ECHO thêm kiểm thử"))
        .await;
    lab.press("o1").await;
    let all = lab
        .all("the second report", |all| {
            reported(all, "o1", "thêm kiểm thử")
        })
        .await;
    assert_eq!(workers(&all).len(), 1);
    let starts = lab.noted("argv.log");
    let mine: Vec<&Value> = starts
        .iter()
        .filter(|args| {
            value_after(args, "--append-system-prompt")
                .unwrap()
                .contains("name in the app: Backend")
        })
        .collect();
    assert_eq!(mine.len(), 3, "{starts:?}");
    let first = value_after(mine[0], "--session-id").unwrap();
    assert_eq!(value_after(mine[1], "--resume"), Some(first.clone()));
    let new = value_after(mine[2], "--session-id").unwrap();
    assert_ne!(new, first);
    let told = value_after(mine[2], "--append-system-prompt").unwrap();
    assert!(told.contains("mật mã dự án là cú xanh"), "{told}");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn work_given_to_a_busy_worker_waits_and_a_stop_above_takes_it_back() {
    let lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    lab.tell("o1", planning("Web", "ASK git push")).await;
    lab.press("o1").await;
    let all = lab
        .all("the question", |all| {
            workers(all).iter().any(|w| w.ask.is_some())
        })
        .await;
    let worker = workers(&all)[0].id.clone();
    lab.tell("o1", planning("Web", "ECHO sau")).await;
    lab.press("o1").await;
    let all = lab.service.orchestras();
    let state = |all: &[Orchestra], id: &str| {
        let jobs = &all.iter().find(|o| o.id == id).unwrap().jobs;
        jobs.iter().map(|job| job.state).collect::<Vec<_>>()
    };
    assert_eq!(state(&all, "o1"), [JobState::Run, JobState::Wait]);
    lab.run(Command::Stop {
        id: "o1".to_owned(),
    })
    .await
    .unwrap();
    let all = lab
        .all("stopped", |all| {
            workers(all)[0].state == OrchestraState::Idle && workers(all)[0].ask.is_none()
        })
        .await;
    assert_eq!(state(&all, "o1"), [JobState::Stopped, JobState::Stopped]);
    let said = words(all.iter().find(|o| o.id == worker).unwrap());
    assert!(!said.contains(&"sau"), "{said:?}");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_press_at_the_head_runs_through_a_project_to_its_worker_and_back() {
    let lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    let head = lab.service.orchestras();
    let head = head.iter().find(|o| o.role.is_some()).unwrap().id.clone();
    lab.tell(&head, planning("Cáo", "PLAN App|ECHO xong màn hình"))
        .await;
    lab.press(&head).await;
    let all = lab
        .all("the report at the head", |all| {
            reported(all, "o1", "xong màn hình") && reported(all, &head, "Đã nhận")
        })
        .await;
    assert_eq!(workers(&all).len(), 1);
    // The project's plan took no second press.
    assert!(all.iter().all(|o| o.plan.is_none()), "{all:#?}");
    lab.end().await;
}

impl Lab {
    async fn head(&self) -> String {
        self.service
            .keep_head(self.root.join("tổng"))
            .await
            .unwrap();
        let all = self.service.orchestras();
        all.iter().find(|o| o.role.is_some()).unwrap().id.clone()
    }
}

/// TC-HEAD-01: the head often calls a project by its folder.
#[tokio::test(flavor = "multi_thread")]
async fn a_project_is_found_by_the_name_of_its_folder_too() {
    let lab = Lab::new(LONG).await;
    let head = lab.head().await;
    let folder = lab.project().replace('\\', "/");
    let named = folder.rsplit('/').next().unwrap().to_uppercase();
    lab.tell(&head, planning(&named, "ECHO xong màn hình"))
        .await;
    lab.press(&head).await;
    lab.all("the report at the head", |all| {
        reported(all, &head, "xong màn hình")
    })
    .await;
    lab.end().await;
}

/// TC-HEAD-02: nothing waits for ever for a project that is not there; the head is told the names.
#[tokio::test(flavor = "multi_thread")]
async fn a_part_for_no_project_fails_at_once_and_names_those_there_are() {
    let lab = Lab::new(LONG).await;
    let head = lab.head().await;
    lab.tell(&head, planning("Không có", "ECHO một")).await;
    lab.press(&head).await;
    let all = lab
        .all("the failed part", |all| {
            let head = all.iter().find(|o| o.id == head).unwrap();
            head.jobs.iter().any(|job| job.state == JobState::Failed)
        })
        .await;
    let head = all.iter().find(|o| o.id == head).unwrap();
    let why = head.jobs[0].error.as_deref().unwrap();
    assert!(why.contains("Không có") && why.contains("Cáo"), "{why}");
    lab.end().await;
}

/// TC-HEAD-03: what every project does now lies beside the head, to be read at any time.
#[tokio::test(flavor = "multi_thread")]
async fn the_head_can_read_how_every_project_is() {
    let lab = Lab::new(LONG).await;
    lab.head().await;
    lab.tell("o1", "ECHO đã sửa đăng nhập".to_owned()).await;
    let file = lab.root.join("tổng").join("projects.md");
    let seen = async {
        loop {
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            if text.contains("đã sửa đăng nhập") && text.contains("## Cáo (rảnh)") {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    tokio::time::timeout(LONG, seen).await.unwrap();
    lab.end().await;
}

/// The card shows a short piece of the task; the one below gets every word of it.
#[tokio::test(flavor = "multi_thread")]
async fn a_long_task_reaches_the_one_below_whole() {
    let lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    let head = lab.service.orchestras();
    let head = head.iter().find(|o| o.role.is_some()).unwrap().id.clone();
    let task = format!("ECHO {}hết lời giao", "một ý của việc, ".repeat(250));
    lab.tell(&head, planning("Cáo", &task)).await;
    lab.press(&head).await;
    let all = lab
        .all("the work below", |all| {
            all.iter().any(|o| o.id == "o1" && !words(o).is_empty())
        })
        .await;
    // It says back what it was given.
    let below = all.iter().find(|o| o.id == "o1").unwrap();
    let said = words(below).concat();
    assert!(said.contains("hết lời giao"), "{said}");
    lab.end().await;
}

/// The same chain with the worker on a machine: the router takes the project's plan, and the end
/// still climbs to the head.
#[tokio::test(flavor = "multi_thread")]
async fn a_worker_on_a_machine_reports_up_the_tree_when_it_is_done_there() {
    let lab = Lab::new(LONG).await;
    lab.service.route_with(Box::new(|_| true));
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    let head = lab.service.orchestras();
    let head = head.iter().find(|o| o.role.is_some()).unwrap().id.clone();
    lab.tell(&head, planning("Cáo", "PLAN App|ECHO xong màn hình"))
        .await;
    lab.press(&head).await;
    let all = lab
        .all("the plan below", |all| {
            all.iter().any(|o| o.id == "o1" && o.plan.is_some())
        })
        .await;
    let plan = all
        .iter()
        .find(|o| o.id == "o1")
        .unwrap()
        .plan
        .clone()
        .unwrap();
    let job = plan.parts[0].job_id.clone();
    let away = [(job.clone(), "danh3".to_owned(), "Cloud trước".to_owned())];
    lab.service
        .approve_plan(
            "o1",
            &plan.plan_id,
            &away,
            &std::collections::BTreeMap::new(),
        )
        .unwrap();
    let all = lab
        .all("the worker elsewhere", |all| {
            workers(all).iter().any(|w| w.machine.is_some())
        })
        .await;
    // Nothing of it was started here, and nothing is reported before it is done there.
    assert!(!reported(&all, &head, "Đã nhận"), "{all:#?}");
    let before = lab.noted("argv.log").len();
    assert!(lab.service.remote_update(
        "o1",
        &RemoteUpdate {
            job_ids: vec![job],
            machine: "danh3".to_owned(),
            state: JobState::Done,
            reason: None,
            branch: Some("cloud/danh3-viec".to_owned()),
            consent: None,
            lines: vec!["xong màn hình".to_owned()],
            changes: None,
            silent: false,
            proofs: Vec::new(),
        }
    ));
    lab.all("the report at the head", |all| {
        reported(all, &head, "Đã nhận")
    })
    .await;
    assert!(lab.noted("argv.log").len() >= before);
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn saved_notes_go_into_the_next_session_and_outlive_the_app() {
    let mut lab = Lab::new(Duration::from_millis(200)).await;
    let id = "o1".to_owned();
    lab.tell(&id, "ECHO chào".to_owned()).await;
    lab.until("an answer", |o| {
        !o.chat.is_empty() && o.state == OrchestraState::Idle
    })
    .await;
    lab.run(Command::Tidy {
        id: id.clone(),
        keep: false,
    })
    .await
    .unwrap();
    let notebook = lab.service.notebook(&id);
    lab.until("saved notes", |o| {
        words(o).iter().any(|line| line.contains("Đã ghi sổ"))
    })
    .await;
    let text = std::fs::read_to_string(&notebook).unwrap();
    assert!(text.contains("cú xanh"), "{text}");
    restarted_with(&mut lab, Duration::from_millis(200), |_| {}).await;
    lab.tell(&id, "ECHO còn nhớ không".to_owned()).await;
    lab.until("an answer again", says("còn nhớ không")).await;
    let starts = lab.noted("argv.log");
    let last = starts.last().unwrap();
    assert!(value_after(last, "--resume").is_none(), "{last}");
    assert!(last.to_string().contains("cú xanh"), "{last}");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn work_cut_off_by_closing_the_app_is_reported_once_and_not_sent_again() {
    let mut lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    lab.tell("o1", planning("Web", "ASK git push")).await;
    lab.press("o1").await;
    lab.all("the question", |all| {
        workers(all).iter().any(|w| w.ask.is_some())
    })
    .await;
    let asked = |lab: &Lab| lab.noted("answers.log").len();
    let starts = lab.noted("argv.log").len();
    lab.service.shutdown().await;
    lab.service = started_again(&lab.root, LONG).await;
    let all = lab
        .all("the report", |all| {
            let jobs = &all.iter().find(|o| o.id == "o1").unwrap().jobs;
            jobs.iter().any(|job| job.state == JobState::Failed)
        })
        .await;
    assert_eq!(all.iter().find(|o| o.id == "o1").unwrap().jobs.len(), 1);
    assert_eq!(workers(&all).len(), 1);
    // The project is told once; the worker is not started on the work again.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(asked(&lab), 0);
    assert!(
        lab.noted("argv.log").len() <= starts + 1,
        "only the project is woken"
    );
    lab.end().await;
}

fn planning_files(to: &str, task: &str, files: &[&str]) -> String {
    let part = json!([{ "id": "1", "title": format!("Phần {files:?} {task}"), "after": [], "to": to, "done": "xong việc", "check": "không", "task": task, "files": files }]);
    format!("ECHO ```plan\n{part}\n```")
}

/// The project as a repository with one commit, so a second worker can have a worktree.
fn committed(folder: &std::path::Path) {
    let git = |args: &[&str]| {
        let done = std::process::Command::new("git")
            .arg("-C")
            .arg(folder)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .output()
            .unwrap();
        assert!(done.status.success(), "git {args:?}: {done:?}");
    };
    git(&["init", "-q", "-b", "work"]);
    // The logs of the stand-in are no work left over.
    std::fs::write(folder.join(".git/info/exclude"), "*.log\n").unwrap();
    git(&["commit", "-q", "--allow-empty", "-m", "start"]);
}

/// The card of a worker says what it changed, though it works in the project's own folder.
#[tokio::test(flavor = "multi_thread")]
async fn the_work_of_a_worker_is_found_from_its_start_to_its_report() {
    let lab = busy_worker().await;
    let job = lab.service.orchestra("o1").unwrap().jobs[0].id.clone();
    let under_way = lab.service.work_below("o1", &job).unwrap();
    assert_eq!((under_way.until, under_way.own), (None, false));
    lab.end().await;

    let lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    let project = lab.service.orchestra("o1").unwrap().folder;
    committed(std::path::Path::new(&project));
    lab.tell("o1", planning("Web", "ECHO xong")).await;
    lab.press("o1").await;
    lab.all("its report", |all| reported(all, "o1", "xong"))
        .await;
    let job = lab.service.orchestra("o1").unwrap().jobs[0].id.clone();
    let over = lab.service.work_below("o1", &job).unwrap();
    // Nothing it does later counts for this job.
    assert_eq!(over.until.as_deref(), Some(over.from.as_str()));
    lab.end().await;
}

/// A project whose worker `Web` waits for an answer while it works on `src/a.ts`.
async fn busy_worker() -> Lab {
    busy_worker_in(true).await
}

async fn busy_worker_in(repository: bool) -> Lab {
    let lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    let project = lab.service.orchestra("o1").unwrap().folder;
    if repository {
        committed(std::path::Path::new(&project));
    }
    lab.tell("o1", planning_files("Web", "ASK git push", &["src/a.ts"]))
        .await;
    lab.press("o1").await;
    lab.all("the question", |all| {
        workers(all).iter().any(|w| w.ask.is_some())
    })
    .await;
    lab
}

#[tokio::test(flavor = "multi_thread")]
async fn work_that_touches_other_files_runs_beside_in_a_worktree_of_its_own() {
    let lab = busy_worker().await;
    lab.tell(
        "o1",
        planning_files("Web", "ECHO xong trang b", &["src/b.ts"]),
    )
    .await;
    lab.press("o1").await;
    let all = lab
        .all("the second report", |all| {
            reported(all, "o1", "xong trang b")
        })
        .await;
    let crew = workers(&all);
    let names: Vec<&str> = crew.iter().map(|w| w.name.as_str()).collect();
    assert_eq!(names, ["Web", "Web 2"]);
    assert_ne!(crew[0].folder, crew[1].folder);
    assert!(
        std::path::Path::new(&crew[1].folder).join(".git").is_file(),
        "{}",
        crew[1].folder
    );
    // The first one still works.
    assert!(crew[0].ask.is_some());
    lab.end().await;
}

/// TC-REUSE-02: once merged it is as good as new: it stays, and gets the next part.
#[tokio::test(flavor = "multi_thread")]
async fn a_second_worker_stays_after_its_merge_and_works_on_the_merged_code() {
    let lab = busy_worker().await;
    give_web(&lab, "ECHO trang b", "src/b.ts", |all| {
        reported(all, "o1", "trang b")
    })
    .await;
    let tree = workers(&lab.service.orchestras())[1].folder.clone();
    std::fs::write(format!("{tree}/b.ts"), "b").unwrap();
    git_in(&tree, &["add", "b.ts"]);
    git_in(&tree, &["commit", "-qm", "b"]);
    let branch = git_in(&tree, &["rev-parse", "--abbrev-ref", "HEAD"]);
    let merge = ["merge", "-q", "--no-ff", "--no-edit", &branch];
    git_in(&lab.project(), &merge);
    let merged = git_in(&lab.project(), &["rev-parse", "HEAD"]);
    lab.tell("o1", "ECHO gộp xong".to_owned()).await;
    lab.all("the turn after the merge", |all| {
        said(all, "o1", "gộp xong")
    })
    .await;
    give_web(&lab, "ECHO trang c", "src/c.ts", |all| {
        reported(all, "o1", "trang c")
    })
    .await;
    assert_eq!(names_of(&lab), ["Web", "Web 2"]);
    assert_eq!(git_in(&tree, &["rev-parse", "HEAD"]), merged);
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_merged_second_worker_with_a_part_still_waiting_for_it_stays() {
    let lab = busy_worker().await;
    lab.tell("o1", planning_files("Web", "ECHO trang b", &["src/b.ts"]))
        .await;
    lab.press("o1").await;
    let all = lab
        .all("the second report", |all| reported(all, "o1", "trang b"))
        .await;
    let tree = workers(&all)[1].folder.clone();
    let git = |args: &[&str]| {
        let ran = std::process::Command::new("git")
            .current_dir(&tree)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .output()
            .unwrap();
        assert!(ran.status.success(), "{args:?} {ran:?}");
        String::from_utf8_lossy(&ran.stdout).trim().to_owned()
    };
    std::fs::write(format!("{tree}/b.ts"), "b").unwrap();
    git(&["add", "b.ts"]);
    git(&["commit", "-qm", "b"]);
    let branch = git(&["rev-parse", "--abbrev-ref", "HEAD"]);
    // A further part for the second one, after one the busy worker has not finished.
    let parts = json!([
        { "id": "1", "title": "Trước", "after": [], "to": "Web", "files": ["src/a.ts"], "done": "xong việc", "check": "không", "task": "ECHO trước" },
        { "id": "2", "title": "Sau", "after": ["1"], "to": "Web 2", "files": ["src/c.ts"], "done": "xong việc", "check": "không", "task": "ECHO sau" },
    ]);
    lab.tell("o1", format!("ECHO ```plan\n{parts}\n```")).await;
    lab.press("o1").await;
    let project = lab.service.orchestra("o1").unwrap().folder;
    let merged = std::process::Command::new("git")
        .current_dir(&project)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(["merge", "-q", "--no-edit", &branch])
        .status()
        .unwrap();
    assert!(merged.success());
    for log in ["argv.log", "config.log", "pid.log"] {
        std::fs::remove_file(format!("{tree}/{log}")).unwrap();
    }
    lab.tell("o1", "ECHO gộp xong".to_owned()).await;
    lab.all("the turn after the merge", |all| {
        said(all, "o1", "gộp xong")
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(workers(&lab.service.orchestras()).len(), 2);
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn work_that_touches_the_same_file_or_a_shared_one_waits_its_turn() {
    for files in [&["src/a.ts"][..], &["package-lock.json"], &[]] {
        let lab = busy_worker().await;
        lab.tell("o1", planning_files("Web", "ECHO sau", files))
            .await;
        lab.press("o1").await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        let all = lab.service.orchestras();
        assert_eq!(workers(&all).len(), 1, "{files:?}");
        lab.end().await;
    }
}

/// Runs git as the user would, and gives what it printed.
fn git_in(at: &str, args: &[&str]) -> String {
    let ran = std::process::Command::new("git")
        .current_dir(at)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .output()
        .unwrap();
    assert!(ran.status.success(), "{args:?} {ran:?}");
    String::from_utf8_lossy(&ran.stdout).trim().to_owned()
}

/// Gives "Web" a part on `file` and waits until `done`.
async fn give_web(lab: &Lab, task: &str, file: &str, done: impl Fn(&[Orchestra]) -> bool) {
    lab.tell("o1", planning_files("Web", task, &[file])).await;
    lab.press("o1").await;
    lab.all(task, done).await;
}

fn names_of(lab: &Lab) -> Vec<String> {
    let all = lab.service.orchestras();
    workers(&all).iter().map(|w| w.name.clone()).collect()
}

/// TC-REUSE-02, TC-REUSE-04: the free one of the family is taken, on the present code and in a new
/// session; with all of them at work there is one more.
#[tokio::test(flavor = "multi_thread")]
async fn a_free_worker_of_the_family_is_used_again() {
    let lab = busy_worker().await;
    give_web(&lab, "ECHO trang b", "src/b.ts", |all| {
        reported(all, "o1", "trang b")
    })
    .await;
    git_in(
        &lab.project(),
        &["commit", "-q", "--allow-empty", "-m", "mới"],
    );
    let now = git_in(&lab.project(), &["rev-parse", "HEAD"]);
    give_web(&lab, "ECHO trang c", "src/c.ts", |all| {
        reported(all, "o1", "trang c")
    })
    .await;
    assert_eq!(names_of(&lab), ["Web", "Web 2"]);
    let all = lab.service.orchestras();
    let second = workers(&all)[1].clone();
    assert_eq!(git_in(&second.folder, &["rev-parse", "HEAD"]), now);
    let asked = |item: &ChatItem| matches!(&item.body, ChatBody::Text { text } if text.contains("Đã ghi sổ"));
    assert!(second.chat.iter().any(asked), "{:?}", second.chat);

    let two_ask = |all: &[Orchestra]| workers(all).iter().filter(|w| w.ask.is_some()).count() == 2;
    give_web(&lab, "ASK git push\ntrang d", "src/d.ts", two_ask).await;
    assert_eq!(names_of(&lab), ["Web", "Web 2"]);
    give_web(&lab, "ECHO trang e", "src/e.ts", |all| {
        reported(all, "o1", "trang e")
    })
    .await;
    assert_eq!(names_of(&lab), ["Web", "Web 2", "Web 3"]);
    lab.end().await;
}

/// TC-REUSE-02: what a free worker has not merged or not committed stays as it is.
#[tokio::test(flavor = "multi_thread")]
async fn work_not_merged_or_not_committed_is_left_alone() {
    for commits in [true, false] {
        let lab = busy_worker().await;
        give_web(&lab, "ECHO trang b", "src/b.ts", |all| {
            reported(all, "o1", "trang b")
        })
        .await;
        let tree = workers(&lab.service.orchestras())[1].folder.clone();
        std::fs::write(format!("{tree}/b.ts"), "b").unwrap();
        if commits {
            git_in(&tree, &["add", "b.ts"]);
            git_in(&tree, &["commit", "-qm", "b"]);
        }
        let before = git_in(&tree, &["rev-parse", "HEAD"]);
        git_in(
            &lab.project(),
            &["commit", "-q", "--allow-empty", "-m", "mới"],
        );
        assert!(
            lab.service
                .work_of("o1")
                .contains("Web 2: giữ việc chưa gộp")
        );
        give_web(&lab, "ECHO trang c", "src/c.ts", |all| {
            reported(all, "o1", "trang c")
        })
        .await;
        assert_eq!(names_of(&lab), ["Web", "Web 2", "Web 3"], "{commits}");
        assert_eq!(git_in(&tree, &["rev-parse", "HEAD"]), before);
        assert!(std::path::Path::new(&tree).join("b.ts").exists());
        lab.end().await;
    }
}

/// TC-REUSE-03: what a worker is for is shown, kept, and told to a new session of its project.
#[tokio::test(flavor = "multi_thread")]
async fn a_worker_says_what_it_is_for() {
    let mut lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    let secret = format!("ghp_{}", "b2".repeat(15));
    let part = json!([{ "id": "1", "title": format!("Hợp đồng {secret}"), "after": [], "to": "Web",
        "done": "xong việc", "check": "không", "task": "ECHO một", "files": ["src/deal/a.ts"] }]);
    lab.tell("o1", format!("ECHO ```plan\n{part}\n```")).await;
    lab.press("o1").await;
    lab.all("the report", |all| reported(all, "o1", "một"))
        .await;
    let knows = |lab: &Lab| {
        let all = lab.service.orchestras();
        let one = serde_json::to_value(workers(&all)[0]).unwrap();
        one["knows"].as_str().unwrap_or_default().to_owned()
    };
    let label = knows(&lab);
    assert!(
        label.starts_with("Hợp đồng") && label.contains("src/deal"),
        "{label}"
    );
    assert!(
        !label.contains("ghp_") && label.chars().count() <= 80,
        "{label}"
    );
    lab.service.shutdown().await;
    lab.service = started_again(&lab.root, LONG).await;
    assert_eq!(knows(&lab), label);
    let work = lab.service.work_of("o1");
    let line = work
        .lines()
        .find(|l| l.starts_with("- Thợ Web: rảnh"))
        .unwrap();
    assert!(
        line.contains(&label) && line.contains("phần cuối"),
        "{work}"
    );
    // A new session of the project begins with its workers.
    lab.run(Command::Fresh {
        id: "o1".to_owned(),
    })
    .await
    .unwrap();
    lab.tell("o1", "ECHO mới".to_owned()).await;
    lab.all("a new session", |all| said(all, "o1", "mới")).await;
    let starts = lab.noted("argv.log");
    let prompt = starts.iter().rev().find_map(|args| {
        value_after(args, "--append-system-prompt").filter(|p| !p.contains("name in the app"))
    });
    let prompt = prompt.unwrap();
    assert!(
        prompt.contains("- Thợ Web: rảnh") && prompt.contains(&label),
        "{prompt}"
    );
    lab.end().await;
}

/// The system prompts of the programs started for the one named `name`, oldest first.
fn prompts_of(lab: &Lab, name: &str) -> Vec<String> {
    let said = format!("name in the app: {name}.");
    let starts = lab.noted("argv.log");
    let prompts = starts
        .iter()
        .filter_map(|args| value_after(args, "--append-system-prompt"));
    let mine = prompts.filter(|prompt| prompt.contains(&said));
    mine.collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_named_after_a_role_of_the_user_is_told_it_and_the_file_is_left_alone() {
    let lab = Lab::new(LONG).await;
    let roles = lab.root.join("agents");
    std::fs::create_dir_all(&roles).unwrap();
    let file = "---\nname: web\npermissionMode: bypassPermissions\n---\nChỉ sửa giao diện.\n";
    std::fs::write(roles.join("web.md"), file).unwrap();
    lab.service.keep_roles(roles.clone());
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    lab.tell("o1", planning("Web", "ECHO một")).await;
    lab.press("o1").await;
    lab.all("the first report", |all| reported(all, "o1", "một"))
        .await;
    let worker = prompts_of(&lab, "Web");
    let worker = worker.last().unwrap();
    assert!(worker.contains("Chỉ sửa giao diện."), "{worker}");
    // Only its words: what the file asks of the program itself is not passed on.
    assert!(!worker.contains("bypassPermissions"), "{worker}");
    // The project is told which names there are.
    let starts = lab.noted("argv.log");
    let mut prompts = starts
        .iter()
        .filter_map(|args| value_after(args, "--append-system-prompt"));
    let named = prompts.any(|prompt| prompt.contains("đúng tên vai\nweb"));
    assert!(named, "{starts:?}");
    assert_eq!(std::fs::read_to_string(roles.join("web.md")).unwrap(), file);
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_user_forbids_is_given_at_every_start_to_everyone_below_word_for_word() {
    const BAN: &str = "Để yên thư mục X, đừng đụng.";
    let lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    let head = lab.service.orchestras();
    let head = head.iter().find(|o| o.role.is_some()).unwrap().id.clone();
    lab.run(Command::Rules {
        id: head.clone(),
        text: BAN.to_owned(),
    })
    .await
    .unwrap();
    lab.tell("o1", planning("Web", "ECHO một")).await;
    lab.press("o1").await;
    lab.all("the first report", |all| reported(all, "o1", "một"))
        .await;
    let first = prompts_of(&lab, "Web");
    assert!(first.last().unwrap().contains(BAN), "{first:?}");
    // A second ban of the project's own comes on top, at the worker's next start.
    lab.run(Command::Rules {
        id: "o1".to_owned(),
        text: "Không đẩy lên GitHub.".to_owned(),
    })
    .await
    .unwrap();
    lab.tell("o1", planning("Web", "ECHO hai")).await;
    lab.press("o1").await;
    lab.all("the second report", |all| reported(all, "o1", "hai"))
        .await;
    let again = prompts_of(&lab, "Web");
    // One to write its notes, one for the new work.
    assert_eq!(again.len(), 3, "{again:?}");
    for told in &again[1..] {
        assert!(told.contains(BAN) && told.contains("Không đẩy lên GitHub."));
    }
    let long = "x".repeat(5000);
    let refused = lab
        .run(Command::Rules {
            id: head,
            text: long,
        })
        .await;
    assert!(refused.is_err());
    lab.end().await;
}

/// The starts whose system prompt holds `words`, oldest first.
fn starts_told(lab: &Lab, words: &str) -> Vec<Value> {
    let starts = lab.noted("argv.log").into_iter();
    let told = |args: &Value| {
        value_after(args, "--append-system-prompt").is_some_and(|prompt| prompt.contains(words))
    };
    starts.filter(told).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_levels_above_cannot_edit_a_worker_is_sonnet_and_a_checker_starts_anew() {
    let lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    for said in ["một", "hai"] {
        let part = json!([{ "id": "1", "title": "Phần", "after": [], "to": "Kiểm thử",
            "task": "Soát bản sửa", "done": said, "check": "không" }]);
        lab.tell("o1", format!("ECHO ```plan\n{part}\n```")).await;
        lab.press("o1").await;
        lab.all("the report", |all| {
            let project = all.iter().find(|o| o.id == "o1").unwrap();
            project
                .jobs
                .iter()
                .any(|job| job.state == JobState::Done && job.tail.iter().any(|l| l.contains(said)))
        })
        .await;
    }
    let project = starts_told(&lab, "You have lasting workers");
    let denied = value_after(&project[0], "--disallowed-tools").unwrap_or_default();
    assert!(
        denied.contains("Edit") && denied.contains("Write"),
        "{project:?}"
    );
    let checks = starts_told(&lab, "name in the app: Kiểm thử.");
    assert_eq!(checks.len(), 2, "{checks:?}");
    for check in &checks {
        assert_eq!(
            value_after(check, "--model").as_deref(),
            Some("sonnet"),
            "{check}"
        );
        assert!(value_after(check, "--resume").is_none(), "{check}");
        let denied = value_after(check, "--disallowed-tools").unwrap();
        assert!(
            denied.contains("Edit") && denied.contains("Write"),
            "{check}"
        );
    }
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_is_off_once_it_has_reported_and_the_user_can_add_one() {
    let lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    lab.tell("o1", planning("Web", "ECHO xong")).await;
    lab.press("o1").await;
    // No ten minutes of waiting: it remembers, and no program runs for it.
    lab.all("the worker off", |all| {
        reported(all, "o1", "xong") && workers(all)[0].asleep
    })
    .await;
    let hire = |name: &str| Command::Hire {
        id: "o1".to_owned(),
        name: name.to_owned(),
    };
    lab.run(hire("App")).await.unwrap();
    let all = lab.service.orchestras();
    let names: Vec<&str> = workers(&all).iter().map(|w| w.name.as_str()).collect();
    assert_eq!(names, ["Web", "App"]);
    // What is over goes from the list when the user says so; what is not there is an error.
    let forget = |job_id: Option<String>| Command::ForgetJob {
        id: "o1".to_owned(),
        job_id,
    };
    assert!(lab.run(forget(Some("j99".to_owned()))).await.is_err());
    lab.run(forget(None)).await.unwrap();
    let all = lab.service.orchestras();
    let project = all.iter().find(|o| o.id == "o1").unwrap();
    assert!(project.jobs.is_empty(), "{:?}", project.jobs);
    // One that is let go leaves its notes to the next of its name.
    let web = workers(&all)[0].id.clone();
    lab.service.write_notes(&web, "cổng 3000 bị chiếm").unwrap();
    lab.service.let_go(&web).unwrap();
    lab.tell("o1", planning("Web", "ECHO lại")).await;
    lab.press("o1").await;
    let all = lab
        .all("the second report", |all| reported(all, "o1", "lại"))
        .await;
    let again = workers(&all).into_iter().find(|w| w.name == "Web").unwrap();
    assert_ne!(again.id, web);
    let notes = lab.service.read_notes(&again.id).unwrap();
    assert!(notes.contains("cổng 3000"), "{notes}");
    assert!(lab.run(hire("app")).await.is_err(), "the same name twice");
    assert!(lab.run(hire("  ")).await.is_err(), "no name");
    let head = all
        .iter()
        .find(|o| o.role == Some(pa_orchestra::wire::Role::Lead));
    let at_head = Command::Hire {
        id: head.unwrap().id.clone(),
        name: "Web".to_owned(),
    };
    assert!(
        lab.run(at_head).await.is_err(),
        "the head has projects, not workers"
    );
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_report_without_a_new_commit_is_said_to_have_none() {
    let lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    let project = lab.service.orchestra("o1").unwrap().folder;
    committed(std::path::Path::new(&project));
    lab.tell("o1", planning("Web", "ECHO xong rồi")).await;
    lab.press("o1").await;
    let all = lab
        .all("the report", |all| reported(all, "o1", "xong rồi"))
        .await;
    let job = &all.iter().find(|o| o.id == "o1").unwrap().jobs[0];
    assert!(
        job.tail
            .iter()
            .any(|line| line.contains("không thấy commit mới")),
        "{:?}",
        job.tail
    );
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn short_of_memory_a_program_at_rest_leaves_much_sooner() {
    let lab = Lab::new(Duration::from_secs(40)).await;
    lab.service.set_memory_floor(u64::MAX, || 0);
    lab.tell("o1", "ECHO chào".to_owned()).await;
    // A tenth of the usual rest.
    lab.all("asleep", |all| all[0].asleep).await;
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_user_reads_edits_and_removes_a_notebook_and_no_key_stays_in_it() {
    let lab = Lab::new(LONG).await;
    assert_eq!(lab.service.read_notes("o1").unwrap(), "");
    lab.service
        .write_notes(
            "o1",
            "## Đã quyết\nDùng pnpm\nDATABASE_PASSWORD=hunter2hunter2",
        )
        .unwrap();
    let kept = lab.service.read_notes("o1").unwrap();
    assert!(
        kept.contains("Dùng pnpm") && !kept.contains("hunter2"),
        "{kept}"
    );
    lab.service.write_notes("o1", "  ").unwrap();
    assert_eq!(lab.service.read_notes("o1").unwrap(), "");
    assert!(!lab.service.notebook("o1").exists());
    assert!(lab.service.read_notes("../o1").is_err());
    assert!(lab.service.write_notes("nobody", "x").is_err());
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn omp_is_told_what_the_user_forbids_too() {
    let mut lab = Lab::new(LONG).await;
    replace_conductor(&mut lab, Engine::Omp).await;
    let rules = Command::Rules {
        id: "o2".to_owned(),
        text: "Để yên thư mục kho-cu".to_owned(),
    };
    lab.run(rules).await.unwrap();
    lab.tell("o2", "Chào".to_owned()).await;
    lab.until("the reply", says("Chào")).await;
    let told = value_after(&lab.noted("argv.log")[0], "--append-system-prompt").unwrap();
    assert!(told.contains("kho-cu"), "{told}");
    lab.end().await;
}

/// Two parts of one plan for two different workers.
fn planning_two(one: (&str, &str), other: (&str, &str), after: &[&str]) -> String {
    let part = json!([
        { "id": "1", "title": "Một", "after": [], "to": one.0, "done": "xong việc", "check": "không", "task": one.1 },
        { "id": "2", "title": "Hai", "after": after, "to": other.0, "done": "xong việc", "check": "không", "task": other.1 },
    ]);
    format!("ECHO ```plan\n{part}\n```")
}

fn states(all: &[Orchestra], id: &str) -> Vec<JobState> {
    let found = all.iter().find(|o| o.id == id);
    found.map_or_else(Vec::new, |o| o.jobs.iter().map(|j| j.state).collect())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_part_after_one_that_failed_does_not_wait_for_ever() {
    let lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    let plan = planning_two(("Web", "CRASH now"), ("App", "ECHO sau"), &["1"]);
    lab.tell("o1", plan).await;
    lab.press("o1").await;
    lab.all("both over", |all| {
        states(all, "o1") == [JobState::Failed, JobState::Stopped]
    })
    .await;
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_worker_at_work_ends_the_job_it_had() {
    let lab = busy_worker().await;
    let worker = workers(&lab.service.orchestras())[0].id.clone();
    lab.run(Command::Remove { id: worker }).await.unwrap();
    lab.all("the job over", |all| {
        states(all, "o1") == [JobState::Failed]
    })
    .await;
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn new_workers_keep_to_the_limit_of_programs() {
    let lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    let project = lab.service.orchestra("o1").unwrap().folder;
    committed(std::path::Path::new(&project));
    lab.service.set_conductor_limit(1);
    let plan = planning_two(("Web", "CHILD ngủ"), ("App", "CHILD ngủ"), &[]);
    lab.tell("o1", plan).await;
    lab.press("o1").await;
    lab.all("one waits", |all| workers(all).iter().any(|w| w.queued))
        .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let all = lab.service.orchestras();
    let waiting = workers(&all).iter().filter(|w| w.queued).count();
    assert_eq!(waiting, 1, "{all:#?}");
    // The part that has no place yet is not said to run.
    let mut parts = states(&all, "o1");
    parts.sort_by_key(|state| *state == JobState::Wait);
    assert_eq!(parts, [JobState::Run, JobState::Wait]);
    let project = all.iter().find(|o| o.id == "o1").unwrap();
    let why: Vec<&str> = project
        .jobs
        .iter()
        .filter_map(|j| j.waits.as_deref())
        .collect();
    assert!(why.len() == 1 && why[0].starts_with("chờ chỗ"), "{why:?}");
    // The one above them answers all the same.
    lab.tell("o1", "ECHO nghe đây".to_owned()).await;
    lab.all("the answer", |all| said(all, "o1", "nghe đây"))
        .await;
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn workers_that_ask_leave_their_place_to_others() {
    let lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    let project = lab.service.orchestra("o1").unwrap().folder;
    committed(std::path::Path::new(&project));
    lab.service.set_conductor_limit(1);
    let plan = planning_two(("Web", "ASK git push"), ("App", "ASK git push"), &[]);
    lab.tell("o1", plan).await;
    lab.press("o1").await;
    lab.all("both ask", |all| {
        workers(all).iter().filter(|w| w.ask.is_some()).count() == 2
    })
    .await;
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn two_workers_in_one_folder_take_turns() {
    // No repository: neither can have a worktree of its own.
    let lab = busy_worker_in(false).await;
    lab.tell("o1", planning_files("App", "ECHO xong app", &["src/b.ts"]))
        .await;
    lab.press("o1").await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let all = lab.service.orchestras();
    assert!(!reported(&all, "o1", "xong app"), "{all:#?}");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_report_of_a_worker_in_its_own_worktree_names_its_branch() {
    let lab = busy_worker().await;
    lab.tell(
        "o1",
        planning_files("Web", "ECHO xong trang b", &["src/b.ts"]),
    )
    .await;
    lab.press("o1").await;
    lab.all("the branch", |all| reported(all, "o1", "Nhánh orchestra/"))
        .await;
    let all = lab.service.orchestras();
    let second = workers(&all)[1];
    let (id, folder) = (second.id.clone(), second.folder.clone());
    lab.run(Command::Remove { id }).await.unwrap();
    let made = lab.service.made();
    assert!(
        made.iter()
            .any(|m| m.child.folder.as_deref() == Some(&folder)),
        "not the app's to clean up: {made:?}"
    );
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn going_on_with_a_workers_part_gives_it_to_the_worker_alone() {
    let lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    lab.tell("o1", planning("Web", "CRASH now")).await;
    lab.press("o1").await;
    let all = lab
        .all("failed", |all| states(all, "o1") == [JobState::Failed])
        .await;
    let job = all.iter().find(|o| o.id == "o1").unwrap().jobs[0]
        .id
        .clone();
    lab.run(Command::ContinueJob {
        id: "o1".to_owned(),
        job_id: job,
        home: None,
    })
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    // The project's conductor is not told to go on with it as well.
    let all = lab.service.orchestras();
    let project = all.iter().find(|o| o.id == "o1").unwrap();
    let told = serde_json::to_string(&project.chat).unwrap();
    assert!(!told.contains("Làm tiếp"), "{told}");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_workers_common_points_go_up_to_the_project_and_the_head() {
    let lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    lab.tell("o1", planning("Web", "ECHO xong")).await;
    lab.press("o1").await;
    lab.all("its report", |all| reported(all, "o1", "xong"))
        .await;
    let all = lab.service.orchestras();
    let worker = workers(&all)[0].clone();
    let project = worker.parent.clone().unwrap();
    let head = all
        .iter()
        .find(|o| o.role == Some(pa_orchestra::wire::Role::Lead))
        .unwrap()
        .id
        .clone();

    let notes = |points: &str| {
        let sections = [
            "Mục tiêu",
            "Ràng buộc",
            "Đã quyết",
            "Đã thử hỏng",
            "Việc dở",
            "Câu hỏi mở",
        ];
        let body: String = sections.map(|one| format!("## {one}\nkhông\n")).concat();
        format!("```notes\n{body}## Điểm chung\n{points}\n```")
    };
    let first = notes("- Cổng 3101 dành cho backend\n- API_TOKEN=abc123");
    assert!(lab.service.bring_notes(&worker.id, &[first], None));
    // Said again in other letters: one entry, not two.
    let again = notes("- cổng 3101  dành cho Backend");
    assert!(lab.service.bring_notes(&worker.id, &[again], None));

    // The original record: every version as it was written, in order, never written over.
    let record = lab
        .root
        .join("home")
        .join("record")
        .join(format!("{}.md", worker.id));
    let record = std::fs::read_to_string(record).unwrap();
    assert!(
        record.contains("giao") && record.contains("báo cáo"),
        "{record}"
    );
    assert_eq!(record.matches("Cổng 3101").count(), 1, "{record}");
    assert_eq!(record.matches("cổng 3101").count(), 1, "{record}");
    assert!(!record.contains("abc123"), "{record}");

    for id in [&project, &head] {
        let text = lab.service.read_notes(id).unwrap();
        let lower = text.to_lowercase();
        assert_eq!(lower.matches("3101").count(), 1, "{text}");
        assert!(text.contains(&format!("nguồn: {}", worker.name)), "{text}");
        assert!(text.contains(", 20"), "a date: {text}");
        assert!(!text.contains("abc123"), "{text}");
    }
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_user_decides_is_written_into_the_projects_notebook() {
    let lab = Lab::new(LONG).await;
    let ask = json!({ "type": "control_request", "request_id": "r1", "request": {
        "subtype": "can_use_tool", "tool_name": "AskUserQuestion", "tool_use_id": "u1",
        "requires_user_interaction": true,
        "input": { "questions": [{ "question": "Lưu bằng gì?",
            "options": [{ "label": "Postgres" }, { "label": "Tệp" }] }] } } });
    let lines = lab.root.join("ask.jsonl");
    std::fs::write(&lines, format!("{ask}\n")).unwrap();
    lab.tell("o1", format!("REPLAY {}", lines.display())).await;
    let all = lab
        .all("the question", |all| all.iter().any(|o| o.ask.is_some()))
        .await;
    let id = all[0].ask.clone().unwrap().id;
    let answer = Command::Answer {
        id: "o1".to_owned(),
        ask_id: id,
        values: vec!["Tệp".to_owned()],
    };
    lab.run(answer).await.unwrap();
    let text = lab.service.read_notes("o1").unwrap();
    assert!(
        text.contains("Lưu bằng gì? → Tệp (nguồn: người dùng"),
        "{text}"
    );
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reviewer_of_the_user_is_called_when_needed_reads_only_and_goes_off() {
    let lab = Lab::new(LONG).await;
    let roles = lab.root.join("agents");
    std::fs::create_dir_all(&roles).unwrap();
    std::fs::write(roles.join("security-reviewer.md"), "Tìm lỗ hổng.\n").unwrap();
    lab.service.keep_roles(roles);
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    let part = json!([{ "id": "1", "title": "Soát", "after": [], "to": "security-reviewer",
        "task": "Soát bản sửa", "done": "không lỗ hổng", "check": "không" }]);
    lab.tell("o1", format!("ECHO ```plan\n{part}\n```")).await;
    lab.press("o1").await;
    lab.all("the review, then off", |all| {
        reported(all, "o1", "không lỗ hổng") && workers(all)[0].asleep
    })
    .await;
    let starts = starts_told(&lab, "name in the app: security-reviewer.");
    assert_eq!(starts.len(), 1, "{starts:?}");
    let denied = value_after(&starts[0], "--disallowed-tools").unwrap();
    assert!(
        denied.contains("Edit") && denied.contains("Write"),
        "{denied}"
    );
    assert!(prompts_of(&lab, "security-reviewer")[0].contains("Tìm lỗ hổng."));
    lab.end().await;
}

/// A project whose plan from above has sent its worker's part to danh3. Answers the lab, the job
/// and the worker.
async fn worker_elsewhere() -> (Lab, String, String) {
    let lab = Lab::new(LONG).await;
    lab.service.route_with(Box::new(|_| true));
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    let head = lab.service.orchestras();
    let head = head.iter().find(|o| o.role.is_some()).unwrap().id.clone();
    lab.tell(&head, planning("Cáo", "PLAN App|ECHO xong màn hình"))
        .await;
    lab.press(&head).await;
    let all = lab
        .all("the plan below", |all| {
            all.iter().any(|o| o.id == "o1" && o.plan.is_some())
        })
        .await;
    let project = all.iter().find(|o| o.id == "o1").unwrap();
    let plan = project.plan.clone().unwrap();
    let job = plan.parts[0].job_id.clone();
    let away = [(job.clone(), "danh3".to_owned(), "Cloud trước".to_owned())];
    let models = std::collections::BTreeMap::new();
    lab.service
        .approve_plan("o1", &plan.plan_id, &away, &models)
        .unwrap();
    let all = lab
        .all("the worker elsewhere", |all| {
            workers(all).iter().any(|w| w.machine.is_some())
        })
        .await;
    let worker = workers(&all)[0].id.clone();
    (lab, job, worker)
}

/// Words and the stop button must reach the work, not a second program of the worker here.
#[tokio::test(flavor = "multi_thread")]
async fn a_worker_elsewhere_is_not_started_here_by_a_message_and_stop_reaches_its_job() {
    let (lab, job, worker) = worker_elsewhere().await;
    let said = lab
        .run(Command::Send {
            id: worker.clone(),
            text: "thêm nút".to_owned(),
            job_id: None,
        })
        .await;
    assert!(said.unwrap_err().contains("danh3"));
    lab.run(Command::Stop { id: worker }).await.unwrap();
    let project = lab.service.orchestra("o1").unwrap();
    let entry = project.jobs.iter().find(|j| j.id == job).unwrap();
    assert_eq!(entry.state, JobState::Stopped, "{entry:#?}");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_part_brought_home_goes_to_its_worker_again() {
    let (lab, job, worker) = worker_elsewhere().await;
    assert!(lab.service.remote_update(
        "o1",
        &RemoteUpdate {
            job_ids: vec![job.clone()],
            machine: "danh3".to_owned(),
            state: JobState::Failed,
            reason: Some("Mất liên lạc".to_owned()),
            branch: None,
            consent: None,
            lines: Vec::new(),
            changes: None,
            silent: false,
            proofs: Vec::new(),
        }
    ));
    lab.run(Command::ContinueJob {
        id: "o1".to_owned(),
        job_id: job,
        home: Some(true),
    })
    .await
    .unwrap();
    // The worker itself does it, here: it says the words of its own part.
    lab.all("its worker at it", |all| {
        said(all, &worker, "xong màn hình")
    })
    .await;
    lab.end().await;
}

/// One at work here is not sent to a machine beside itself on other files: a second one takes it.
#[tokio::test(flavor = "multi_thread")]
async fn a_worker_busy_here_does_not_also_run_on_a_machine() {
    let lab = busy_worker().await;
    lab.tell("o1", planning_files("Web", "ECHO trang b", &["src/b.ts"]))
        .await;
    let all = lab
        .all("a plan", |all| {
            all.iter().any(|o| o.id == "o1" && o.plan.is_some())
        })
        .await;
    let plan = all.iter().find(|o| o.id == "o1").unwrap().plan.clone();
    let plan = plan.unwrap();
    let job = plan.parts[0].job_id.clone();
    let away = [(job, "danh3".to_owned(), "Cloud trước".to_owned())];
    let models = std::collections::BTreeMap::new();
    lab.service
        .approve_plan("o1", &plan.plan_id, &away, &models)
        .unwrap();
    lab.all("a second worker", |all| workers(all).len() == 2)
        .await;
    lab.end().await;
}

/// Two new workers of one repository do not wait for each other's folder.
#[tokio::test(flavor = "multi_thread")]
async fn workers_of_one_repository_run_side_by_side_from_the_first_press() {
    let lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    let project = lab.service.orchestra("o1").unwrap().folder;
    committed(std::path::Path::new(&project));
    let part = |id: &str, to: &str, file: &str| {
        json!({ "id": id, "title": to, "after": [], "to": to, "files": [file],
            "done": "xong việc", "check": "không", "task": "ASK git push" })
    };
    let parts = json!([
        part("1", "Backend", "backend/a.js"),
        part("2", "Web", "web/b.js"),
        part("3", "App", "app/c.js"),
    ]);
    lab.tell("o1", format!("ECHO ```plan\n{parts}\n```")).await;
    lab.press("o1").await;
    let all = lab
        .all("all three at work", |all| {
            workers(all).iter().filter(|w| w.ask.is_some()).count() == 3
        })
        .await;
    // The first one too: in the project's folder it would commit on the branch the user has open.
    for one in workers(&all) {
        let tree = std::path::Path::new(&one.folder).join(".git");
        assert!(one.folder != project && tree.is_file(), "{}", one.folder);
    }
    lab.end().await;
}

/// Work that goes on from work done beside is told where that is: it is not in its folder.
#[tokio::test(flavor = "multi_thread")]
async fn a_later_part_is_told_the_branch_of_the_one_it_goes_on_from() {
    let lab = busy_worker().await;
    let part = |id: &str, after: &[&str], to: &str, task: &str| {
        json!({ "id": id, "title": to, "after": after, "to": to, "files": ["src/b.ts"],
            "done": "xong việc", "check": "không", "task": task })
    };
    let parts = json!([part("1", &[], "Trang", "ASK git push\ntrang b")]);
    lab.tell("o1", format!("ECHO ```plan\n{parts}\n```")).await;
    lab.press("o1").await;
    let all = lab
        .all("the second at work", |all| {
            workers(all).iter().filter(|w| w.ask.is_some()).count() == 2
        })
        .await;
    let tree = workers(&all)[1].folder.clone();
    let git = |args: &[&str]| {
        let ran = std::process::Command::new("git")
            .current_dir(&tree)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .output()
            .unwrap();
        assert!(ran.status.success(), "{args:?} {ran:?}");
        String::from_utf8_lossy(&ran.stdout).trim().to_owned()
    };
    git(&["commit", "-q", "--allow-empty", "-m", "b"]);
    let branch = git(&["rev-parse", "--abbrev-ref", "HEAD"]);
    let parts = json!([
        part("1", &[], "Trang", "ECHO sửa tiếp"),
        part("2", &["1"], "Ghép", "ECHO ghép"),
    ]);
    lab.tell("o1", format!("ECHO ```plan\n{parts}\n```")).await;
    lab.press("o1").await;
    let asked = workers(&all)[1].clone();
    let ask = asked.ask.unwrap();
    lab.run(Command::Answer {
        id: asked.id,
        ask_id: ask.id,
        values: vec!["allow".to_owned()],
    })
    .await
    .unwrap();
    lab.all("the later one told", |all| {
        workers(all).iter().any(|w| {
            w.name == "Ghép"
                && w.chat.iter().any(
                    |item| matches!(&item.body, ChatBody::User { text } if text.contains(&format!("git merge --no-edit {branch}"))),
                )
        })
    })
    .await;
    lab.end().await;
}

/// The checker is told the branch and commit of what it checks, when that is not in its folder.
#[tokio::test(flavor = "multi_thread")]
async fn a_checker_is_told_the_branch_of_work_done_beside() {
    let lab = busy_worker().await;
    lab.tell("o1", planning_files("Web", "ECHO trang b", &["src/b.ts"]))
        .await;
    lab.press("o1").await;
    let all = lab
        .all("the second report", |all| reported(all, "o1", "trang b"))
        .await;
    let tree = workers(&all)[1].folder.clone();
    let git = |args: &[&str]| {
        let ran = std::process::Command::new("git")
            .current_dir(&tree)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .output()
            .unwrap();
        assert!(ran.status.success(), "{args:?} {ran:?}");
        String::from_utf8_lossy(&ran.stdout).trim().to_owned()
    };
    std::fs::write(format!("{tree}/b.ts"), "b").unwrap();
    git(&["add", "b.ts"]);
    git(&["commit", "-qm", "b"]);
    let branch = git(&["rev-parse", "--abbrev-ref", "HEAD"]);
    let parts = json!([
        { "id": "1", "title": "Sửa b", "after": [], "to": "Web 2", "task": "ECHO sửa tiếp",
          "done": "xong việc", "check": "không", "files": ["src/b.ts"] },
        { "id": "2", "title": "Soát", "after": ["1"], "to": "Kiểm thử", "task": "Soát",
          "done": "đạt", "check": "không" }]);
    lab.tell("o1", format!("ECHO ```plan\n{parts}\n```")).await;
    lab.press("o1").await;
    lab.all("the checker told", |all| {
        workers(all).iter().any(|w| {
            w.name == "Kiểm thử"
                && w.chat.iter().any(
                    |item| matches!(&item.body, ChatBody::User { text } if text.contains(&branch)),
                )
        })
    })
    .await;
    lab.end().await;
}

/// A Claude Code in a terminal, as far as the app can see it: what it notes in its config folder.
#[derive(Debug)]
struct FakeCmd {
    /// The config folder, the folder it runs in and its session.
    account: PathBuf,
    folder: String,
    session: String,
    args: Vec<String>,
    typed: Mutex<String>,
    ended: AtomicBool,
}

impl FakeCmd {
    const PID: u32 = 7;

    fn note(&self, status: &str) {
        let folder = self.account.join("sessions");
        std::fs::create_dir_all(&folder).unwrap();
        let note = json!({ "pid": Self::PID, "sessionId": self.session, "status": status });
        std::fs::write(folder.join("7.json"), note.to_string()).unwrap();
    }

    /// One command, and the words after it.
    fn work(&self, text: &str) {
        use std::io::Write as _;
        self.note("busy");
        let plain = |c: char| if c.is_ascii_alphanumeric() { c } else { '-' };
        let name: String = self.folder.chars().map(plain).collect();
        let folder = self.account.join("projects").join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let call = json!({ "type": "tool_use", "id": "t1", "name": "Bash",
            "input": { "command": "cargo test" } });
        let result = json!({ "type": "tool_result", "tool_use_id": "t1", "content": "đạt" });
        let said = json!({ "type": "text", "text": "Đã làm: sửa trong cmd\nĐã kiểm: đạt\nCòn lại: không" });
        let line = |role: &str, content: Value| json!({ "type": role, "message": { "role": role, "content": content } });
        let file = folder.join(format!("{}.jsonl", self.session));
        let mut file = std::fs::File::options()
            .create(true)
            .append(true)
            .open(file)
            .unwrap();
        for entry in [
            line("user", json!(text)),
            line("assistant", json!([call])),
            line("user", json!([result])),
            line("assistant", json!([said])),
        ] {
            writeln!(file, "{entry}").unwrap();
        }
        self.note("idle");
    }
}

impl pa_orchestra::screen::Screen for FakeCmd {
    fn pid(&self) -> u32 {
        Self::PID
    }
    fn write(&self, text: &str) {
        let mut typed = self.typed.lock().unwrap();
        typed.push_str(text);
        let sent = typed.strip_suffix('\r').map(|text| {
            let text = text.trim_start_matches("\u{1b}[200~");
            text.trim_end_matches("\u{1b}[201~").to_owned()
        });
        if let Some(text) = sent {
            typed.clear();
            self.work(&text);
        }
    }
    fn is_typing(&self) -> bool {
        false
    }
    fn has_ended(&self) -> bool {
        self.ended.load(Ordering::Relaxed)
    }
    fn close(&self) {
        self.ended.store(true, Ordering::Relaxed);
    }
}

/// The terminals that were opened.
#[derive(Debug, Default)]
struct Opened(Mutex<Vec<Arc<FakeCmd>>>);

impl pa_orchestra::screen::Screens for Opened {
    fn open<'a>(
        &'a self,
        _conductor: &'a str,
        start: pa_orchestra::screen::Start,
    ) -> pa_orchestra::screen::Opening<'a> {
        let home = start
            .env
            .iter()
            .find(|(name, _)| name == "CLAUDE_CONFIG_DIR");
        let args = json!(start.args);
        let cmd = Arc::new(FakeCmd {
            account: PathBuf::from(&home.unwrap().1),
            folder: start.folder,
            session: value_after(&args, "--resume").unwrap().clone(),
            args: start.args,
            typed: Mutex::default(),
            ended: AtomicBool::new(false),
        });
        cmd.note("idle");
        self.0.lock().unwrap().push(Arc::clone(&cmd));
        Box::pin(async move { Ok(cmd as _) })
    }
}

/// The cmd asked for in the middle of a turn comes after it. Work done in it is reported and
/// traced like any other, and the end of the work, which sends a worker home, leaves it open.
#[tokio::test(flavor = "multi_thread")]
async fn a_workers_cmd_opens_after_its_turn_and_work_in_it_is_reported() {
    let lab = Lab::new(LONG).await;
    let account = lab.root.join("claude-work");
    std::fs::create_dir(&account).unwrap();
    let list = json!([{ "name": "Công ty", "dir": account }]);
    let file = lab.root.join("home").join("orchestra-accounts.json");
    std::fs::write(file, list.to_string()).unwrap();
    lab.service.choose_account("o1", Some("Công ty")).unwrap();
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    let opened = Arc::new(Opened::default());
    lab.service.keep_screens(Arc::clone(&opened) as _);
    lab.tell("o1", planning("Web", "ASK git push")).await;
    lab.press("o1").await;
    let asks = |all: &[Orchestra]| workers(all).iter().any(|w| w.ask.is_some());
    let all = lab.all("the question", asks).await;
    let worker = workers(&all)[0];
    let (id, ask) = (worker.id.clone(), worker.ask.clone().unwrap());
    let screen = Command::Screen {
        id: id.clone(),
        on: true,
    };
    lab.run(screen).await.unwrap();
    assert_eq!(opened.0.lock().unwrap().len(), 0, "its turn goes on");
    let answer = Command::Answer {
        id: id.clone(),
        ask_id: ask.id,
        values: vec!["allow".to_owned()],
    };
    lab.run(answer).await.unwrap();
    let over = |all: &[Orchestra]| {
        let giver = all.iter().find(|o| o.id == "o1").unwrap();
        giver.jobs.iter().all(|job| job.ended_at.is_some())
    };
    lab.all("the end of the first work", over).await;

    // It goes on from the first: other work would have it write its notes there.
    let first = lab.service.orchestra("o1").unwrap().jobs[0].id.clone();
    let next = planning("Web", "Làm trong cmd");
    let next = next.replacen("\"id\"", &format!("\"replaces\":[\"{first}\"],\"id\""), 1);
    lab.tell("o1", next).await;
    lab.press("o1").await;
    let told = |all: &[Orchestra]| reported(all, "o1", "sửa trong cmd");
    lab.all("the report from the cmd", told).await;
    let list = serde_json::from_value(json!({ "id": "o1", "owner": id })).unwrap();
    let ran = lab.service.trace_list(list).await.unwrap().items;
    let ran: Vec<_> = ran
        .iter()
        .map(|one| (one.what.as_str(), one.exit))
        .collect();
    assert_eq!(ran, [("cargo test", Some(0))]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let cmds = opened.0.lock().unwrap().clone();
    assert_eq!(cmds.len(), 1, "the same one all along");
    let narrow = |arg: &String| arg == "--setting-sources";
    assert!(cmds[0].args.iter().any(narrow), "{:?}", cmds[0].args);
    // TC-SCREEN-33: what it is told is in a file, or a long notebook would keep the cmd shut.
    let told = value_after(&json!(cmds[0].args), "--append-system-prompt-file");
    let told = std::fs::read_to_string(told.unwrap()).unwrap();
    assert!(told.contains("Your name in the app: Web."), "{told}");
    assert!(!cmds[0].ended.load(Ordering::Relaxed), "it stays open");
    lab.end().await;
    assert!(cmds[0].ended.load(Ordering::Relaxed));
}

/// Two projects with one place for a program between them: `Bận` of the first one has it.
async fn one_place_taken() -> Lab {
    let lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    lab.service.set_conductor_limit(1);
    lab.tell("o1", planning("Bận", "CHILD ngủ")).await;
    lab.press("o1").await;
    lab.all("the place taken", |all| {
        states(all, "o1") == [JobState::Run]
    })
    .await;
    let other = lab.root.join("khác");
    std::fs::create_dir_all(&other).unwrap();
    let other = other.to_string_lossy().into_owned();
    lab.run(Command::Create {
        name: "Khác".to_owned(),
        folder: other,
        engine: None,
        account: None,
        machine: None,
        model: None,
        mode: None,
    })
    .await
    .unwrap();
    lab
}

impl Lab {
    async fn add_worker(&self, id: &str, name: &str) {
        let command = Command::Hire {
            id: id.to_owned(),
            name: name.to_owned(),
        };
        self.run(command).await.unwrap();
    }
}

fn waits_of(all: &[Orchestra], id: &str) -> Vec<Option<String>> {
    let found = all.iter().find(|o| o.id == id);
    found.map_or_else(Vec::new, |o| {
        o.jobs.iter().map(|job| job.waits.clone()).collect()
    })
}

/// TC-WAIT-12: a stopped part that had no program yet had the folder: the next one gets it at once.
#[tokio::test(flavor = "multi_thread")]
async fn a_part_dropped_before_it_had_a_place_lets_the_next_one_go_on() {
    let lab = one_place_taken().await;
    let other = lab.service.orchestras();
    let other = other.iter().find(|o| o.name == "Khác").unwrap().id.clone();
    // `Sau` is made first and stands first in the list, but its work comes second.
    for to in ["Sau", "Trước"] {
        lab.add_worker(&other, to).await;
    }
    for to in ["Trước", "Sau"] {
        lab.tell(&other, planning(to, &format!("ECHO {to}"))).await;
        lab.press(&other).await;
    }
    let all = lab
        .all("one waits for the folder", |all| {
            waits_of(all, &other).len() == 2
        })
        .await;
    let why = waits_of(&all, &other);
    assert!(why[0].as_deref().unwrap().starts_with("chờ chỗ"), "{why:?}");
    assert_eq!(why[1].as_deref(), Some("Trước đang giữ thư mục chung"));
    let first = all.iter().find(|o| o.id == other).unwrap().jobs[0]
        .id
        .clone();
    lab.run(Command::StopJob {
        id: other.clone(),
        job_id: first,
    })
    .await
    .unwrap();
    // Not at the next event: nothing else may happen for long.
    let why = waits_of(&lab.service.orchestras(), &other);
    assert!(why[1].as_deref().unwrap().starts_with("chờ chỗ"), "{why:?}");
    lab.end().await;
}

/// TC-WAIT-13: added to work that has no program yet, it does not run either.
#[tokio::test(flavor = "multi_thread")]
async fn a_part_added_to_work_without_a_place_waits_with_it() {
    let lab = one_place_taken().await;
    let other = lab.service.orchestras();
    let other = other.iter().find(|o| o.name == "Khác").unwrap().id.clone();
    lab.tell(&other, planning("App", "ECHO một")).await;
    lab.press(&other).await;
    let part = json!([{ "id": "1", "title": "Thêm", "after": [], "to": "App", "add": true,
        "done": "xong việc", "check": "không", "task": "ECHO hai" }]);
    lab.tell(&other, format!("ECHO ```plan\n{part}\n```")).await;
    lab.press(&other).await;
    let all = lab.service.orchestras();
    assert_eq!(states(&all, &other), [JobState::Wait; 2]);
    let why = waits_of(&all, &other);
    let place = |why: &Option<String>| why.as_deref().is_some_and(|w| w.starts_with("chờ chỗ"));
    assert!(why.iter().all(place), "{why:?}");
    let said = lab.service.work_of(&other);
    assert!(said.contains("- Thợ App: đang chờ, chưa chạy"), "{said}");
    lab.end().await;
}

/// TC-WAIT-14: opened again, more is at work than there are places: only what runs says so.
#[tokio::test(flavor = "multi_thread")]
async fn after_a_restart_only_the_part_with_a_program_is_said_to_run() {
    let mut lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    let project = lab.service.orchestra("o1").unwrap().folder;
    committed(std::path::Path::new(&project));
    lab.service.set_conductor_limit(4);
    let parts: Vec<Value> = ["A", "B", "C", "D"]
        .map(|to| {
            json!({ "id": to, "title": to, "after": [], "to": to, "done": "xong việc",
                "check": "không", "task": "CHILD ngủ" })
        })
        .to_vec();
    let plan = format!("ECHO ```plan\n{}\n```", json!(parts));
    lab.tell("o1", plan).await;
    lab.press("o1").await;
    lab.all("all at work", |all| {
        workers(all).iter().filter(|w| !words(w).is_empty()).count() == 4
    })
    .await;
    assert_eq!(states(&lab.service.orchestras(), "o1"), [JobState::Run; 4]);
    lab.service.shutdown().await;
    // It starts with three places.
    lab.service = started_again(&lab.root, LONG).await;
    let all = lab
        .all("three at work", |all| {
            workers(all).iter().filter(|w| w.queued).count() == 1
        })
        .await;
    let mut parts = states(&all, "o1");
    parts.sort_by_key(|state| *state == JobState::Wait);
    let run = JobState::Run;
    assert_eq!(parts, [run, run, run, JobState::Wait]);
    let why: Vec<String> = waits_of(&all, "o1").into_iter().flatten().collect();
    assert!(why.len() == 1 && why[0].starts_with("chờ chỗ"), "{why:?}");
    lab.end().await;
}

/// A plan with work without an end for so many workers.
fn planning_for(count: usize) -> String {
    let parts: Vec<Value> = (1..=count)
        .map(|n| {
            let to = format!("T{n}");
            json!({ "id": to, "title": to, "after": [], "to": to, "done": "xong việc",
                "check": "không", "task": "CHILD ngủ" })
        })
        .collect();
    format!("ECHO ```plan\n{}\n```", json!(parts))
}

/// TC-REUSE-01: fifteen workers with work are not in the way of one more.
#[tokio::test(flavor = "multi_thread")]
async fn no_number_of_workers_keeps_a_new_one_out() {
    let lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    lab.tell("o1", planning_for(15)).await;
    lab.press("o1").await;
    lab.add_worker("o1", "Nữa").await;
    let all = lab.service.orchestras();
    assert_eq!(workers(&all).len(), 16);
    assert!(!states(&all, "o1").contains(&JobState::Failed));
    lab.end().await;
}

/// TC-REUSE-01: a part an older app refused for want of a worker goes on.
#[tokio::test(flavor = "multi_thread")]
async fn a_part_refused_by_the_old_limit_goes_on() {
    let mut lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    lab.service.shutdown().await;
    let file = lab.root.join("home").join("orchestra.json");
    let mut saved: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let project = saved["orchestras"].as_array_mut().unwrap();
    let project = project.iter_mut().find(|one| one["id"] == "o1").unwrap();
    project["jobs"] = json!([{ "id": "j90", "title": "Thêm", "after": [], "state": "failed",
        "tail": [], "error": "Dự án đã đủ 12 thợ đang có việc" }]);
    project["terms"] = json!({ "j90": { "task": "ECHO một", "refused": { "to": "Thêm",
        "jobId": "j90", "title": "Thêm", "after": [], "files": [], "heavy": false,
        "home": false, "task": "ECHO một" } } });
    std::fs::write(&file, saved.to_string()).unwrap();
    lab.service = started_again(&lab.root, LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    lab.run(Command::ContinueJob {
        id: "o1".to_owned(),
        job_id: "j90".to_owned(),
        home: None,
    })
    .await
    .unwrap();
    lab.all("its report", |all| reported(all, "o1", "một"))
        .await;
    lab.end().await;
}

/// How many workers have a program.
fn started_workers(all: &[Orchestra]) -> usize {
    let workers = workers(all);
    workers.iter().filter(|w| !words(w).is_empty()).count()
}

/// TC-REUSE-01: 0 is no limit; then two starts are never close together.
#[tokio::test(flavor = "multi_thread")]
async fn without_a_limit_workers_do_not_start_all_at_once() {
    let lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    committed(std::path::Path::new(&lab.project()));
    lab.service.set_conductor_limit(0);
    lab.tell("o1", planning_for(3)).await;
    lab.press("o1").await;
    lab.all("the first at work", |all| started_workers(all) == 1)
        .await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let all = lab.service.orchestras();
    assert_eq!(started_workers(&all), 1);
    let why: Vec<String> = waits_of(&all, "o1").into_iter().flatten().collect();
    assert!(why.len() == 2 && why[0].starts_with("chờ chỗ"), "{why:?}");
    // With a limit of the user's own all of them get their place now.
    lab.service.set_conductor_limit(3);
    lab.all("all at work", |all| started_workers(all) == 3)
        .await;
    lab.end().await;
}

/// TC-REUSE-01: short of memory no second worker starts.
#[tokio::test(flavor = "multi_thread")]
async fn short_of_memory_workers_wait() {
    static SHORT: AtomicBool = AtomicBool::new(true);
    let lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    committed(std::path::Path::new(&lab.project()));
    let free = || u64::from(!SHORT.load(Ordering::Relaxed)) * 2;
    lab.service.set_memory_floor(1, free);
    lab.tell("o1", planning_for(2)).await;
    lab.press("o1").await;
    lab.all("the first at work", |all| started_workers(all) == 1)
        .await;
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(started_workers(&lab.service.orchestras()), 1);
    SHORT.store(false, Ordering::Relaxed);
    lab.all("both at work", |all| started_workers(all) == 2)
        .await;
    lab.end().await;
}

/// TC-REUSE-07: the title of a part at work once more: its worker does not begin before the project
/// has picked one, and what followed the dropped one goes on after the other.
#[tokio::test(flavor = "multi_thread")]
async fn a_part_given_twice_does_not_run_beside_the_first() {
    let lab = Lab::new(LONG).await;
    lab.service.keep_head(lab.root.join("tổng")).await.unwrap();
    lab.tell("o1", planning("Web", "ASK git push")).await;
    lab.press("o1").await;
    let asks = |all: &[Orchestra]| workers(all).iter().any(|w| w.ask.is_some());
    lab.all("the first at work", asks).await;
    let twice = planning_two(("App", "ECHO lần hai"), ("App", "ECHO tiếp"), &["1"]);
    lab.tell("o1", twice.replace("Một", "Phần ASK git push"))
        .await;
    lab.press("o1").await;
    let jobs = |all: &[Orchestra]| all.iter().find(|o| o.id == "o1").unwrap().jobs.clone();
    let all = lab
        .all("why it waits", |all| {
            let why = format!("trùng với phần {} đang mở", jobs(all)[0].id);
            jobs(all).len() == 3 && jobs(all)[1].waits == Some(why)
        })
        .await;
    let app = workers(&all).into_iter().find(|w| w.name == "App");
    assert!(app.unwrap().chat.is_empty(), "nothing was given");
    // The first one is dropped: the second one starts, and what followed it goes on.
    let first = jobs(&all)[0].id.clone();
    lab.service.drop_own("o1", &first).unwrap();
    lab.all("what followed", |all| reported(all, "o1", "tiếp"))
        .await;
    lab.end().await;
}

/// TC-TWICE-03: the app pressed the plan at once: printed again, its other parts would be done twice.
#[tokio::test(flavor = "multi_thread")]
async fn a_plan_that_runs_already_is_not_asked_for_again() {
    let lab = one_place_taken().await;
    let by_itself = Defaults {
        ask_plan: false,
        ..Defaults::default()
    };
    lab.service.set_defaults(by_itself).await.unwrap();
    let plan = planning_two(("Bận", "ECHO một"), ("Khác", "ECHO hai"), &[]);
    let plan = plan.replace("Một", "Phần CHILD ngủ");
    lab.tell("o1", plan).await;
    let end = tokio::time::Instant::now() + Duration::from_secs(10);
    let note = loop {
        let all = lab.service.orchestras();
        assert!(tokio::time::Instant::now() < end, "{all:#?}");
        let notes = std::fs::read_to_string(lab.root.join("dự án").join("twice.log"));
        if let Ok(note) = notes {
            break note;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert!(
        note.contains("drop_work") && !note.contains("in lại kế hoạch không"),
        "{note}"
    );
    assert_eq!(states(&lab.service.orchestras(), "o1").len(), 3);
    lab.end().await;
}

/// TC-TALK-01: projects see each other and write to each other, and what one writes is no word of
/// the user.
#[tokio::test(flavor = "multi_thread")]
async fn a_project_sees_the_others_and_writes_to_one_by_its_name() {
    let lab = Lab::new(LONG).await;
    let other = lab.root.join("kho");
    std::fs::create_dir_all(&other).unwrap();
    lab.run(Command::Create {
        name: "Kho hàng".to_owned(),
        folder: other.to_string_lossy().into_owned(),
        engine: None,
        account: None,
        machine: None,
        model: None,
        mode: None,
    })
    .await
    .unwrap();
    let all = lab.service.orchestras();
    let second = all.iter().find(|o| o.name == "Kho hàng").unwrap();
    let id = second.id.clone();
    let seen = lab.service.work_of("o1");
    assert!(seen.contains("Kho hàng"), "{seen}");
    assert!(!seen.contains("Cáo"), "not itself: {seen}");

    let post = |to: &str, text: &str| lab.service.post("o1", "nhạc trưởng", to, text);
    assert!(post("Không có", "chào").is_err());
    assert!(post("Cáo", "chào").is_err(), "not to itself");
    let child = lab.service.post("o1", "Một con", "Kho hàng", "chào");
    assert!(child.is_err(), "only the project itself speaks for it");
    post("kho hàng", "Nhường máy giúp mình").unwrap();
    let all = lab
        .all("the message in the other project", |all| {
            let one = all.iter().find(|o| o.id == id).unwrap();
            one.chat.iter().any(|item| {
                matches!(&item.body, ChatBody::User { text }
                    if text.contains("Nhường máy giúp mình") && text.contains("Cáo"))
            })
        })
        .await;
    let sender = all.iter().find(|o| o.id == "o1").unwrap();
    assert_eq!(sender.talk.len(), 1);
    assert!(sender.talk[0].delivered);
    // It cannot go on for ever: each message is a turn of the other.
    post("Kho hàng", "hai").unwrap();
    post("Kho hàng", "ba").unwrap();
    assert!(post("Kho hàng", "bốn").is_err());
    lab.end().await;
}
