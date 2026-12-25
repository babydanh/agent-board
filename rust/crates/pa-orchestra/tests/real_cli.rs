//! The service with the real Claude Code command line against the mock API of
//! `openspec/changes/orchestra-app/tools/mock_api.py`. Ignored: it needs that mock running and
//! `ANTHROPIC_BASE_URL` (this machine), a dummy `ANTHROPIC_API_KEY`, and `CLAUDE_CONFIG_DIR` set to an
//! empty folder; it refuses to run otherwise, so it never reaches the real API or a login.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::time::Duration;

use pa_orchestra::service::{Config, OmpProgram, Service, View};
use pa_orchestra::wire::{
    ChatBody, Command, JobState, LogLine, Orchestra, OrchestraState, ServerMessage,
};
use serde_json::{Value, json};
use tokio::time::Instant;

/// The mock's instruction: the steps the model takes.
fn script(steps: &Value) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = "SCRIPT:".to_owned();
    for chunk in steps.to_string().as_bytes().chunks(3) {
        let bits = (0..3).fold(0, |bits, at| {
            bits << 8 | usize::from(*chunk.get(at).unwrap_or(&0))
        });
        for at in 0..4 {
            let letter = char::from(LETTERS[bits >> (18 - 6 * at) & 63]);
            text.push(if at <= chunk.len() { letter } else { '=' });
        }
    }
    text
}

async fn until(
    service: &Service,
    view: &mut View,
    log: &mut Vec<LogLine>,
    done: impl Fn(&Orchestra) -> bool,
) -> Orchestra {
    let mut changes = service.changes();
    let end = Instant::now() + Duration::from_mins(1);
    let mut last = None;
    loop {
        for message in view.poll() {
            match message {
                ServerMessage::Update { orchestra } => last = Some(orchestra),
                ServerMessage::Log { lines, .. } => log.extend(lines),
                _ => {}
            }
        }
        if let Some(found) = last.as_ref().filter(|o| done(o)) {
            return found.clone();
        }
        let next = tokio::time::timeout_at(end, changes.changed()).await;
        assert!(next.is_ok(), "{last:#?}");
    }
}

/// Subagents start without a plan and a press.
async fn unasked(service: &std::sync::Arc<Service>) {
    let defaults = pa_orchestra::contract::defaults::Defaults {
        ask_plan: false,
        ..Default::default()
    };
    service.set_defaults(defaults).await.unwrap();
}

fn send(text: String) -> Command {
    Command::Send {
        id: "o1".to_owned(),
        text,
        job_id: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the claude command line and the mock API"]
async fn a_subagents_push_asks_and_the_conversation_resumes_after_idle() {
    let local = std::env::var("ANTHROPIC_BASE_URL").unwrap_or_default();
    assert!(
        local.starts_with("http://127.0.0.1:"),
        "only against the mock"
    );
    assert!(
        std::env::var_os("CLAUDE_CONFIG_DIR").is_some(),
        "only with a config of its own"
    );
    let id = pa_os::system::random_uuid().unwrap();
    let root = std::env::temp_dir().join(format!("pa-orchestra-real-{id}"));
    std::fs::create_dir_all(root.join("project")).unwrap();
    let sources = ["--setting-sources", "project"].map(str::to_owned);
    let service = Service::start(Config {
        file: root.join("orchestra.json"),
        claude: "claude".into(),
        extra_args: sources.to_vec(),
        idle: Duration::from_secs(2),
        omp: None,
        sessions: None,
    });
    let service = service.await.unwrap();
    unasked(&service).await;
    let (mut view, mut log) = (service.view(), Vec::new());
    let folder = root.join("project").to_string_lossy().into_owned();
    let create = json!({ "type": "create", "name": "Cáo", "folder": folder });
    let create: Command = serde_json::from_value(create).unwrap();
    service.run(create).await.unwrap();

    let bash = |command: &str| json!([["Bash", { "command": command, "description": "d" }]]);
    let inner = json!([
        bash("echo x > made.txt"),
        bash("git add . && git push"),
        bash("git -C . push"),
        ["ok"]
    ]);
    let agent = json!({ "description": "Đưa lên", "prompt": script(&inner), "subagent_type": "general-purpose" });
    service
        .run(send(script(&json!([[["Agent", agent]], ["Xong."]]))))
        .await
        .unwrap();
    let mut asked = Vec::new();
    for _ in 0..2 {
        let known = asked.len();
        let seen = asked
            .iter()
            .map(|(id, _): &(String, String)| id.clone())
            .collect::<Vec<_>>();
        let asking = until(&service, &mut view, &mut log, |o| {
            o.jobs
                .iter()
                .filter_map(|job| job.ask.as_ref())
                .any(|ask| !seen.contains(&ask.id))
        })
        .await;
        let ask = asking.jobs[0].ask.clone().unwrap();
        assert_eq!(asking.jobs[0].state, JobState::Ask);
        if known == 0 {
            view.open("o1", &asking.jobs[0].id).unwrap();
        }
        asked.push((ask.id.clone(), ask.detail.clone().unwrap_or_default()));
        let deny = Command::Answer {
            id: "o1".to_owned(),
            ask_id: ask.id,
            values: vec!["deny".to_owned()],
        };
        service.run(deny).await.unwrap();
    }
    assert!(asked[0].1.contains("git add . && git push"), "{asked:?}");
    assert!(asked[1].1.contains("git -C . push"), "{asked:?}");
    assert!(
        root.join("project").join("made.txt").is_file(),
        "a plain command does not ask"
    );
    let done = until(&service, &mut view, &mut log, |o| {
        o.state == OrchestraState::Idle
    })
    .await;
    assert_eq!(
        (done.jobs[0].state, done.jobs[0].title.as_str()),
        (JobState::Done, "Đưa lên")
    );
    assert!(
        log.iter().any(|line| line.text.contains("made.txt")),
        "{log:?}"
    );

    // Past the idle time the process is gone; the next message continues the conversation.
    tokio::time::sleep(Duration::from_secs(5)).await;
    service
        .run(send(script(&json!([["Vẫn nhớ."]]))))
        .await
        .unwrap();
    let said = |o: &Orchestra| {
        let last = o.chat.last().map(|item| &item.body);
        o.state == OrchestraState::Idle
            && matches!(last, Some(ChatBody::Text { text }) if text == "Vẫn nhớ.")
    };
    until(&service, &mut view, &mut log, said).await;
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the claude command line and the mock API"]
async fn a_job_in_a_worktree_is_merged_back_after_the_user_allows() {
    assert!(
        std::env::var("ANTHROPIC_BASE_URL")
            .unwrap_or_default()
            .starts_with("http://127.0.0.1:")
            && std::env::var_os("CLAUDE_CONFIG_DIR").is_some(),
        "only against the mock, with a config of its own"
    );
    let id = pa_os::system::random_uuid().unwrap();
    let root = std::env::temp_dir().join(format!("pa-orchestra-tree-{id}"));
    let project = root.join("project");
    std::fs::create_dir_all(&project).unwrap();
    for args in [
        vec!["init", "-q", "-b", "feat"],
        vec!["config", "user.name", "t"],
        vec!["config", "user.email", "t@t"],
        vec!["commit", "-q", "--allow-empty", "-m", "start"],
    ] {
        let git = std::process::Command::new("git")
            .arg("-C")
            .arg(&project)
            .args(args)
            .status();
        assert!(git.unwrap().success());
    }
    let sources = ["--setting-sources", "project"].map(str::to_owned);
    let service = Service::start(Config {
        file: root.join("orchestra.json"),
        claude: "claude".into(),
        extra_args: sources.to_vec(),
        idle: Duration::from_mins(1),
        omp: None,
        sessions: None,
    });
    let service = service.await.unwrap();
    unasked(&service).await;
    let (mut view, mut log) = (service.view(), Vec::new());
    let folder = project.to_string_lossy().into_owned();
    let create = json!({ "type": "create", "name": "Cáo", "folder": folder });
    service
        .run(serde_json::from_value(create).unwrap())
        .await
        .unwrap();

    let bash = |command: String| json!([["Bash", { "command": command, "description": "d" }]]);
    let inner = json!([
        bash("echo x > made.txt && git add made.txt && git commit -qm made".to_owned()),
        ["ok"]
    ]);
    let agent = json!({ "description": "Viết", "prompt": script(&inner), "subagent_type": "general-purpose", "isolation": "worktree" });
    service
        .run(send(script(&json!([[["Agent", agent]], ["Xong."]]))))
        .await
        .unwrap();
    let done = until(&service, &mut view, &mut log, |o| {
        o.state == OrchestraState::Idle && o.jobs.iter().any(|job| job.state == JobState::Done)
    })
    .await;
    let branch = done.jobs[0].branch.clone().unwrap();
    assert!(
        Path::new(done.jobs[0].folder.as_deref().unwrap())
            .join("made.txt")
            .is_file()
    );
    assert!(!project.join("made.txt").exists(), "not merged yet");

    let merge = format!("git -C \"{folder}\" merge --no-edit {branch}");
    service
        .run(send(script(&json!([bash(merge), ["Đã gộp."]]))))
        .await
        .unwrap();
    let asking = until(&service, &mut view, &mut log, |o| o.ask.is_some()).await;
    assert!(
        !project.join("made.txt").exists(),
        "nothing merged before the answer"
    );
    let allow = Command::Answer {
        id: "o1".to_owned(),
        ask_id: asking.ask.unwrap().id,
        values: vec!["allow".to_owned()],
    };
    service.run(allow).await.unwrap();
    until(&service, &mut view, &mut log, |o| {
        o.state == OrchestraState::Idle
            && matches!(o.chat.last().map(|item| &item.body), Some(ChatBody::Text { text }) if text == "Đã gộp.")
    })
    .await;
    assert!(project.join("made.txt").is_file(), "merged");
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the omp command line and the mock API"]
async fn an_omp_subagents_push_asks_and_the_answer_reaches_it() {
    let local = std::env::var("ANTHROPIC_BASE_URL").unwrap_or_default();
    let home = std::env::var("HOME").unwrap_or_default();
    assert!(
        local.starts_with("http://127.0.0.1:") && home.contains("omp-probe-home"),
        "only against the mock, with a home of its own"
    );
    let id = pa_os::system::random_uuid().unwrap();
    let root = std::env::temp_dir().join(format!("pa-orchestra-omp-{id}"));
    std::fs::create_dir_all(root.join("project")).unwrap();
    // On Windows `omp` is a script, which no program starts by its name: bun runs its entry then.
    let omp = match std::env::var("OMP_CLI_ENTRY") {
        Ok(entry) => OmpProgram {
            program: "bun".into(),
            args: vec![entry],
        },
        Err(_) => OmpProgram {
            program: "omp".into(),
            args: Vec::new(),
        },
    };
    let service = Service::start(Config {
        file: root.join("orchestra.json"),
        claude: "claude".into(),
        extra_args: Vec::new(),
        idle: Duration::from_mins(1),
        omp: Some(omp),
        sessions: None,
    });
    let service = service.await.unwrap();
    unasked(&service).await;
    let (mut view, mut log) = (service.view(), Vec::new());
    let folder = root.join("project").to_string_lossy().into_owned();
    let create = json!({ "type": "create", "name": "Cáo", "folder": folder, "engine": "omp" });
    service
        .run(serde_json::from_value(create).unwrap())
        .await
        .unwrap();

    let inner = json!([
        [["bash", { "command": "git push", "i": "push" }]],
        ["ok"]
    ]);
    let task = json!({ "agent": "task", "context": "c", "i": "x",
        "tasks": [{ "name": "Push", "task": script(&inner), "description": "Đưa lên" }] });
    service
        .run(send(script(&json!([
            [["task", task]],
            ["Chờ."],
            ["Xong."]
        ]))))
        .await
        .unwrap();
    let asking = until(&service, &mut view, &mut log, |o| {
        o.jobs.iter().any(|job| job.ask.is_some())
    })
    .await;
    let ask = asking.jobs[0].ask.clone().unwrap();
    assert!(ask.detail.unwrap_or_default().contains("git push"));
    // Longer than the 30 s omp gives an extension by default.
    tokio::time::sleep(Duration::from_secs(35)).await;
    let waiting = service.orchestra("o1").unwrap();
    assert!(waiting.jobs[0].ask.is_some(), "{waiting:#?}");
    assert_eq!(asking.jobs[0].title, "Đưa lên");
    let deny = Command::Answer {
        id: "o1".to_owned(),
        ask_id: ask.id,
        values: vec!["deny".to_owned()],
    };
    service.run(deny).await.unwrap();
    let done = until(&service, &mut view, &mut log, |o| {
        o.state == OrchestraState::Idle && o.jobs.iter().all(|job| job.state == JobState::Done)
    })
    .await;
    assert_eq!(done.jobs.len(), 1);
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// Two subagents that each wait in a command; one is stopped, the other ends as done.
async fn stop_one_of_two(service: &std::sync::Arc<Service>, view: &mut View, start: String) {
    let mut log = Vec::new();
    service.run(send(start)).await.unwrap();
    let both = until(service, view, &mut log, |o| {
        o.jobs.len() == 2 && o.jobs.iter().all(|job| !job.tail.is_empty())
    })
    .await;
    let stop = Command::StopJob {
        id: "o1".to_owned(),
        job_id: both.jobs[0].id.clone(),
    };
    service.run(stop).await.unwrap();
    let done = until(service, view, &mut log, |o| {
        o.state == OrchestraState::Idle && o.jobs.iter().all(|job| !job.state.is_active())
    })
    .await;
    let states: Vec<JobState> = done.jobs.iter().map(|job| job.state).collect();
    assert_eq!(states, [JobState::Stopped, JobState::Done], "{done:#?}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the claude command line and the mock API"]
async fn one_claude_subagent_is_stopped_and_the_other_goes_on() {
    assert!(
        std::env::var("ANTHROPIC_BASE_URL")
            .unwrap_or_default()
            .starts_with("http://127.0.0.1:")
            && std::env::var_os("CLAUDE_CONFIG_DIR").is_some(),
        "only against the mock, with a config of its own"
    );
    let id = pa_os::system::random_uuid().unwrap();
    let root = std::env::temp_dir().join(format!("pa-orchestra-stop-{id}"));
    std::fs::create_dir_all(root.join("project")).unwrap();
    let sources = ["--setting-sources", "project"].map(str::to_owned);
    let service = Service::start(Config {
        file: root.join("orchestra.json"),
        claude: "claude".into(),
        extra_args: sources.to_vec(),
        idle: Duration::from_mins(1),
        omp: None,
        sessions: None,
    });
    let service = service.await.unwrap();
    unasked(&service).await;
    let mut view = service.view();
    let folder = root.join("project").to_string_lossy().into_owned();
    let create = json!({ "type": "create", "name": "Cáo", "folder": folder });
    service
        .run(serde_json::from_value(create).unwrap())
        .await
        .unwrap();
    let inner = json!([
        [["Bash", { "command": "sleep 20", "description": "d" }]],
        ["ok"]
    ]);
    let agent = |name: &str| {
        json!(["Agent", { "description": name, "prompt": script(&inner),
            "subagent_type": "general-purpose", "run_in_background": true }])
    };
    let steps = json!([[agent("Một"), agent("Hai")], ["Chờ."], ["Xong."], ["Xong."]]);
    stop_one_of_two(&service, &mut view, script(&steps)).await;
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the omp command line and the mock API"]
async fn one_omp_subagent_is_stopped_and_the_other_goes_on() {
    let local = std::env::var("ANTHROPIC_BASE_URL").unwrap_or_default();
    let home = std::env::var("HOME").unwrap_or_default();
    assert!(
        local.starts_with("http://127.0.0.1:") && home.contains("omp-probe-home"),
        "only against the mock, with a home of its own"
    );
    let id = pa_os::system::random_uuid().unwrap();
    let root = std::env::temp_dir().join(format!("pa-orchestra-omp-stop-{id}"));
    std::fs::create_dir_all(root.join("project")).unwrap();
    let service = Service::start(Config {
        file: root.join("orchestra.json"),
        claude: "claude".into(),
        extra_args: Vec::new(),
        idle: Duration::from_mins(1),
        omp: Some(OmpProgram {
            program: "omp".into(),
            args: Vec::new(),
        }),
        sessions: None,
    });
    let service = service.await.unwrap();
    unasked(&service).await;
    let mut view = service.view();
    let folder = root.join("project").to_string_lossy().into_owned();
    let create = json!({ "type": "create", "name": "Cáo", "folder": folder, "engine": "omp" });
    service
        .run(serde_json::from_value(create).unwrap())
        .await
        .unwrap();
    let inner = json!([[["bash", { "command": "sleep 20", "i": "wait" }]], ["ok"]]);
    let task = |name: &str| json!({ "name": name, "task": script(&inner), "description": name });
    let call =
        json!({ "agent": "task", "context": "c", "i": "x", "tasks": [task("Mot"), task("Hai")] });
    let steps = json!([[["task", call]], ["Chờ."], ["Xong."], ["Xong."]]);
    stop_one_of_two(&service, &mut view, script(&steps)).await;
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "talks to the real API: run by hand, rarely, with PA_REAL_CLAUDE=1"]
async fn a_real_conductor_hands_a_one_line_job_to_a_subagent() {
    assert!(std::env::var("PA_REAL_CLAUDE").is_ok(), "only when asked");
    let id = pa_os::system::random_uuid().unwrap();
    let root = std::env::temp_dir().join(format!("pa-orchestra-lead-{id}"));
    let project = root.join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("greeting.txt"), "hello\n").unwrap();
    let args = ["--setting-sources", "project", "--model", "sonnet"].map(str::to_owned);
    let service = Service::start(Config {
        file: root.join("orchestra.json"),
        claude: "claude".into(),
        extra_args: args.to_vec(),
        idle: Duration::from_mins(5),
        omp: None,
        sessions: None,
    });
    let service = service.await.unwrap();
    unasked(&service).await;
    let mut view = service.view();
    let folder = project.to_string_lossy().into_owned();
    let create = json!({ "type": "create", "name": "Cáo", "folder": folder });
    service
        .run(serde_json::from_value(create).unwrap())
        .await
        .unwrap();
    service
        .run(send(
            "Đổi chữ trong greeting.txt từ hello thành xin chào.".to_owned(),
        ))
        .await
        .unwrap();
    let mut changes = service.changes();
    let end = Instant::now() + Duration::from_mins(5);
    let done = loop {
        let last = view
            .poll()
            .into_iter()
            .rev()
            .find_map(|message| match message {
                ServerMessage::Update { orchestra } => Some(orchestra),
                _ => None,
            });
        if let Some(found) = last.filter(|o| {
            o.state == OrchestraState::Idle && o.jobs.iter().any(|job| !job.state.is_active())
        }) {
            break found;
        }
        let now = service.orchestra("o1").unwrap();
        assert_ne!(
            now.state,
            OrchestraState::SignedOut,
            "claude is not signed in here"
        );
        let next = tokio::time::timeout_at(end, changes.changed()).await;
        assert!(next.is_ok(), "{now:#?}");
    };
    eprintln!("JOBS {:#?}", done.jobs);
    eprintln!("CHAT {:#?}", done.chat);
    assert!(done.jobs.iter().any(|job| job.state == JobState::Done));
    let text = std::fs::read_to_string(project.join("greeting.txt")).unwrap();
    assert!(text.contains("xin chào"), "{text}");
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}
