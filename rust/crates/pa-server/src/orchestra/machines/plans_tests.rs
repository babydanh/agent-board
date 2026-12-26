//! One conductor with a part here and two elsewhere: their messages, their end, what stays open.

use std::sync::Arc;

use pa_orchestra::service::{Config, Service};
use serde_json::{Value, json};

use super::super::cloud::mark;
use super::super::parts::{Part, Parts, Stage};
use super::super::parts_tests::Fake;
use super::super::ready::Probes;
use super::super::tests::{git, held, project};
use super::Routes;
use crate::orchestra::feature::Context;
use pa_orchestra::contract::route::Ask;

/// A conductor saved with a part here and one on each of two machines.
fn saved(folder: &str) -> Value {
    let job = |id: &str, title: &str, machine: Option<&str>| {
        let mut job = json!({ "id": id, "title": title, "after": [], "state": "run", "tail": [] });
        if let Some(machine) = machine {
            job["machine"] = json!(machine);
        }
        job
    };
    let jobs = [
        job("j1", "Giao diện", None),
        job("j2", "API", Some("danh3")),
        job("j3", "Tài liệu", Some("danh4")),
    ];
    json!({ "next": 2, "orchestras": [{ "id": "o1", "name": "Cáo", "folder": folder, "look": 0,
        "session": null, "next": 4, "jobs": jobs, "chat": [] }] })
}

fn config(file: std::path::PathBuf) -> Config {
    Config {
        file,
        claude: "no-such-program".into(),
        extra_args: Vec::new(),
        idle: std::time::Duration::from_mins(1),
        omp: None,
        sessions: None,
    }
}

fn routes_over(
    root: &std::path::Path,
    service: &Arc<Service>,
    fake: &Arc<Fake>,
    parts: Parts,
) -> Routes {
    let home = root.to_path_buf();
    Routes {
        context: Arc::new(Context {
            config: crate::orchestra::Config::new(home.clone(), home),
            service: Arc::clone(service),
        }),
        fleet: Box::new(Arc::clone(fake)),
        parts,
        ready: Probes::new(root.join("ready.json")),
        delivering: tokio::sync::Mutex::default(),
        switches: root.join("route.json"),
        pace: std::sync::Mutex::default(),
        added: tokio::sync::Notify::new(),
        follower: std::sync::Mutex::default(),
    }
}

fn ask(id: &str) -> Ask {
    serde_json::from_value(json!({ "id": id })).unwrap()
}

#[tokio::test]
async fn one_conductor_works_here_and_on_two_machines_and_leaves_no_session_open() {
    let (root, origin, orchestra) = project();
    let file = root.join("orchestra.json");
    std::fs::write(&file, saved(&orchestra.folder).to_string()).unwrap();
    let service = Service::start(config(file)).await.unwrap();
    let fake = Arc::new(Fake::default());
    *held(&fake.machines) = vec![("danh3", Some(Vec::new())), ("danh4", Some(Vec::new()))];
    let part = |job: &str, machine: &str| sent(&orchestra.folder, job, machine);
    switch_on(&root, &["danh3", "danh4"]);
    let parts = Parts::new(root.join("remote.json"));
    parts.add(vec![part("j2", "danh3"), part("j3", "danh4")]);
    let routes = routes_over(&root, &service, &fake, parts);
    routes.follow().await;
    assert_eq!(
        git(&origin, &["for-each-ref", "--format=%(refname:short)"]),
        "main\norch/j2\norch/j3"
    );

    // Elsewhere to here, and here to elsewhere, each once.
    let said = json!({ "type": "assistant", "message": { "content":
        [{ "type": "text", "text": "TIN NHẮN cho Giao diện: xong rồi" }] } });
    *held(&fake.text) = format!("{said}\n");
    service.post("o1", "Giao diện", "API", "cổng 3000").unwrap();
    routes.follow().await;
    routes.follow().await;
    let letters = service.take_mail("o1", "Giao diện").unwrap();
    assert!(letters.contains("Tin từ \"API\"") && letters.contains("Tin từ \"Tài liệu\""));
    let typed: Vec<Value> = held(&fake.calls)
        .iter()
        .filter(|(name, _)| *name == "typeTask")
        .map(|(_, args)| args.clone())
        .collect();
    assert_eq!(typed.len(), 1);
    assert_eq!(typed[0][0], "danh3");
    assert!(typed[0][2].as_str().unwrap().contains("cổng 3000"));

    // Both are done: their sessions are closed, and nothing is followed any more.
    *held(&fake.finished) = true;
    routes.follow().await;
    routes.follow().await;
    assert_eq!(fake.count("stopTask"), 2);
    assert!(
        held(&fake.machines)
            .iter()
            .all(|(_, open)| open.as_ref().is_some_and(Vec::is_empty))
    );
    assert!(!routes.parts.busy());
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// A part of the press, not started yet.
fn sent(folder: &str, job: &str, machine: &str) -> Part {
    let work = std::path::PathBuf::from(folder);
    let origin = git(&work, &["remote", "get-url", "--push", "origin"]);
    Part {
        orchestra: "o1".to_owned(),
        job_ids: vec![job.to_owned()],
        machine: machine.to_owned(),
        head: git(&work, &["rev-parse", "HEAD"]),
        dir: work,
        repo: "sporto".to_owned(),
        origin: mark(&origin),
        branch: format!("orch/{job}"),
        slug: format!("orch-o1-{job}"),
        engine: "claude".to_owned(),
        model: None,
        text: "Làm".to_owned(),
        steps: Vec::new(),
        left_out: Vec::new(),
        stage: Stage::Waiting,
        listed: vec![
            format!("orch/{job}"),
            format!("cloud/{machine}-orch-o1-{job}"),
        ],
        since: 0.0,
        offset: 0,
        reachable: false,
        silent: false,
        left_behind: Vec::new(),
        tidy: None,
    }
}

/// A conductor whose plan of one part waits for the press.
fn planned(folder: &str) -> Value {
    let mut saved = saved(folder);
    let part = json!({ "jobId": "j4", "title": "Sổ", "after": [], "files": [], "heavy": false, "home": false });
    let job = json!({ "id": "j4", "title": "Sổ", "after": [], "state": "wait", "tail": [] });
    saved["orchestras"][0]["jobs"] = json!([job]);
    saved["orchestras"][0]["plan"] = json!({ "planId": "p1", "parts": [part] });
    saved
}

#[tokio::test]
async fn the_plan_takes_only_a_ready_machine_and_says_what_the_others_lack() {
    let (root, _origin, orchestra) = project();
    let file = root.join("orchestra.json");
    std::fs::write(&file, planned(&orchestra.folder).to_string()).unwrap();
    let service = Service::start(config(file)).await.unwrap();
    let fake = Arc::new(Fake::default());
    *held(&fake.machines) = vec![("danh3", Some(Vec::new())), ("danh4", Some(Vec::new()))];
    held(&fake.lacks).insert("danh3".to_owned(), Ok("repo".to_owned()));
    switch_on(&root, &["danh3", "danh4"]);
    let parts = Parts::new(root.join("remote.json"));
    let routes = routes_over(&root, &service, &fake, parts);
    let preview = routes.preview(ask("o1")).await.unwrap();
    assert_eq!(preview.groups[0].machine.as_deref(), Some("danh4"));
    assert_eq!(preview.groups[0].reason, "Ưu tiên cloud");
    let repo = preview.lacking["danh3"].clone();
    assert!(repo.starts_with("chưa có kho "), "{repo}");
    assert_eq!(preview.lacking.len(), 1);
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn only_a_switched_on_machine_is_picked_and_a_full_or_sleeping_one_is_told_apart() {
    let (root, _origin, orchestra) = project();
    let file = root.join("orchestra.json");
    std::fs::write(&file, planned(&orchestra.folder).to_string()).unwrap();
    let service = Service::start(config(file)).await.unwrap();
    let fake = Arc::new(Fake::default());
    let busy = ["a", "b", "c"].map(str::to_owned).to_vec();
    // chatbot was never switched on; danh3 holds three sessions of its own; danh4 sleeps.
    *held(&fake.machines) = vec![
        ("chatbot", Some(Vec::new())),
        ("danh3", Some(busy)),
        ("danh4", None),
    ];
    switch_on(&root, &["danh3", "danh4"]);
    let parts = Parts::new(root.join("remote.json"));
    let routes = routes_over(&root, &service, &fake, parts);
    let preview = routes.preview(ask("o1")).await.unwrap();
    assert_eq!(preview.groups[0].machine.as_deref(), Some("danh4"));
    assert_eq!(preview.asleep, ["danh4"]);
    assert_eq!(preview.machines, ["danh3", "danh4"]);
    assert_eq!(fake.count("readyTask"), 1, "danh3 alone is awake and on");
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

fn switch_on(root: &std::path::Path, machines: &[&str]) {
    let slots: Vec<Value> = machines
        .iter()
        .map(|name| json!({ "machine": name, "on": true, "limit": 2 }))
        .collect();
    let saved = json!({ "machines": slots, "mode": "" });
    std::fs::write(root.join("route.json"), saved.to_string()).unwrap();
}

/// A part sent elsewhere, then the app closed: the next start hears of its end with no page open.
#[tokio::test]
async fn after_a_restart_the_server_follows_its_parts_with_no_page_open() {
    use crate::orchestra::feature::Feature as _;

    let (root, _origin, orchestra) = project();
    let file = root.join("orchestra.json");
    std::fs::write(&file, saved(&orchestra.folder).to_string()).unwrap();
    let service = Service::start(config(file)).await.unwrap();
    let fake = Arc::new(Fake::default());
    *held(&fake.machines) = vec![("danh3", Some(Vec::new()))];
    switch_on(&root, &["danh3"]);
    let parts = Parts::new(root.join("remote.json"));
    parts.add(vec![sent(&orchestra.folder, "j2", "danh3")]);
    routes_over(&root, &service, &fake, parts).follow().await;
    assert_eq!(fake.count("createTask"), 1);

    *held(&fake.finished) = true;
    let parts = Parts::new(root.join("remote.json"));
    let routes = Arc::new(routes_over(&root, &service, &fake, parts));
    Arc::clone(&routes).resume();
    let done = async {
        while state_of(&service, "j2") != "done" {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(10), done)
        .await
        .expect("nobody looked at the part");
    // Nothing is left to follow: news of the conductors starts no program.
    let looks = fake.count("readRunningTmux");
    service.post("o1", "Giao diện", "API", "cổng 3000").unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(fake.count("readRunningTmux"), looks);
    Arc::clone(&routes).shutdown().await;
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

fn state_of(service: &Service, job: &str) -> String {
    let orchestra = service.orchestra("o1").unwrap();
    let job = orchestra.jobs.iter().find(|one| one.id == job).unwrap();
    serde_json::to_value(job.state)
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn a_failed_look_is_logged_short_and_by_name() {
    let error = format!("{}\nsecond line", "x".repeat(300));
    let line = super::failure("readTask", &json!(["danh3", "orch-o1-p1-1", 0]), &error);
    assert_eq!(
        line,
        format!("[Orchestra] readTask danh3 failed: {}", "x".repeat(120))
    );
    assert_eq!(
        super::failure("readRunningTmux", &json!([]), "Không gọi được"),
        "[Orchestra] readRunningTmux - failed: Không gọi được"
    );
}
