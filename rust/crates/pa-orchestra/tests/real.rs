//! One real Claude Code (haiku) through the whole life of a session. Costs money, so it only runs
//! when asked: `cargo test -p pa-orchestra --test real -- --ignored --nocapture`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use pa_orchestra::service::{Config, Service};
use pa_orchestra::wire::{ChatBody, Command, Orchestra, OrchestraState};

const IDLE: Duration = Duration::from_secs(5);
const PATIENCE: Duration = Duration::from_secs(180);
const FACT: &str = "CU-XANH-42";

async fn start(root: &Path) -> Arc<Service> {
    let config = Config {
        file: root.join("home").join("orchestra.json"),
        claude: "claude".into(),
        extra_args: Vec::new(),
        idle: IDLE,
        omp: None,
        sessions: None,
    };
    Service::start(config).await.unwrap()
}

async fn until(service: &Service, what: &str, done: impl Fn(&Orchestra) -> bool) -> Orchestra {
    let mut changes = service.changes();
    let end = tokio::time::Instant::now() + PATIENCE;
    loop {
        let one = service.orchestra("o1").unwrap();
        if done(&one) {
            return one;
        }
        let next = tokio::time::timeout_at(end, changes.changed()).await;
        assert!(next.is_ok(), "{what}: {one:#?}");
    }
}

fn words(o: &Orchestra) -> Vec<&str> {
    let chat = o.chat.iter();
    chat.filter_map(|item| match &item.body {
        ChatBody::Text { text } => Some(text.as_str()),
        ChatBody::Error { text } => Some(text.as_str()),
        ChatBody::User { .. } | ChatBody::Job { .. } => None,
    })
    .collect()
}

/// Says `text` and waits for the turn to end; the last thing answered.
async fn ask(service: &Arc<Service>, text: &str) -> String {
    let before = words(&service.orchestra("o1").unwrap()).len();
    let command = Command::Send {
        id: "o1".to_owned(),
        text: text.to_owned(),
        job_id: None,
    };
    service.run(command).await.unwrap();
    let one = until(service, text, |o| {
        words(o).len() > before && o.state == OrchestraState::Idle
    })
    .await;
    let answer = (*words(&one).last().unwrap()).to_owned();
    println!("> {text}\n< {answer}\n  context: {:?}", one.context);
    answer
}

async fn tidy(service: &Arc<Service>, keep: bool) {
    let id = "o1".to_owned();
    service.run(Command::Tidy { id, keep }).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "runs the real claude"]
async fn a_fact_is_kept_over_off_compact_and_a_new_session() {
    let id = pa_os::system::random_uuid().unwrap();
    let root = std::env::temp_dir().join(format!("pa-orchestra-real-{id}"));
    let project = root.join("du-an");
    std::fs::create_dir_all(&project).unwrap();
    let service = start(&root).await;
    let create = Command::Create {
        name: "Backend".to_owned(),
        folder: project.to_string_lossy().into_owned(),
        engine: None,
        account: None,
        machine: None,
        model: Some("haiku".to_owned()),
        mode: None,
    };
    service.run(create).await.unwrap();
    let question = "Mã bí danh của dự án là gì? Trả lời đúng mã, không dùng công cụ.";

    let told = format!(
        "Đã quyết hôm nay: mã bí danh của dự án là {FACT} (chỉ là tên gọi). Trả lời đúng chữ ok, \
         không dùng công cụ."
    );
    ask(&service, &told).await;
    until(&service, "off", |o| o.asleep).await;
    println!("-- off, then the app is closed and opened");
    service.shutdown().await;
    let service = start(&root).await;
    assert!(
        ask(&service, question).await.contains(FACT),
        "after off and on"
    );

    println!("-- compact");
    let before = words(&service.orchestra("o1").unwrap()).len();
    tidy(&service, true).await;
    let one = until(&service, "compacted", |o| o.state == OrchestraState::Idle).await;
    println!(
        "  said {} new, context {:?}",
        words(&one).len() - before,
        one.context
    );
    assert!(
        ask(&service, question).await.contains(FACT),
        "after compact"
    );

    println!("-- notes, then a new session");
    tidy(&service, false).await;
    until(&service, "notes saved", |o| {
        words(o)
            .iter()
            .any(|line| line.contains("Đã ghi sổ") || line.contains("giữ phiên"))
    })
    .await;
    let notes = std::fs::read_to_string(service.notebook("o1")).expect("a notebook");
    println!("--- notebook\n{notes}\n---");
    assert!(notes.contains(FACT), "{notes}");
    until(&service, "gone", |o| {
        o.context.is_none() && o.state == OrchestraState::Idle
    })
    .await;
    assert!(
        ask(&service, question).await.contains(FACT),
        "in a new session"
    );
    service.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}
