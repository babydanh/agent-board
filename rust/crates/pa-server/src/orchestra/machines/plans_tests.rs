//! One conductor with a part here and two elsewhere: their messages, their end, what stays open.

use std::sync::Arc;

use pa_orchestra::service::{Config, Service};
use serde_json::{Value, json};

use super::super::cloud::mark;
use super::super::parts::{Part, Parts, Stage};
use super::super::parts_tests::Fake;
use super::super::tests::{git, held, project};
use super::Routes;
use crate::orchestra::feature::Context;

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

#[tokio::test]
async fn one_conductor_works_here_and_on_two_machines_and_leaves_no_session_open() {
    let (root, origin, orchestra) = project();
    let work = std::path::PathBuf::from(&orchestra.folder);
    let file = root.join("orchestra.json");
    std::fs::write(&file, saved(&orchestra.folder).to_string()).unwrap();
    let service = Service::start(Config {
        file,
        claude: "no-such-program".into(),
        extra_args: Vec::new(),
        idle: std::time::Duration::from_mins(1),
        omp: None,
        sessions: None,
    })
    .await
    .unwrap();
    let fake = Arc::new(Fake::default());
    *held(&fake.machines) = vec![("danh3", Some(Vec::new())), ("danh4", Some(Vec::new()))];
    let head = git(&work, &["rev-parse", "HEAD"]);
    let origin_mark = mark(&git(&work, &["remote", "get-url", "--push", "origin"]));
    let part = |job: &str, machine: &str| Part {
        orchestra: "o1".to_owned(),
        job_ids: vec![job.to_owned()],
        machine: machine.to_owned(),
        dir: work.clone(),
        repo: "sporto".to_owned(),
        head: head.clone(),
        origin: origin_mark.clone(),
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
    };
    let parts = Parts::new(root.join("remote.json"));
    parts.add(vec![part("j2", "danh3"), part("j3", "danh4")]);
    let routes = Routes {
        context: Arc::new(Context {
            config: crate::orchestra::Config::new(root.clone(), root.clone()),
            service: Arc::clone(&service),
        }),
        fleet: Box::new(Arc::clone(&fake)),
        parts,
        delivering: tokio::sync::Mutex::default(),
        switches: root.join("route.json"),
        pace: std::sync::Mutex::default(),
    };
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
