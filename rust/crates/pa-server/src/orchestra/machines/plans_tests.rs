//! One conductor with a part here and two elsewhere: their messages, their end, what stays open.

use std::sync::Arc;

use pa_orchestra::service::{Config, Service};
use serde_json::{Value, json};

use super::super::cloud::mark;
use super::super::parts::{Part, Parts, Stage, Tries, Wanted};
use super::super::parts_tests::Fake;
use super::super::tests::{git, held, project};
use super::Routes;
use crate::orchestra::feature::Context;
use pa_orchestra::contract::route::{Ask, Limits, Mode, Run};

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
pub(in crate::orchestra) fn sent(folder: &str, job: &str, machine: &str) -> Part {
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
        pushed: false,
        tries: Tries::default(),
        left_behind: Vec::new(),
        tidy: None,
        worker: None,
        session: None,
        resume: false,
        earlier: Vec::new(),
        queued: false,
        held: false,
        waits: Vec::new(),
        after_branches: Vec::new(),
        checks: Vec::new(),
        checking: Vec::new(),
        turn: None,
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

/// A workspace of two repositories, each with its own origin, and a plan with a part for each and
/// one that names no app of it.
fn workspace(root: &std::path::Path) -> (std::path::PathBuf, Value) {
    let space = root.join("space");
    let mut apps = Vec::new();
    for name in ["Backend", "Web"] {
        let (origin, work) = (root.join(format!("{name}.git")), space.join(name));
        std::fs::create_dir_all(&origin).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        git(&origin, &["init", "-q", "--bare"]);
        git(&work, &["init", "-q", "-b", "main"]);
        let url = origin.to_str().unwrap();
        git(&work, &["remote", "add", "origin", url]);
        git(&work, &["commit", "-qm", "start", "--allow-empty"]);
        git(&work, &["push", "-q", "origin", "main"]);
        git(&work, &["checkout", "-qb", "work"]);
        git(&work, &["commit", "-qm", name, "--allow-empty"]);
        apps.push(json!({ "name": name, "folder": work }));
    }
    let wanted = [("j1", "Web"), ("j2", "Backend"), ("j3", "Nơi khác")];
    let parts = wanted.map(|(id, app)| {
        json!({ "jobId": id, "title": id, "after": [], "files": [], "heavy": false,
            "home": false, "app": app })
    });
    let jobs = wanted
        .map(|(id, _)| json!({ "id": id, "title": id, "after": [], "state": "wait", "tail": [] }));
    let mut saved = saved(space.to_str().unwrap());
    saved["orchestras"][0]["apps"] = json!(apps);
    saved["orchestras"][0]["jobs"] = json!(jobs);
    saved["orchestras"][0]["plan"] = json!({ "planId": "p1", "parts": parts });
    (space, saved)
}

#[tokio::test]
async fn each_part_of_a_workspace_is_pushed_from_the_repository_of_its_app() {
    let (root, _origin, _orchestra) = project();
    let (_space, saved) = workspace(&root);
    let file = root.join("orchestra.json");
    std::fs::write(&file, saved.to_string()).unwrap();
    let service = Service::start(config(file)).await.unwrap();
    let fake = Arc::new(Fake::default());
    *held(&fake.machines) = vec![("danh3", Some(Vec::new()))];
    switch_on(&root, &["danh3"]);
    let parts = Parts::new(root.join("remote.json"));
    let routes = routes_over(&root, &service, &fake, parts);
    let preview = routes.preview(ask("o1")).await.unwrap();
    let placed: Vec<_> = preview
        .groups
        .iter()
        .map(|g| (g.job_ids.join(" "), g.machine.clone(), g.branch.is_some()))
        .collect();
    let there = |job: &str| (job.to_owned(), Some("danh3".to_owned()), true);
    // One branch for each repository; the part of no repository stays here.
    assert!(
        placed.contains(&there("j1")) && placed.contains(&there("j2")),
        "{placed:?}"
    );
    assert!(
        placed.contains(&("j3".to_owned(), None, false)),
        "{placed:?}"
    );
    assert_eq!(preview.commits, 2);
    let machines: serde_json::Map<String, Value> = preview
        .groups
        .iter()
        .flat_map(|g| {
            let machine = g.machine.clone().unwrap_or_default();
            g.job_ids
                .iter()
                .map(move |job| (job.clone(), json!(machine)))
        })
        .collect();
    let press = json!({ "id": "o1", "planId": "p1", "machines": machines, "seen": preview.seen });
    routes
        .run(serde_json::from_value(press).unwrap())
        .await
        .unwrap();
    routes.follow().await;
    for name in ["Web", "Backend"] {
        let origin = root.join(format!("{name}.git"));
        let heads = git(&origin, &["for-each-ref", "--format=%(refname:short)"]);
        assert!(
            heads.lines().any(|head| head.starts_with("orch/")),
            "{name}: {heads}"
        );
        let pushed = heads
            .lines()
            .find(|head| head.starts_with("orch/"))
            .unwrap();
        assert_eq!(git(&origin, &["log", "-1", "--format=%s", pushed]), name);
    }
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// Workers run on this computer; they are not sent elsewhere as a part is.
/// A project's worker is placed like any other part.
#[tokio::test]
async fn a_workers_first_work_goes_where_the_mode_says() {
    let cases = [
        (Some("cloud"), Some("danh3")),
        (Some("danh3"), Some("danh3")),
        (None, Some("danh3")),
        (Some("home"), None),
    ];
    for (mode, expected) in cases {
        let (root, _origin, orchestra) = project();
        let file = root.join("orchestra.json");
        let mut saved = planned(&orchestra.folder);
        saved["orchestras"][0]["plan"]["parts"][0]["to"] = json!("Backend");
        if let Some(mode) = mode {
            saved["orchestras"][0]["mode"] = json!(mode);
        }
        std::fs::write(&file, saved.to_string()).unwrap();
        let service = Service::start(config(file)).await.unwrap();
        service.keep_head(root.join("head")).await.unwrap();
        let fake = Arc::new(Fake::default());
        *held(&fake.machines) = vec![("danh3", Some(Vec::new()))];
        switch_on(&root, &["danh3"]);
        let parts = Parts::new(root.join("remote.json"));
        let routes = routes_over(&root, &service, &fake, parts);
        let preview = routes.preview(ask("o1")).await.unwrap();
        let group = &preview.groups[0];
        assert_eq!(
            group.machine.as_deref(),
            expected,
            "{mode:?} {}",
            group.reason
        );
        service.shutdown().await;
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// The head only directs: what it gives a project stays here.
#[tokio::test]
async fn a_part_the_head_gives_a_project_stays_on_this_computer() {
    let (root, _origin, orchestra) = project();
    let file = root.join("orchestra.json");
    let mut saved = planned(&orchestra.folder);
    let mut head = saved["orchestras"][0].clone();
    head["id"] = json!("h");
    head["name"] = json!("Tổng");
    head["lead"] = json!(true);
    head["mode"] = json!("cloud");
    head["plan"]["parts"][0]["to"] = json!("Cáo");
    saved["orchestras"][0] = json!({ "id": "o1", "name": "Cáo", "folder": orchestra.folder,
        "look": 0, "session": null, "next": 1, "jobs": [], "chat": [], "below": "h" });
    saved["orchestras"].as_array_mut().unwrap().push(head);
    std::fs::write(&file, saved.to_string()).unwrap();
    let service = Service::start(config(file)).await.unwrap();
    let fake = Arc::new(Fake::default());
    *held(&fake.machines) = vec![("danh3", Some(Vec::new()))];
    switch_on(&root, &["danh3"]);
    let routes = routes_over(&root, &service, &fake, Parts::new(root.join("remote.json")));
    let preview = routes.preview(ask("h")).await.unwrap();
    assert_eq!(
        preview.groups[0].machine, None,
        "{}",
        preview.groups[0].reason
    );
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// Its card says where it is, and no program of it is started here.
#[tokio::test]
async fn a_new_worker_on_a_machine_is_in_the_tree_and_not_started_here() {
    let (root, _origin, orchestra) = project();
    let service = worker_plan(&root, &orchestra.folder, "p1", "j4").await;
    let fake = Arc::new(Fake::default());
    *held(&fake.machines) = vec![("danh3", Some(Vec::new()))];
    switch_on(&root, &["danh3"]);
    let routes = routes_over(&root, &service, &fake, Parts::new(root.join("remote.json")));
    press_on(&routes, "p1", "j4", "danh3").await;
    let worker = service.orchestra(&worker_of(&service)).unwrap();
    assert_eq!(worker.machine.as_deref(), Some("danh3"));
    assert_eq!(worker.state, pa_orchestra::wire::OrchestraState::Running);
    // "no-such-program" is this computer's: starting it would have said so.
    assert_eq!(worker.error, None);
    finish_with_notes(&fake);
    routes.follow().await;
    let worker = service.orchestra(&worker_of(&service)).unwrap();
    assert_eq!(worker.machine, None);
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// New work for one that runs on a machine waits its turn and goes into the same session.
#[tokio::test]
async fn a_busy_worker_on_a_machine_is_never_started_twice() {
    let (root, _origin, orchestra) = project();
    let service = worker_plan(&root, &orchestra.folder, "p1", "j4").await;
    let fake = Arc::new(Fake::default());
    *held(&fake.machines) = vec![("danh3", Some(Vec::new())), ("danh4", Some(Vec::new()))];
    switch_on(&root, &["danh3", "danh4"]);
    let routes = routes_over(&root, &service, &fake, Parts::new(root.join("remote.json")));
    press_on(&routes, "p1", "j4", "danh3").await;
    let first = last_task(&fake);
    service.shutdown().await;
    drop((routes, service));

    let service = worker_plan(&root, &orchestra.folder, "p2", "j5").await;
    held(&fake.machines)[0].1 = Some(vec![first[2].as_str().unwrap().to_owned()]);
    let routes = routes_over(&root, &service, &fake, Parts::new(root.join("remote.json")));
    let preview = routes.preview(ask("o1")).await.unwrap();
    assert_eq!(preview.groups[0].machine.as_deref(), Some("danh3"));
    press_on(&routes, "p2", "j5", "danh3").await;
    assert_eq!(fake.count("createTask"), 1, "it waits its turn");
    finish_with_notes(&fake);
    routes.follow().await;
    held(&fake.machines)[0].1 = Some(Vec::new());
    routes.follow().await;
    assert_eq!(fake.count("createTask"), 2);
    let again = last_task(&fake);
    assert_eq!(again[2], first[2]);
    assert_eq!(again[6], json!({ "id": first[6]["id"], "resume": true }));
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// Two parts of one press for one worker: one session, the second after the first.
#[tokio::test]
async fn two_parts_of_one_press_for_a_worker_do_not_run_it_twice() {
    let (root, _origin, orchestra) = project();
    let file = root.join("orchestra.json");
    let mut saved = planned(&orchestra.folder);
    let job = |id: &str| json!({ "id": id, "title": id, "after": [], "state": "wait", "tail": [] });
    let part = |id: &str| {
        json!({ "jobId": id, "title": id, "to": "Backend", "after": [], "files": [],
            "heavy": false, "home": false, "task": "Làm sổ" })
    };
    saved["orchestras"][0]["jobs"] = json!([job("j4"), job("j5")]);
    saved["orchestras"][0]["plan"] = json!({ "planId": "p1", "parts": [part("j4"), part("j5")] });
    std::fs::write(&file, saved.to_string()).unwrap();
    let service = Service::start(config(file)).await.unwrap();
    service.keep_head(root.join("head")).await.unwrap();
    let fake = Arc::new(Fake::default());
    *held(&fake.machines) = vec![("danh3", Some(Vec::new())), ("danh4", Some(Vec::new()))];
    switch_on(&root, &["danh3", "danh4"]);
    let routes = routes_over(&root, &service, &fake, Parts::new(root.join("remote.json")));
    let preview = routes.preview(ask("o1")).await.unwrap();
    let run = serde_json::from_value(json!({ "id": "o1", "planId": "p1",
        "machines": { "j4": "danh3", "j5": "danh3" }, "seen": preview.seen }))
    .unwrap();
    routes.run(run).await.unwrap();
    routes.follow().await;
    assert_eq!(fake.count("createTask"), 1, "one at a time");
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// A press at the head covers the plan below, but not a push: that is listed and asked.
#[tokio::test]
async fn a_plan_from_above_goes_to_the_cloud_and_still_asks_before_a_push() {
    for (mode, on) in [("cloud", true), ("cloud", false)] {
        let (root, _origin, orchestra) = project();
        let file = root.join("orchestra.json");
        let mut saved = planned(&orchestra.folder);
        saved["orchestras"][0]["mode"] = json!(mode);
        saved["orchestras"][0]["plan"]["parts"][0]["to"] = json!("Backend");
        std::fs::write(&file, saved.to_string()).unwrap();
        let service = Service::start(config(file)).await.unwrap();
        asks_for_branches(&service).await;
        service.keep_head(root.join("head")).await.unwrap();
        let fake = Arc::new(Fake::default());
        *held(&fake.machines) = vec![("danh3", Some(Vec::new()))];
        switch_on(&root, if on { &["danh3"] } else { &[] });
        let routes = routes_over(&root, &service, &fake, Parts::new(root.join("remote.json")));
        routes.run_below("o1", None).await;
        let after = service.orchestra("o1").unwrap();
        if on {
            assert_eq!(after.plan, None, "covered by the press above");
            assert_eq!(after.jobs.iter().filter(|j| j.machine.is_some()).count(), 1);
            routes.follow().await;
            assert_eq!(fake.count("createTask"), 0, "nothing before the consent");
            let after = service.orchestra("o1").unwrap();
            assert!(after.jobs.iter().any(|j| j.consent.is_some()));
        } else {
            assert!(after.plan.is_some(), "it waits, never quietly at home");
        }
        service.shutdown().await;
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// Full rights include the push of a branch made for a part; without them it is asked for.
async fn asks_for_branches(service: &Service) {
    let chosen = pa_orchestra::contract::defaults::Defaults {
        full_rights: false,
        ..Default::default()
    };
    service.set_defaults(chosen).await.unwrap();
}

/// With the question off nothing waits for a hand: neither the plan, nor the push of its branch,
/// nor a plan no machine can take.
#[tokio::test]
async fn with_the_question_off_a_plan_goes_by_itself() {
    for (on, sent) in [(true, true), (false, true), (true, false)] {
        let (root, _origin, orchestra) = project();
        let file = root.join("orchestra.json");
        let mut saved = planned(&orchestra.folder);
        saved["orchestras"][0]["mode"] = json!("cloud");
        std::fs::write(&file, saved.to_string()).unwrap();
        let service = Service::start(config(file)).await.unwrap();
        let chosen = pa_orchestra::contract::defaults::Defaults {
            ask_plan: false,
            ..Default::default()
        };
        service.set_defaults(chosen).await.unwrap();
        let fake = Arc::new(Fake::default());
        *held(&fake.machines) = vec![("danh3", Some(Vec::new()))];
        switch_on(&root, if on { &["danh3"] } else { &[] });
        let routes = routes_over(&root, &service, &fake, Parts::new(root.join("remote.json")));
        // What no machine took in the end runs here, also with one switched on.
        let here = (!sent).then_some(pa_orchestra::contract::route::HOME);
        assert_eq!(routes.run_below("o1", here).await, None);
        routes.follow().await;
        let after = service.orchestra("o1").unwrap();
        assert_eq!(after.plan, None, "machine on: {on}");
        assert_eq!(fake.count("createTask"), usize::from(on && sent));
        assert!(after.jobs.iter().all(|j| j.consent.is_none()));
        service.shutdown().await;
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// What the app does not know about is left alone: a lost list of conductors must not close
/// sessions that work. Only the user's own removal does.
#[tokio::test]
async fn a_part_of_an_unknown_conductor_runs_on_and_one_of_a_removed_conductor_is_closed() {
    for removed in [false, true] {
        let (root, _origin, orchestra) = project();
        let file = root.join("orchestra.json");
        std::fs::write(&file, saved(&orchestra.folder).to_string()).unwrap();
        let service = Service::start(config(file)).await.unwrap();
        let fake = Arc::new(Fake::default());
        *held(&fake.machines) = vec![("danh3", Some(Vec::new()))];
        switch_on(&root, &["danh3"]);
        let parts = Parts::new(root.join("remote.json"));
        let mut part = sent(&orchestra.folder, "j2", "danh3");
        // As if the file of conductors had been lost: nothing is known of o9.
        if !removed {
            part.orchestra = "o9".to_owned();
        }
        part.stage = Stage::Running;
        parts.add(vec![part]);
        let routes = routes_over(&root, &service, &fake, parts);
        if removed {
            let command = pa_orchestra::wire::Command::Remove {
                id: "o1".to_owned(),
            };
            service.run(command).await.unwrap();
        }
        routes.follow().await;
        routes.follow().await;
        assert_eq!(fake.count("stopTask"), usize::from(removed));
        // A closed one is still recorded: what it left there is shown.
        let stage = if removed { Stage::Over } else { Stage::Running };
        let stages: Vec<Stage> = routes.parts.all().iter().map(|p| p.stage).collect();
        assert_eq!(stages, [stage]);
        service.shutdown().await;
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn a_damaged_list_of_parts_is_put_aside_and_said_never_written_over() {
    let id = pa_os::system::random_uuid().unwrap();
    let root = std::env::temp_dir().join(format!("pa-parts-{id}"));
    std::fs::create_dir_all(&root).unwrap();
    let file = root.join("remote.json");
    std::fs::write(&file, "[{\"half\":").unwrap();
    let parts = Parts::new(file.clone());
    let said = parts.damage().unwrap();
    assert!(said.contains("remote.json.damaged-"), "{said}");
    parts.add(Vec::new());
    let aside = std::fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.to_string_lossy().contains("damaged"))
        .unwrap();
    assert_eq!(std::fs::read_to_string(aside).unwrap(), "[{\"half\":");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "[]");
    assert_eq!(Parts::new(file).damage(), None);
    std::fs::remove_dir_all(root).unwrap();
}

/// The app closed between saving the conductors and the list of parts: nothing would ever be
/// heard of such a card again.
#[tokio::test]
async fn a_card_for_another_machine_without_a_record_says_contact_was_lost() {
    let (root, _origin, orchestra) = project();
    let file = root.join("orchestra.json");
    std::fs::write(&file, saved(&orchestra.folder).to_string()).unwrap();
    let service = Service::start(config(file)).await.unwrap();
    let fake = Arc::new(Fake::default());
    let parts = Parts::new(root.join("remote.json"));
    parts.add(vec![sent(&orchestra.folder, "j2", "danh3")]);
    routes_over(&root, &service, &fake, parts).reconcile();
    let jobs = service.orchestra("o1").unwrap().jobs;
    let job = |id: &str| jobs.iter().find(|job| job.id == id).unwrap().clone();
    assert_eq!(job("j2").state, pa_orchestra::wire::JobState::Run);
    assert_eq!(job("j3").state, pa_orchestra::wire::JobState::Failed);
    assert_eq!(job("j3").machine, None);
    assert!(job("j3").error.unwrap().contains("Mất liên lạc với danh4"));
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// One press of the waiting plan with its only part on `machine`, then one look.
async fn press_on(routes: &Routes, plan: &str, job: &str, machine: &str) {
    let preview = routes.preview(ask("o1")).await.unwrap();
    let run = serde_json::from_value(json!({ "id": "o1", "planId": plan,
        "machines": { job: machine }, "seen": preview.seen }))
    .unwrap();
    routes.run(run).await.unwrap();
    routes.follow().await;
}

/// The arguments of the last session asked for.
fn last_task(fake: &Fake) -> Value {
    let calls = held(&fake.calls);
    let found = calls.iter().rfind(|(name, _)| *name == "createTask");
    found.expect("a session was asked for").1.clone()
}

/// The finished cloud session of a worker wrote its notes.
fn finish_with_notes(fake: &Fake) {
    let notes = "```notes\n## Mục tiêu\nSổ\n## Ràng buộc\n-\n## Đã quyết\nDùng cổng 3000\n\
                 ## Đã thử hỏng\n-\n## Việc dở\n-\n## Câu hỏi mở\n-\n```";
    let said = json!({ "type": "assistant", "message": { "content":
        [{ "type": "text", "text": format!("Xong.\n{notes}") }] } });
    *held(&fake.text) = format!("{said}\n");
    *held(&fake.finished) = true;
}

/// The service over `file`, once whatever held it has let go.
async fn started(file: std::path::PathBuf) -> Arc<Service> {
    // A child another test is starting can hold the lock for a moment after it was let go.
    let mut tries = 0;
    loop {
        match Service::start(config(file.clone())).await {
            Ok(service) => break service,
            Err(error) => assert!(tries < 100, "{error}"),
        }
        tries += 1;
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

/// A service over a saved plan of one part for the worker "Backend".
async fn worker_plan(root: &std::path::Path, folder: &str, plan: &str, job: &str) -> Arc<Service> {
    worker_plan_on(root, folder, plan, job, "").await
}

/// The same, naming the file the part changes.
async fn worker_plan_on(
    root: &std::path::Path,
    folder: &str,
    plan: &str,
    job: &str,
    file_named: &str,
) -> Arc<Service> {
    let file = root.join("orchestra.json");
    let mut saved = match std::fs::read_to_string(&file) {
        Ok(text) => serde_json::from_str::<Value>(&text).unwrap(),
        Err(_) => planned(folder),
    };
    let project = saved["orchestras"].as_array_mut().unwrap();
    let project = project.iter_mut().find(|one| one["id"] == "o1").unwrap();
    let files: Vec<&str> = [file_named].into_iter().filter(|f| !f.is_empty()).collect();
    let part = json!({ "jobId": job, "title": "Sổ", "to": "Backend", "after": [], "files": files,
        "heavy": false, "home": false, "task": "Làm sổ" });
    let waiting = json!({ "id": job, "title": "Sổ", "after": [], "state": "wait", "tail": [] });
    project["jobs"].as_array_mut().unwrap().push(waiting);
    project["plan"] = json!({ "planId": plan, "parts": [part] });
    std::fs::write(&file, saved.to_string()).unwrap();
    let service = started(file).await;
    service.keep_head(root.join("head")).await.unwrap();
    service
}

fn worker_of(service: &Service) -> String {
    let all = service.orchestras();
    let worker = all.iter().find(|one| one.name == "Backend");
    worker.expect("the worker was made").id.clone()
}

/// TC-CLOUD-01: what a worker committed on its own branch goes with it to another machine.
#[tokio::test]
async fn a_workers_own_commits_go_with_its_work_to_a_machine() {
    let (root, origin, orchestra) = project();
    let work = std::path::PathBuf::from(&orchestra.folder);
    let own = root.join("own");
    let own_name = own.to_str().unwrap();
    git(
        &work,
        &["worktree", "add", "-q", "-b", "orchestra/w1", own_name],
    );
    git(&own, &["commit", "-qm", "theirs", "--allow-empty"]);
    let mut saved = planned(&orchestra.folder);
    saved["orchestras"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "id": "w1", "name": "Backend",
        "folder": own, "look": 1, "session": null, "next": 1, "jobs": [], "chat": [],
        "below": "o1" }));
    std::fs::write(root.join("orchestra.json"), saved.to_string()).unwrap();
    let service = worker_plan(&root, &orchestra.folder, "p2", "j5").await;
    let fake = Arc::new(Fake::default());
    *held(&fake.machines) = vec![("danh3", Some(Vec::new()))];
    switch_on(&root, &["danh3"]);
    let routes = routes_over(&root, &service, &fake, Parts::new(root.join("remote.json")));
    let preview = routes.preview(ask("o1")).await.unwrap();
    assert_eq!(preview.commits, 2, "the user is told of both");
    press_on(&routes, "p2", "j5", "danh3").await;
    assert_eq!(worker_of(&service), "w1");
    let heads = git(
        &origin,
        &["for-each-ref", "--format=%(refname:short) %(subject)"],
    );
    let sent = heads.lines().find(|line| line.starts_with("orch/"));
    assert!(
        sent.is_some_and(|line| line.ends_with(" theirs")),
        "{heads}"
    );
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// The worker goes back to the machine and session it was on, at the same path.
#[tokio::test]
async fn a_worker_returns_to_its_last_machine_and_session_with_its_notebook() {
    let (root, _origin, orchestra) = project();
    let service = worker_plan(&root, &orchestra.folder, "p1", "j4").await;
    let fake = Arc::new(Fake::default());
    *held(&fake.machines) = vec![("danh3", Some(Vec::new())), ("danh4", Some(Vec::new()))];
    switch_on(&root, &["danh3", "danh4"]);
    let routes = routes_over(&root, &service, &fake, Parts::new(root.join("remote.json")));
    press_on(&routes, "p1", "j4", "danh3").await;
    let first = last_task(&fake);
    assert_eq!(first[6]["resume"], false, "{first}");
    assert!(first[3].as_str().unwrap().contains("```notes"), "{first}");
    finish_with_notes(&fake);
    routes.follow().await;
    let worker = worker_of(&service);
    assert!(
        service
            .read_notes(&worker)
            .unwrap()
            .contains("Dùng cổng 3000")
    );
    service.shutdown().await;
    drop((routes, service));

    // A later plan, after a restart.
    let service = worker_plan(&root, &orchestra.folder, "p2", "j5").await;
    *held(&fake.finished) = false;
    held(&fake.text).clear();
    let routes = routes_over(&root, &service, &fake, Parts::new(root.join("remote.json")));
    let preview = routes.preview(ask("o1")).await.unwrap();
    assert_eq!(preview.groups[0].machine.as_deref(), Some("danh3"));
    assert_eq!(preview.groups[0].reason, "Thợ về máy cũ");
    let slug = first[2].as_str().unwrap();
    assert_eq!(preview.groups[0].back, Some(format!("cloud/danh3-{slug}")));
    press_on(&routes, "p2", "j5", "danh3").await;
    let again = last_task(&fake);
    assert_eq!(again[2], first[2], "the same name, so the same path");
    assert_eq!(again[6], json!({ "id": first[6]["id"], "resume": true }));
    assert!(
        again[3].as_str().unwrap().contains("Dùng cổng 3000"),
        "{again}"
    );
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// Its machine is full: another one, a new session from the notebook and the branch.
#[tokio::test]
async fn a_worker_whose_machine_is_full_goes_elsewhere_with_a_new_session() {
    let (root, _origin, orchestra) = project();
    let service = worker_plan(&root, &orchestra.folder, "p1", "j4").await;
    let fake = Arc::new(Fake::default());
    *held(&fake.machines) = vec![("danh3", Some(Vec::new())), ("danh4", Some(Vec::new()))];
    switch_on(&root, &["danh3", "danh4"]);
    let routes = routes_over(&root, &service, &fake, Parts::new(root.join("remote.json")));
    press_on(&routes, "p1", "j4", "danh3").await;
    let first = last_task(&fake);
    finish_with_notes(&fake);
    routes.follow().await;
    service.shutdown().await;
    drop((routes, service));

    let service = worker_plan(&root, &orchestra.folder, "p2", "j5").await;
    *held(&fake.finished) = false;
    held(&fake.text).clear();
    held(&fake.machines)[0].1 = Some(["a", "b", "c"].map(str::to_owned).to_vec());
    let routes = routes_over(&root, &service, &fake, Parts::new(root.join("remote.json")));
    let preview = routes.preview(ask("o1")).await.unwrap();
    assert_eq!(preview.groups[0].machine.as_deref(), Some("danh4"));
    press_on(&routes, "p2", "j5", "danh4").await;
    let moved = last_task(&fake);
    assert_eq!(moved[6]["resume"], false, "{moved}");
    assert_ne!(moved[6]["id"], first[6]["id"]);
    let told = moved[3].as_str().unwrap();
    assert!(told.contains("Dùng cổng 3000"), "{told}");
    let old = format!("origin/cloud/danh3-{}", first[2].as_str().unwrap());
    assert!(told.contains(&old), "{told}");
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// Nothing of it is removed from the machine while its notebook is not home.
#[tokio::test]
async fn a_worker_is_not_tidied_before_its_notebook_is_written() {
    let (root, _origin, orchestra) = project();
    let service = worker_plan(&root, &orchestra.folder, "p1", "j4").await;
    let fake = Arc::new(Fake::default());
    *held(&fake.machines) = vec![("danh3", Some(Vec::new()))];
    switch_on(&root, &["danh3"]);
    let routes = routes_over(&root, &service, &fake, Parts::new(root.join("remote.json")));
    press_on(&routes, "p1", "j4", "danh3").await;
    // Nothing can be written where the notebooks go.
    std::fs::write(root.join("notes"), "a file").unwrap();
    finish_with_notes(&fake);
    routes.follow().await;
    routes.follow().await;
    assert_eq!(fake.count("doneTask"), 0);
    assert!(routes.parts.busy(), "seen again, not closed");
    std::fs::remove_file(root.join("notes")).unwrap();
    routes.follow().await;
    assert!(!routes.parts.busy());
    let worker = worker_of(&service);
    assert!(
        service
            .read_notes(&worker)
            .unwrap()
            .contains("Dùng cổng 3000")
    );
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// A worker whose first work on danh3 is over, and a second plan for it that waits.
async fn worked_once(plan: &str) -> (std::path::PathBuf, Arc<Service>, Arc<Fake>, Value) {
    let (root, _origin, orchestra) = project();
    let service = worker_plan(&root, &orchestra.folder, "p1", "j4").await;
    let fake = Arc::new(Fake::default());
    *held(&fake.machines) = vec![("danh3", Some(Vec::new())), ("danh4", Some(Vec::new()))];
    switch_on(&root, &["danh3", "danh4"]);
    let routes = routes_over(&root, &service, &fake, Parts::new(root.join("remote.json")));
    press_on(&routes, "p1", "j4", "danh3").await;
    let first = last_task(&fake);
    finish_with_notes(&fake);
    routes.follow().await;
    service.shutdown().await;
    drop((routes, service));
    let service = worker_plan(&root, &orchestra.folder, plan, "j5").await;
    *held(&fake.finished) = false;
    held(&fake.machines)[0].1 = Some(Vec::new());
    (root, service, fake, first)
}

fn over(root: &std::path::Path, service: &Arc<Service>, fake: &Arc<Fake>) -> Routes {
    routes_over(root, service, fake, Parts::new(root.join("remote.json")))
}

/// The plan from above for one that has a machine of its own: routed, asked, and nothing breaks.
#[tokio::test]
async fn a_plan_from_above_for_a_worker_with_a_machine_asks_before_it_pushes() {
    let (root, service, fake, _) = worked_once("p2").await;
    asks_for_branches(&service).await;
    let routes = over(&root, &service, &fake);
    routes.run_below("o1", None).await;
    routes.follow().await;
    assert_eq!(fake.count("createTask"), 1, "not before the consent");
    let after = service.orchestra("o1").unwrap();
    assert!(after.jobs.iter().any(|j| j.consent.is_some()), "{after:?}");
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// What the user chose, and a part that needs this computer, beat the worker's last machine.
#[tokio::test]
async fn the_mode_and_a_home_part_beat_the_last_machine() {
    let cases = [
        (Some("home"), false, None),
        (Some("danh4"), false, Some("danh4")),
        (None, true, None),
    ];
    for (mode, home, expected) in cases {
        let (root, service, fake, _) = worked_once("p2").await;
        service.shutdown().await;
        let file = root.join("orchestra.json");
        let text = std::fs::read_to_string(&file).unwrap();
        let mut saved: Value = serde_json::from_str(&text).unwrap();
        for one in saved["orchestras"].as_array_mut().unwrap() {
            if one["id"] == "o1" {
                one["plan"]["parts"][0]["home"] = json!(home);
                if let Some(mode) = mode {
                    one["mode"] = json!(mode);
                }
            }
        }
        std::fs::write(&file, saved.to_string()).unwrap();
        let service = started(file).await;
        service.keep_head(root.join("head")).await.unwrap();
        let routes = over(&root, &service, &fake);
        let preview = routes.preview(ask("o1")).await.unwrap();
        let group = &preview.groups[0];
        assert_eq!(group.machine.as_deref(), expected, "{mode:?} {home}");
        service.shutdown().await;
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[tokio::test]
async fn a_project_that_is_there_can_be_told_where_its_work_runs() {
    let (root, service, fake, _) = worked_once("p2").await;
    let routes = over(&root, &service, &fake);
    let mode = |mode: &str| Mode {
        id: Some("o1".to_owned()),
        mode: mode.to_owned(),
    };
    // "": the app picks again, as for one that never said.
    for (said, expected) in [
        ("home", None),
        ("danh4", Some("danh4")),
        ("", Some("danh3")),
    ] {
        routes.choose_mode(mode(said)).unwrap();
        let preview = routes.preview(ask("o1")).await.unwrap();
        assert_eq!(preview.groups[0].machine.as_deref(), expected, "{said}");
    }
    assert!(routes.choose_mode(mode("a b")).is_err());
    let nobody = Mode {
        id: Some("o99".to_owned()),
        ..mode("home")
    };
    assert!(routes.choose_mode(nobody).is_err());
    assert_eq!(routes.saved().mode, "", "the one for all is left alone");
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// The list of sessions is kept a while: the one of the work before is not the new one started.
#[tokio::test]
async fn an_old_listing_does_not_pass_for_a_started_session() {
    let (root, service, fake, first) = worked_once("p2").await;
    held(&fake.machines)[0].1 = Some(vec![first[2].as_str().unwrap().to_owned()]);
    let routes = over(&root, &service, &fake);
    press_on(&routes, "p2", "j5", "danh3").await;
    assert_eq!(fake.count("createTask"), 1);
    let job = state_of(&service, "j5");
    assert_eq!(job, "wait", "not taken for running");
    held(&fake.machines)[0].1 = Some(Vec::new());
    routes.follow().await;
    assert_eq!(fake.count("createTask"), 2);
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// What it said before it said it was done is read to the end, however much that is.
#[tokio::test]
async fn a_finished_session_is_read_to_its_end() {
    let (root, _origin, orchestra) = project();
    let service = worker_plan(&root, &orchestra.folder, "p1", "j4").await;
    let fake = Arc::new(Fake::default());
    *held(&fake.machines) = vec![("danh3", Some(Vec::new()))];
    switch_on(&root, &["danh3"]);
    let routes = over(&root, &service, &fake);
    press_on(&routes, "p1", "j4", "danh3").await;
    finish_with_notes(&fake);
    let notes = held(&fake.text).clone();
    let filler = json!({ "type": "assistant", "message": { "content":
        [{ "type": "text", "text": "đang làm" }] } });
    let filler = format!("{filler}\n").repeat(20);
    *held(&fake.window) = filler.len().max(notes.len());
    *held(&fake.text) = format!("{filler}{notes}");
    routes.follow().await;
    let kept = service.read_notes(&worker_of(&service)).unwrap();
    assert!(kept.contains("Dùng cổng 3000"), "{kept}");
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// Two workers, one after the other: a session each, the second told where the first left it.
#[tokio::test]
async fn parts_of_two_workers_get_a_session_each_one_after_the_other() {
    let (root, _origin, orchestra) = project();
    let file = root.join("orchestra.json");
    let mut saved = planned(&orchestra.folder);
    let job = |id: &str| json!({ "id": id, "title": id, "after": [], "state": "wait", "tail": [] });
    let part = |id: &str, to: &str, after: &[&str]| {
        json!({ "jobId": id, "title": id, "to": to, "after": after, "files": [],
            "heavy": false, "home": false, "task": "Làm", "done": "chạy được",
            "check": "npm test" })
    };
    saved["orchestras"][0]["jobs"] = json!([job("j4"), job("j5")]);
    saved["orchestras"][0]["plan"] = json!({ "planId": "p1",
        "parts": [part("j4", "Backend", &[]), part("j5", "Web", &["j4"])] });
    std::fs::write(&file, saved.to_string()).unwrap();
    let service = Service::start(config(file)).await.unwrap();
    service.keep_head(root.join("head")).await.unwrap();
    let fake = Arc::new(Fake::default());
    *held(&fake.machines) = vec![("danh3", Some(Vec::new())), ("danh4", Some(Vec::new()))];
    switch_on(&root, &["danh3", "danh4"]);
    let routes = over(&root, &service, &fake);
    let preview = routes.preview(ask("o1")).await.unwrap();
    assert_eq!(preview.groups.len(), 2, "a session each");
    let run = serde_json::from_value(json!({ "id": "o1", "planId": "p1",
        "machines": { "j4": "danh3", "j5": "danh3" }, "seen": preview.seen }))
    .unwrap();
    routes.run(run).await.unwrap();
    routes.follow().await;
    assert_eq!(
        fake.count("createTask"),
        1,
        "the second waits for the first"
    );
    let first = last_task(&fake);
    let told = first[3].as_str().unwrap();
    assert!(
        told.contains("chạy được") && told.contains("npm test"),
        "{told}"
    );
    finish_with_notes(&fake);
    routes.follow().await;
    held(&fake.machines)[0].1 = Some(Vec::new());
    routes.follow().await;
    assert_eq!(fake.count("createTask"), 2);
    let second = last_task(&fake);
    assert_ne!(second[2], first[2]);
    let before = format!("origin/cloud/danh3-{}", first[2].as_str().unwrap());
    assert!(second[3].as_str().unwrap().contains(&before), "{second}");
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// The branch shown to agree to is the one the machine is asked to push.
#[tokio::test]
async fn the_branch_shown_for_a_worker_is_the_one_it_is_given() {
    let (root, service, fake, _) = worked_once("p2").await;
    // As if the session it has there were of another repository.
    let file = root.join("workers.json");
    let text = std::fs::read_to_string(&file).unwrap();
    let mut homes: Value = serde_json::from_str(&text).unwrap();
    for home in homes.as_object_mut().unwrap().values_mut() {
        home["repo"] = json!("khac");
    }
    std::fs::write(&file, homes.to_string()).unwrap();
    let routes = over(&root, &service, &fake);
    let preview = routes.preview(ask("o1")).await.unwrap();
    let shown = preview.groups[0].back.clone().unwrap();
    press_on(&routes, "p2", "j5", "danh3").await;
    assert_eq!(fake.count("createTask"), 2, "nothing more to agree to");
    let task = last_task(&fake);
    assert_eq!(shown, format!("cloud/danh3-{}", task[2].as_str().unwrap()));
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// A worker at work on this computer is not started on a machine meanwhile.
#[tokio::test]
async fn a_part_waits_while_its_worker_is_at_work_here() {
    let (root, service, fake, _) = worked_once("p2").await;
    let routes = over(&root, &service, &fake);
    let preview = routes.preview(ask("o1")).await.unwrap();
    let run = serde_json::from_value(json!({ "id": "o1", "planId": "p2",
        "machines": { "j5": "danh3" }, "seen": preview.seen }))
    .unwrap();
    routes.run(run).await.unwrap();
    routes.parts.busy_home([worker_of(&service)].into());
    let slots = || routes.slots();
    let go = |_: &str, _: &str| Wanted::Go;
    routes.parts.poll(&fake, &slots, &go, &|_| true).await;
    assert_eq!(fake.count("createTask"), 1);
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// Backend, then Web, then Backend again: no two sessions wait for each other.
#[tokio::test]
async fn a_chain_that_comes_back_to_a_worker_runs_to_its_end() {
    let (root, service, fake, routes) = chain(&[
        ("j4", "Backend", &[]),
        ("j5", "Web", &["j4"]),
        ("j6", "Backend", &["j5"]),
    ])
    .await;
    // Each session says it is done as soon as it is looked at; the next one then starts.
    for _ in 0..4 {
        finish_with_notes(&fake);
        routes.follow().await;
    }
    assert_eq!(fake.count("createTask"), 3);
    assert_eq!(
        ["j4", "j5", "j6"].map(|job| state_of(&service, job)),
        ["done"; 3]
    );
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// What the next one would merge was never finished: it does not start.
#[tokio::test]
async fn what_comes_after_a_stopped_part_does_not_start() {
    let (root, service, fake, routes) =
        chain(&[("j4", "Backend", &[]), ("j5", "Web", &["j4"])]).await;
    let stop = pa_orchestra::wire::Command::StopJob {
        id: "o1".to_owned(),
        job_id: "j4".to_owned(),
    };
    service.run(stop).await.unwrap();
    routes.follow().await;
    held(&fake.machines)[0].1 = Some(Vec::new());
    routes.follow().await;
    assert_eq!(fake.count("createTask"), 1);
    assert_eq!(state_of(&service, "j5"), "failed");
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// One press of parts for workers, every one on danh3, then one look.
async fn chain(
    links: &[(&str, &str, &[&str])],
) -> (std::path::PathBuf, Arc<Service>, Arc<Fake>, Routes) {
    let (root, _origin, orchestra) = project();
    let file = root.join("orchestra.json");
    let mut saved = planned(&orchestra.folder);
    let job = |id: &str| json!({ "id": id, "title": id, "after": [], "state": "wait", "tail": [] });
    let jobs: Vec<Value> = links.iter().map(|(id, ..)| job(id)).collect();
    let parts: Vec<Value> = links
        .iter()
        .map(|(id, to, after)| {
            json!({ "jobId": id, "title": id, "to": to, "after": after, "files": [],
                "heavy": false, "home": false, "task": "Làm" })
        })
        .collect();
    saved["orchestras"][0]["jobs"] = json!(jobs);
    saved["orchestras"][0]["plan"] = json!({ "planId": "p1", "parts": parts });
    std::fs::write(&file, saved.to_string()).unwrap();
    let service = started(file).await;
    service.keep_head(root.join("head")).await.unwrap();
    let fake = Arc::new(Fake::default());
    *held(&fake.machines) = vec![("danh3", Some(Vec::new()))];
    switch_on(&root, &["danh3"]);
    let routes = over(&root, &service, &fake);
    let preview = routes.preview(ask("o1")).await.unwrap();
    let chosen: std::collections::BTreeMap<&str, &str> =
        links.iter().map(|(id, ..)| (*id, "danh3")).collect();
    let run = serde_json::from_value(json!({ "id": "o1", "planId": "p1",
        "machines": chosen, "seen": preview.seen }))
    .unwrap();
    routes.run(run).await.unwrap();
    routes.follow().await;
    (root, service, fake, routes)
}

/// The press showed the first worker's branch; a second one takes the work: its own is asked.
#[tokio::test]
async fn a_second_workers_branch_is_asked_for_not_taken_as_shown() {
    let (root, _origin, orchestra) = project();
    let service = worker_plan_on(&root, &orchestra.folder, "p1", "j4", "src/a.ts").await;
    asks_for_branches(&service).await;
    let fake = Arc::new(Fake::default());
    *held(&fake.machines) = vec![("danh3", Some(Vec::new()))];
    switch_on(&root, &["danh3"]);
    let routes = over(&root, &service, &fake);
    press_on(&routes, "p1", "j4", "danh3").await;
    let first = last_task(&fake);
    service.shutdown().await;
    drop((routes, service));

    let service = worker_plan_on(&root, &orchestra.folder, "p2", "j5", "src/b.ts").await;
    asks_for_branches(&service).await;
    held(&fake.machines)[0].1 = Some(vec![first[2].as_str().unwrap().to_owned()]);
    let routes = over(&root, &service, &fake);
    press_on(&routes, "p2", "j5", "danh3").await;
    assert_eq!(fake.count("createTask"), 1, "not before it is agreed to");
    let after = service.orchestra("o1").unwrap();
    assert!(after.jobs.iter().any(|j| j.consent.is_some()), "{after:?}");
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// A part joined to one that needs this computer stays with it, wherever its worker ran last.
#[tokio::test]
async fn a_group_with_a_home_part_is_not_taken_to_the_workers_machine() {
    let (root, service, fake, _) = worked_once("p2").await;
    service.shutdown().await;
    let file = root.join("orchestra.json");
    let text = std::fs::read_to_string(&file).unwrap();
    let mut saved: Value = serde_json::from_str(&text).unwrap();
    for one in saved["orchestras"].as_array_mut().unwrap() {
        if one["id"] == "o1" {
            let mut second = one["plan"]["parts"][0].clone();
            second["jobId"] = json!("j6");
            second["to"] = json!("");
            second["home"] = json!(true);
            second["after"] = json!(["j5"]);
            one["plan"]["parts"].as_array_mut().unwrap().push(second);
            let job = json!({ "id": "j6", "title": "j6", "after": ["j5"], "state": "wait",
                "tail": [] });
            one["jobs"].as_array_mut().unwrap().push(job);
        }
    }
    std::fs::write(&file, saved.to_string()).unwrap();
    let service = started(file).await;
    service.keep_head(root.join("head")).await.unwrap();
    let routes = over(&root, &service, &fake);
    let preview = routes.preview(ask("o1")).await.unwrap();
    assert!(preview.groups.iter().all(|g| g.machine.is_none()));
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// Brought home after it stopped, and not done there yet: what comes after it still waits.
#[tokio::test]
async fn what_comes_after_a_part_brought_home_waits_for_it() {
    let (root, service, fake, routes) =
        chain(&[("j4", "Backend", &[]), ("j5", "Web", &["j4"])]).await;
    let command = |value: Value| serde_json::from_value(value).unwrap();
    let stop = json!({ "type": "stopJob", "id": "o1", "jobId": "j4" });
    service.run(command(stop)).await.unwrap();
    routes.follow().await;
    for job in ["j4", "j5"] {
        let mut on = json!({ "type": "continueJob", "id": "o1", "jobId": job });
        on["home"] = json!(job == "j4");
        service.run(command(on)).await.unwrap();
    }
    held(&fake.machines)[0].1 = Some(Vec::new());
    routes.follow().await;
    // Its branch has a new name after the stop, and is agreed to.
    let jobs = service.orchestra("o1").unwrap().jobs;
    let branch = jobs.iter().find_map(|job| job.consent.clone()).unwrap();
    assert!(routes.parts.allow("o1", "j5", &branch));
    routes.follow().await;
    routes.follow().await;
    assert_eq!(fake.count("createTask"), 1, "{}", state_of(&service, "j4"));
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// The part behind another of the same press has that one's branch as shown only when it was.
#[tokio::test]
async fn a_new_part_of_a_worker_lists_its_own_name_when_the_press_showed_none() {
    let (root, service, fake, _) = worked_once("p2").await;
    let routes = over(&root, &service, &fake);
    routes.run_below("o1", None).await;
    let mut record = routes.parts.all()[0].clone();
    let worker = record.worker.clone().unwrap();
    record.slug = "new-slug".to_owned();
    record.resume = false;
    record.listed = vec!["a".to_owned(), "b".to_owned()];
    let workers = [(record.job_ids[0].clone(), worker)].into_iter().collect();
    routes.for_worker(&mut record, &workers, &[], None);
    assert_ne!(
        record.slug, "new-slug",
        "the worker's earlier session is taken up"
    );
    assert_eq!(
        record.listed[1],
        format!("cloud/{}-new-slug", record.machine)
    );
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// Two parts of one press for the second worker: the branch still to be agreed to is asked for
/// by both, so refusing the first leaves the second asking too.
#[tokio::test]
async fn a_branch_not_yet_agreed_to_is_not_taken_as_shown_for_the_part_behind() {
    let (root, _origin, orchestra) = project();
    let service = worker_plan_on(&root, &orchestra.folder, "p1", "j4", "src/a.ts").await;
    asks_for_branches(&service).await;
    let fake = Arc::new(Fake::default());
    *held(&fake.machines) = vec![("danh3", Some(Vec::new()))];
    switch_on(&root, &["danh3"]);
    let routes = over(&root, &service, &fake);
    press_on(&routes, "p1", "j4", "danh3").await;
    let first = last_task(&fake);
    service.shutdown().await;
    drop((routes, service));

    let service = worker_plan_on(&root, &orchestra.folder, "p2", "j5", "src/b.ts").await;
    asks_for_branches(&service).await;
    service.shutdown().await;
    let file = root.join("orchestra.json");
    let text = std::fs::read_to_string(&file).unwrap();
    let mut saved: Value = serde_json::from_str(&text).unwrap();
    for one in saved["orchestras"].as_array_mut().unwrap() {
        if one["id"] == "o1" {
            let mut second = one["plan"]["parts"][0].clone();
            second["jobId"] = json!("j6");
            second["title"] = json!("j6");
            second["files"] = json!(["src/c.ts"]);
            one["plan"]["parts"].as_array_mut().unwrap().push(second);
            let job = json!({ "id": "j6", "title": "j6", "after": [], "state": "wait",
                "tail": [] });
            one["jobs"].as_array_mut().unwrap().push(job);
        }
    }
    std::fs::write(&file, saved.to_string()).unwrap();
    let service = started(file).await;
    asks_for_branches(&service).await;
    service.keep_head(root.join("head")).await.unwrap();
    held(&fake.machines)[0].1 = Some(vec![first[2].as_str().unwrap().to_owned()]);
    let routes = over(&root, &service, &fake);
    let preview = routes.preview(ask("o1")).await.unwrap();
    let run = serde_json::from_value(json!({ "id": "o1", "planId": "p2",
        "machines": { "j5": "danh3", "j6": "danh3" }, "seen": preview.seen }))
    .unwrap();
    routes.run(run).await.unwrap();
    routes.follow().await;
    let jobs = service.orchestra("o1").unwrap().jobs;
    let asked = |id: &str| jobs.iter().any(|j| j.id == id && j.consent.is_some());
    assert!(asked("j5") && asked("j6"), "{jobs:?}");
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// Done on this computer: a machine would not have it, so what comes after is not sent there.
#[tokio::test]
async fn what_comes_after_a_part_done_at_home_is_not_sent_to_a_machine() {
    let (root, service, fake, routes) =
        chain(&[("j4", "Backend", &[]), ("j5", "Web", &["j4"])]).await;
    held(&fake.machines)[0].1 = Some(Vec::new());
    let slots = || routes.slots();
    let wanted = |_: &str, job: &str| match job {
        "j4" => Wanted::DoneAtHome,
        _ => Wanted::Go,
    };
    let said = std::sync::Mutex::new(Vec::new());
    let tell = |update: super::super::parts::Update| {
        held(&said).extend(update.reason);
        true
    };
    routes.parts.poll(&fake, &slots, &wanted, &tell).await;
    assert_eq!(fake.count("createTask"), 1);
    let why = held(&said).clone();
    assert!(why.iter().any(|one| one.contains("máy nhà")), "{why:?}");
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn a_plan_that_cannot_be_sent_is_tried_again_and_says_why() {
    let (root, _origin, orchestra) = project();
    let file = root.join("orchestra.json");
    let mut saved = planned(&orchestra.folder);
    saved["orchestras"][0]["mode"] = json!("cloud");
    std::fs::write(&file, saved.to_string()).unwrap();
    let service = Service::start(config(file)).await.unwrap();
    let fake = Arc::new(Fake::default());
    let routes = routes_over(&root, &service, &fake, Parts::new(root.join("remote.json")));
    let plan = service.orchestra("o1").unwrap().plan.unwrap();
    let waits = [std::time::Duration::ZERO];
    routes.keep_sending("o1", &plan.plan_id, &waits).await;
    let after = service.orchestra("o1").unwrap();
    let why = after.jobs.iter().find_map(|job| job.reason.clone());
    let why = why.unwrap_or_default();
    assert!(why.starts_with("Chưa gửi được"), "{why}");
    assert!(why.ends_with("bấm Chạy"), "{why}");
    assert!(after.plan.is_some(), "it waits for the button");
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn an_open_canvas_with_nothing_elsewhere_does_not_keep_asking_the_accounts() {
    let (root, _origin, orchestra) = project();
    let file = root.join("orchestra.json");
    std::fs::write(&file, planned(&orchestra.folder).to_string()).unwrap();
    let service = Service::start(config(file)).await.unwrap();
    let fake = Arc::new(Fake::default());
    let parts = Parts::new(root.join("remote.json"));
    let routes = Arc::new(routes_over(&root, &service, &fake, parts));
    let mut seen = None;
    routes.watched(&mut seen).await;
    let asked = fake.count("readRunningTmux");
    assert!(asked > 0, "the first look is at once");
    routes.watched(&mut seen).await;
    assert_eq!(fake.count("readRunningTmux"), asked);
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// A worker saved with a worktree of its own, at a new commit named `subject` on top of `on`.
fn with_worker(
    saved: &mut Value,
    root: &std::path::Path,
    id: &str,
    name: &str,
    on: &str,
) -> String {
    let work = root.join("work");
    let own = root.join(id);
    let branch = format!("orchestra/{id}");
    let folder = own.to_str().unwrap();
    git(&work, &["worktree", "add", "-q", "-b", &branch, folder, on]);
    let worker = json!({ "id": id, "name": name, "folder": own, "look": 1, "session": null,
        "next": 1, "jobs": [], "chat": [], "below": "o1" });
    saved["orchestras"].as_array_mut().unwrap().push(worker);
    let subject = format!("of {id}");
    git(&own, &["commit", "-qm", &subject, "--allow-empty"]);
    git(&own, &["rev-parse", "HEAD"])
}

/// The project over a plan of `parts`, with danh3 on.
async fn over_plan(
    root: &std::path::Path,
    mut saved: Value,
    parts: &[Value],
) -> (Arc<Service>, Arc<Fake>, Routes) {
    let job = |part: &Value| {
        json!({ "id": part["jobId"], "title": part["title"], "after": part["after"],
            "state": "wait", "tail": [] })
    };
    saved["orchestras"][0]["jobs"] = parts.iter().map(job).collect();
    saved["orchestras"][0]["plan"] = json!({ "planId": "p1", "parts": parts });
    let file = root.join("orchestra.json");
    std::fs::write(&file, saved.to_string()).unwrap();
    let service = started(file).await;
    service.keep_head(root.join("head")).await.unwrap();
    let fake = Arc::new(Fake::default());
    *held(&fake.machines) = vec![("danh3", Some(Vec::new()))];
    switch_on(root, &["danh3"]);
    let routes = over(root, &service, &fake);
    (service, fake, routes)
}

fn part_for(job: &str, to: &str, after: &[&str], task: &str) -> Value {
    json!({ "jobId": job, "title": job, "to": to, "after": after, "files": [], "heavy": false,
        "home": false, "task": task })
}

/// The branches sent to origin, each with the subject of its commit.
fn sent_there(origin: &std::path::Path) -> Vec<String> {
    let all = git(
        origin,
        &["for-each-ref", "--format=%(refname:short) %(subject)"],
    );
    let new = all.lines().filter(|line| !line.starts_with("main "));
    new.map(str::to_owned).collect()
}

fn press(preview: &pa_orchestra::contract::route::Preview, machines: &Value) -> Run {
    let run = json!({ "id": "o1", "planId": "p1", "machines": machines, "seen": preview.seen });
    serde_json::from_value(run).unwrap()
}

/// TC-CLOUD-02: the commit a task names is only on another worker's branch: it goes along, and the
/// part no longer has to stay for it.
#[tokio::test]
async fn a_base_only_another_worker_has_goes_with_the_part() {
    let (root, origin, orchestra) = project();
    let mut saved = planned(&orchestra.folder);
    let base = with_worker(&mut saved, &root, "w1", "Nền", "fix/roster");
    let mut part = part_for(
        "j4",
        "Web",
        &[],
        &format!("Làm tiếp từ commit {}.", &base[..8]),
    );
    part["home"] = json!(true);
    part["why"] = json!("Code nền chỉ có trên máy này");
    let (service, fake, routes) = over_plan(&root, saved, &[part]).await;
    let preview = routes.preview(ask("o1")).await.unwrap();
    assert_eq!(preview.groups[0].machine.as_deref(), Some("danh3"));
    let reason = &preview.groups[0].reason;
    assert!(!reason.contains("Code nền"), "{reason}");
    assert_eq!(preview.commits, 2, "the project's one and the base");
    routes
        .run(press(&preview, &json!({ "j4": "danh3" })))
        .await
        .unwrap();
    routes.follow().await;
    assert_eq!(fake.count("createTask"), 1);
    let sent = sent_there(&origin);
    let shown = preview.groups[0].branch.clone().unwrap();
    assert_eq!(sent, [format!("{shown} of w1")], "that branch and no other");
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// Another need of this computer is not lifted by a commit that can go along.
#[tokio::test]
async fn a_part_that_needs_more_than_a_base_stays() {
    let (root, _origin, orchestra) = project();
    let mut saved = planned(&orchestra.folder);
    let base = with_worker(&mut saved, &root, "w1", "Nền", "fix/roster");
    for why in [
        "Cần khoá .env, commit nền chỉ có ở đây",
        "Cần điện thoại cắm cáp",
    ] {
        let mut part = part_for("j4", "Web", &[], &format!("Từ {base}"));
        part["home"] = json!(true);
        part["why"] = json!(why);
        let (service, _fake, routes) = over_plan(&root, saved.clone(), &[part]).await;
        let preview = routes.preview(ask("o1")).await.unwrap();
        assert_eq!(preview.groups[0].machine, None, "{why}");
        service.shutdown().await;
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// A commit that is no secret of this computer proves nothing of the base the reason is about.
#[tokio::test]
async fn a_base_is_only_taken_for_sent_when_it_is_the_one_meant() {
    let why = "Nhánh orchestra/w1 chỉ có trên máy này";
    let gone = "Nhánh orchestra/khac chỉ có trên máy này";
    let (root, _origin, orchestra) = project();
    let mut saved = planned(&orchestra.folder);
    let base = with_worker(&mut saved, &root, "w1", "Nền", "fix/roster");
    let main = git(&root.join("work"), &["rev-parse", "main"]);
    let named = "Code nền chỉ có trên máy này";
    let cases = [
        (gone, main.clone(), None),
        (gone, base.clone(), None),
        (named, main.clone(), None),
        (named, format!("{base}, xem thêm deadbeef99"), None),
        (why, main, Some("danh3")),
    ];
    for (why, task, expected) in cases {
        let mut part = part_for("j4", "Web", &[], &task);
        part["home"] = json!(true);
        part["why"] = json!(why);
        let (service, _fake, routes) = over_plan(&root, saved.clone(), &[part]).await;
        let preview = routes.preview(ask("o1")).await.unwrap();
        let machine = preview.groups[0].machine.as_deref();
        assert_eq!(machine, expected, "{why}: {task}");
        assert_eq!(preview.commits, if expected.is_some() { 2 } else { 1 });
        service.shutdown().await;
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// The worker before it has commits too: they do not stand for the base that was named.
#[tokio::test]
async fn commits_of_the_part_before_do_not_stand_for_a_base_that_is_missing() {
    let (root, _origin, orchestra) = project();
    let mut saved = planned(&orchestra.folder);
    with_worker(&mut saved, &root, "w1", "Backend", "fix/roster");
    let apart = with_worker(&mut saved, &root, "w2", "Nền", "main");
    git(&root.join("work"), &["branch", "fix-roster", &apart]);
    let cases = [
        (
            "Code nền chỉ có trên máy này".to_owned(),
            "Tiếp nhánh fix-roster",
        ),
        ("Commit abc1234 chỉ có trên máy này".to_owned(), "Làm tiếp"),
        (format!("Commit {apart} chỉ có trên máy này"), "Làm tiếp"),
        (
            "Code nền chỉ có trên máy này".to_owned(),
            "Tiếp nhánh orchestra/w2",
        ),
    ];
    for (why, task) in cases {
        let mut second = part_for("j5", "Web", &["j4"], task);
        second["home"] = json!(true);
        second["why"] = json!(why);
        let parts = [part_for("j4", "Backend", &[], "Làm"), second];
        let (service, _fake, routes) = over_plan(&root, saved.clone(), &parts).await;
        let preview = routes.preview(ask("o1")).await.unwrap();
        assert!(preview.groups.iter().all(|g| g.machine.is_none()), "{why}");
        service.shutdown().await;
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// The work goes to a second worker of the name: the base it was promised goes all the same.
#[tokio::test]
async fn a_second_worker_still_gets_the_base_the_part_stayed_for() {
    let (root, _origin, orchestra) = project();
    let mut saved = planned(&orchestra.folder);
    with_worker(&mut saved, &root, "w1", "Backend", "main");
    let base = with_worker(&mut saved, &root, "w2", "Nền", "fix/roster");
    git(&root.join("w1"), &["reset", "-q", "--hard", "fix/roster"]);
    let mut part = part_for("j4", "Backend", &[], "Làm");
    part["files"] = json!(["src/a.ts"]);
    let (service, fake, routes) = over_plan(&root, saved, &[part]).await;
    press_on(&routes, "p1", "j4", "danh3").await;
    service.shutdown().await;
    drop((routes, service));

    let service = worker_plan_on(&root, &orchestra.folder, "p2", "j5", "src/b.ts").await;
    service.shutdown().await;
    drop(service);
    let file = root.join("orchestra.json");
    let text = std::fs::read_to_string(&file).unwrap();
    let mut saved: Value = serde_json::from_str(&text).unwrap();
    let all = saved["orchestras"].as_array_mut().unwrap();
    let one = all.iter_mut().find(|one| one["id"] == "o1").unwrap();
    one["plan"]["parts"][0]["home"] = json!(true);
    one["plan"]["parts"][0]["why"] = json!("Nhánh orchestra/w2 chỉ có trên máy này");
    std::fs::write(&file, saved.to_string()).unwrap();
    let service = started(file).await;
    service.keep_head(root.join("head")).await.unwrap();
    let routes = over(&root, &service, &fake);
    press_on(&routes, "p2", "j5", "danh3").await;
    let parts = routes.parts.all();
    let second = parts.iter().find(|p| p.job_ids == ["j5"]).unwrap();
    assert_ne!(second.worker.as_deref(), Some("w1"));
    assert_eq!(second.head, base);
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// Two lines of work are never joined by the app: the part stays, and it is said why.
#[tokio::test]
async fn a_base_that_went_another_way_is_said_and_not_sent() {
    let (root, origin, orchestra) = project();
    let mut saved = planned(&orchestra.folder);
    let base = with_worker(&mut saved, &root, "w1", "Nền", "main");
    let part = part_for("j4", "Web", &[], &format!("Nền là {base}"));
    let (service, _fake, routes) = over_plan(&root, saved, &[part]).await;
    let preview = routes.preview(ask("o1")).await.unwrap();
    let group = &preview.groups[0];
    assert_eq!(group.machine, None);
    assert!(
        group.reason.contains("rẽ nhau") && group.reason.contains(&base[..8]),
        "{}",
        group.reason
    );
    // Moved there by hand it is said all the same, and only the project's own commit goes.
    let there = json!({ "id": "o1", "machines": { "j4": "danh3" } });
    let preview = routes
        .preview(serde_json::from_value(there).unwrap())
        .await
        .unwrap();
    assert!(preview.groups[0].reason.contains("rẽ nhau"));
    assert_eq!(preview.commits, 1);
    routes
        .run(press(&preview, &json!({ "j4": "danh3" })))
        .await
        .unwrap();
    routes.follow().await;
    let sent = sent_there(&origin);
    assert!(sent.len() == 1 && sent[0].ends_with(" more"), "{sent:?}");
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// What would be sent changed after it was shown: the press is refused and nothing leaves.
#[tokio::test]
async fn a_commit_made_after_the_preview_is_asked_about_again() {
    let (root, origin, orchestra) = project();
    let mut saved = planned(&orchestra.folder);
    with_worker(&mut saved, &root, "w1", "Backend", "fix/roster");
    let part = part_for("j4", "Backend", &[], "Làm");
    let (service, fake, routes) = over_plan(&root, saved, &[part]).await;
    let preview = routes.preview(ask("o1")).await.unwrap();
    git(
        &root.join("w1"),
        &["commit", "-qm", "later", "--allow-empty"],
    );
    let run = press(&preview, &json!({ "j4": "danh3" }));
    let refused = routes.run(run).await.unwrap_err();
    assert!(refused.contains("xem lại"), "{refused}");
    routes.follow().await;
    assert_eq!(fake.count("createTask"), 0);
    assert_eq!(sent_there(&origin), [""; 0]);
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// The part after another one gets the commits of that one's worker, counted once.
#[tokio::test]
async fn a_part_takes_along_the_commits_of_the_one_it_follows() {
    let (root, origin, orchestra) = project();
    let mut saved = planned(&orchestra.folder);
    with_worker(&mut saved, &root, "w1", "Backend", "fix/roster");
    let parts = [
        part_for("j4", "Backend", &[], "Làm"),
        part_for("j5", "Web", &["j4"], "Làm tiếp"),
    ];
    let (service, fake, routes) = over_plan(&root, saved, &parts).await;
    let preview = routes.preview(ask("o1")).await.unwrap();
    assert_eq!(preview.commits, 2, "the project's one and the worker's one");
    let both = json!({ "j4": "danh3", "j5": "danh3" });
    routes.run(press(&preview, &both)).await.unwrap();
    routes.follow().await;
    finish_with_notes(&fake);
    routes.follow().await;
    routes.follow().await;
    let sent = sent_there(&origin);
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(sent.iter().all(|one| one.ends_with(" of w1")), "{sent:?}");
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// The press gave the work to a second worker of the name: the first one's commits are not its.
#[tokio::test]
async fn a_second_worker_does_not_take_the_commits_of_the_first() {
    let (root, origin, orchestra) = project();
    let mut saved = planned(&orchestra.folder);
    with_worker(&mut saved, &root, "w1", "Backend", "fix/roster");
    let mut part = part_for("j4", "Backend", &[], "Làm");
    part["files"] = json!(["src/a.ts"]);
    let (service, fake, routes) = over_plan(&root, saved, &[part]).await;
    let preview = routes.preview(ask("o1")).await.unwrap();
    let run = press(&preview, &json!({ "j4": "danh3" }));
    routes.run(run).await.unwrap();
    routes.follow().await;
    let first = last_task(&fake);
    service.shutdown().await;
    drop((routes, service));

    let service = worker_plan_on(&root, &orchestra.folder, "p2", "j5", "src/b.ts").await;
    service.shutdown().await;
    drop(service);
    // And one for somebody else, after it.
    let file = root.join("orchestra.json");
    let text = std::fs::read_to_string(&file).unwrap();
    let mut saved: Value = serde_json::from_str(&text).unwrap();
    let all = saved["orchestras"].as_array_mut().unwrap();
    let one = all.iter_mut().find(|one| one["id"] == "o1").unwrap();
    let next = part_for("j6", "Web", &["j5"], "Làm tiếp");
    // One more needs a base only this computer has: what was shown for it is what goes.
    let mut needs = part_for("j7", "Nền", &["j5"], "Làm tiếp");
    needs["home"] = json!(true);
    needs["why"] = json!("Code nền chỉ có trên máy này");
    let parts = one["plan"]["parts"].as_array_mut().unwrap();
    parts.extend([next, needs]);
    for id in ["j6", "j7"] {
        let job = json!({ "id": id, "title": id, "after": ["j5"], "state": "wait", "tail": [] });
        one["jobs"].as_array_mut().unwrap().push(job);
    }
    std::fs::write(&file, saved.to_string()).unwrap();
    let service = started(file).await;
    service.keep_head(root.join("head")).await.unwrap();
    held(&fake.machines)[0].1 = Some(vec![first[2].as_str().unwrap().to_owned()]);
    let routes = over(&root, &service, &fake);
    let preview = routes.preview(ask("o1")).await.unwrap();
    let run = serde_json::from_value(json!({ "id": "o1", "planId": "p2",
        "machines": { "j5": "danh3", "j6": "danh3", "j7": "danh3" }, "seen": preview.seen }));
    routes.run(run.unwrap()).await.unwrap();
    let parts = routes.parts.all();
    let of = |job: &str| parts.iter().find(|p| p.job_ids == [job]).unwrap();
    assert_ne!(of("j5").worker.as_deref(), Some("w1"));
    let head = git(&root.join("work"), &["rev-parse", "HEAD"]);
    assert_eq!((&of("j5").head, &of("j6").head), (&head, &head));
    let shown = git(&root.join("w1"), &["rev-parse", "HEAD"]);
    assert_eq!(of("j7").head, shown);
    assert!(of("j7").listed.contains(&of("j7").branch));
    routes.follow().await;
    let sent = sent_there(&origin);
    let theirs = sent.iter().find(|one| one.contains("p2")).unwrap();
    assert!(theirs.ends_with(" more"), "{sent:?}");
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// TC-CLOUD-03: the card of a part whose session rests asks, with the session's last words.
#[tokio::test]
async fn the_card_of_a_session_at_rest_waits_for_an_answer() {
    let (root, service, fake, routes) = chain(&[("j4", "Backend", &[])]).await;
    let said = json!({ "type": "assistant", "message": { "stop_reason": "end_turn",
        "content": [{ "type": "text", "text": "Đang chờ commit nền." }] } });
    *held(&fake.text) = format!("{said}\n");
    routes.follow().await;
    routes.follow().await;
    assert_eq!(state_of(&service, "j4"), "ask");
    let card = service.orchestra("o1").unwrap().jobs.remove(0);
    assert!(card.reason.unwrap().contains("Đang chờ commit nền."));
    let news = service.changes();
    routes.follow().await;
    assert!(!news.has_changed().unwrap(), "told once");
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// A plan from above that stays only for a base nobody can name still runs here by itself; with the
/// base named it goes to a machine.
#[tokio::test]
async fn a_plan_that_stays_for_its_base_never_waits_for_a_machine() {
    for named in [false, true] {
        let (root, _origin, orchestra) = project();
        let mut saved = planned(&orchestra.folder);
        saved["orchestras"][0]["mode"] = json!("cloud");
        let base = with_worker(&mut saved, &root, "w1", "Nền", "fix/roster");
        let task = if named { base.as_str() } else { "Làm tiếp" };
        let mut part = part_for("j4", "Web", &[], task);
        part["home"] = json!(true);
        part["why"] = json!("Code nền chỉ có trên máy này");
        let (service, _fake, routes) = over_plan(&root, saved, &[part]).await;
        asks_for_branches(&service).await;
        assert_eq!(routes.run_below("o1", None).await, None);
        let after = service.orchestra("o1").unwrap();
        assert!(after.plan.is_none(), "it was pressed");
        let machine = after.jobs[0].machine.as_deref();
        assert_eq!(machine, named.then_some("danh3"));
        service.shutdown().await;
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// TC-REUSE-01: no limit is what holds until the user sets one, 1 to 8.
#[tokio::test]
async fn the_limit_of_workers_is_none_or_up_to_eight() {
    let (root, _, _) = project();
    let service = Service::start(config(root.join("orchestra.json")))
        .await
        .unwrap();
    let routes = over(&root, &service, &Arc::new(Fake::default()));
    assert_eq!(routes.saved().limits.conductors, 0);
    let choose = |conductors| {
        routes.choose_limits(Limits {
            free_gb: 4,
            conductors,
        })
    };
    // 3 was what the older app wrote for everyone, chosen or not.
    std::fs::write(
        &routes.switches,
        r#"{"machines":[],"freeGb":4,"conductors":3}"#,
    )
    .unwrap();
    assert_eq!(routes.saved().limits.conductors, 0);
    std::fs::write(
        &routes.switches,
        r#"{"machines":[],"freeGb":4,"conductors":5}"#,
    )
    .unwrap();
    assert_eq!(routes.saved().limits.conductors, 5);
    for limit in [0, 3, 8] {
        choose(limit).unwrap();
        assert_eq!(routes.saved().limits.conductors, limit);
    }
    assert!(choose(9).is_err());
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// A project with these jobs and its worker w1, as saved.
async fn with_jobs(
    root: &std::path::Path,
    folder: &str,
    jobs: Value,
    extra: Value,
) -> Arc<Service> {
    let file = root.join("orchestra.json");
    let mut all = saved(folder);
    all["orchestras"][0]["jobs"] = jobs;
    for (key, value) in extra.as_object().unwrap() {
        all["orchestras"][0][key] = value.clone();
    }
    std::fs::write(&file, all.to_string()).unwrap();
    started(file).await
}

fn waiting(folder: &str, job: &str, waits: &[&str]) -> Part {
    let mut part = sent(folder, job, "danh3");
    part.waits = waits.iter().map(|id| (*id).to_owned()).collect();
    part
}

fn asked_for(fake: &Fake) -> Vec<String> {
    let calls = held(&fake.calls);
    let made = calls.iter().filter(|(name, _)| *name == "createTask");
    made.map(|(_, args)| args[2].as_str().unwrap().to_owned())
        .collect()
}

fn there(id: &str, state: &str, after: &[&str]) -> Value {
    json!({ "id": id, "title": id, "after": after, "state": state, "tail": [], "machine": "danh3" })
}

/// TC-REUSE-07: sent to a machine a second time, it is not started while the first one is open.
#[tokio::test]
async fn a_part_given_twice_does_not_start_on_a_machine() {
    let (root, _origin, orchestra) = project();
    let first = json!({ "id": "j4", "title": "Sổ", "after": [], "state": "run", "tail": [],
        "machine": "danh4", "startedAt": 1 });
    let jobs = json!([
        first,
        there("j5", "wait", &[]),
        there("j6", "wait", &["j5"])
    ]);
    let doubles = json!({ "doubles": { "pairs": [["j5", "j4"]] } });
    let service = with_jobs(&root, &orchestra.folder, jobs, doubles).await;
    let fake = Arc::new(Fake::default());
    *held(&fake.machines) = vec![("danh3", Some(Vec::new())), ("danh4", None)];
    switch_on(&root, &["danh3", "danh4"]);
    let parts = Parts::new(root.join("remote.json"));
    let mut running = sent(&orchestra.folder, "j4", "danh4");
    running.stage = Stage::Running;
    parts.add(vec![
        running,
        waiting(&orchestra.folder, "j5", &[]),
        waiting(&orchestra.folder, "j6", &["j5"]),
    ]);
    let routes = routes_over(&root, &service, &fake, parts);
    routes.follow().await;
    assert_eq!(asked_for(&fake), [""; 0]);
    // The new one is dropped: what followed it follows the first one, and does not fail.
    service.drop_own("o1", "j5").unwrap();
    routes.follow().await;
    routes.follow().await;
    assert_eq!(
        (asked_for(&fake), state_of(&service, "j6")),
        (vec![], "wait".to_owned())
    );
    held(&fake.machines)[1].1 = Some(vec!["orch-o1-j4".to_owned()]);
    *held(&fake.finished) = true;
    routes.follow().await;
    *held(&fake.finished) = false;
    routes.follow().await;
    assert_eq!(asked_for(&fake), ["orch-o1-j6"]);
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// TC-REUSE-07: the part that left for the new one is not started any more, and holds nothing up.
#[tokio::test]
async fn a_part_that_left_for_another_holds_nothing_up_on_a_machine() {
    let (root, _origin, orchestra) = project();
    let jobs = json!([there("j5", "wait", &[]), there("j6", "wait", &["j5"])]);
    let stood = json!({ "doubles": { "stoodIn": [["j4", "j5"]] } });
    let service = with_jobs(&root, &orchestra.folder, jobs, stood).await;
    let fake = Arc::new(Fake::default());
    *held(&fake.machines) = vec![("danh3", Some(Vec::new()))];
    switch_on(&root, &["danh3"]);
    let parts = Parts::new(root.join("remote.json"));
    parts.add(vec![
        waiting(&orchestra.folder, "j4", &[]),
        waiting(&orchestra.folder, "j5", &[]),
        waiting(&orchestra.folder, "j6", &["j4"]),
    ]);
    let routes = routes_over(&root, &service, &fake, parts);
    routes.follow().await;
    assert_eq!(asked_for(&fake), ["orch-o1-j5"]);
    assert_eq!(
        routes.parts.all().len(),
        2,
        "the record of the old one is gone"
    );
    *held(&fake.finished) = true;
    routes.follow().await;
    *held(&fake.finished) = false;
    routes.follow().await;
    assert_eq!(asked_for(&fake), ["orch-o1-j5", "orch-o1-j6"]);
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// TC-REUSE-07: the first one goes wrong on its machine: what followed it waits for the second one,
/// in that very look too.
#[tokio::test]
async fn what_followed_a_lost_first_part_waits_for_the_second() {
    let (root, _origin, orchestra) = project();
    let mut first = there("j4", "run", &[]);
    first["startedAt"] = json!(1);
    let jobs = json!([
        first,
        there("j5", "wait", &[]),
        there("j6", "wait", &["j4"])
    ]);
    let doubles = json!({ "doubles": { "pairs": [["j5", "j4"]] } });
    let service = with_jobs(&root, &orchestra.folder, jobs, doubles).await;
    let fake = Arc::new(Fake::default());
    *held(&fake.machines) = vec![("danh3", Some(vec!["orch-o1-j4".to_owned()]))];
    switch_on(&root, &["danh3"]);
    let parts = Parts::new(root.join("remote.json"));
    let mut running = sent(&orchestra.folder, "j4", "danh3");
    running.stage = Stage::Running;
    parts.add(vec![
        running,
        waiting(&orchestra.folder, "j6", &["j4"]),
        waiting(&orchestra.folder, "j5", &[]),
    ]);
    let routes = routes_over(&root, &service, &fake, parts);
    *held(&fake.left) = true;
    routes.follow().await;
    *held(&fake.left) = false;
    assert_eq!(state_of(&service, "j4"), "failed");
    assert_eq!(state_of(&service, "j6"), "wait");
    routes.follow().await;
    assert_eq!(asked_for(&fake), ["orch-o1-j5"]);
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// TC-REUSE-07: a dropped second one can be gone on with, and what waits for a part whose record is
/// not there yet does not start before it.
#[tokio::test]
async fn a_dropped_second_part_goes_on_and_one_without_a_record_is_waited_for() {
    let (root, _origin, orchestra) = project();
    let mut first = there("j4", "run", &[]);
    first["startedAt"] = json!(1);
    let jobs = json!([
        first,
        there("j5", "wait", &[]),
        there("j7", "wait", &[]),
        there("j8", "wait", &["j7"])
    ]);
    let doubles = json!({ "doubles": { "pairs": [["j5", "j4"]] } });
    let service = with_jobs(&root, &orchestra.folder, jobs, doubles).await;
    let fake = Arc::new(Fake::default());
    *held(&fake.machines) = vec![("danh3", Some(vec!["orch-o1-j4".to_owned()]))];
    switch_on(&root, &["danh3"]);
    let parts = Parts::new(root.join("remote.json"));
    let mut running = sent(&orchestra.folder, "j4", "danh3");
    running.stage = Stage::Running;
    parts.add(vec![
        running,
        waiting(&orchestra.folder, "j5", &[]),
        waiting(&orchestra.folder, "j8", &["j7"]),
    ]);
    let routes = routes_over(&root, &service, &fake, parts);
    service.drop_own("o1", "j5").unwrap();
    routes.follow().await;
    assert_eq!(asked_for(&fake), [""; 0]);
    let again = pa_orchestra::wire::Command::ContinueJob {
        id: "o1".to_owned(),
        job_id: "j5".to_owned(),
        home: Some(false),
    };
    service.run(again).await.unwrap();
    routes.follow().await;
    routes.follow().await;
    assert_eq!(asked_for(&fake), ["orch-o1-j5-r"]);
    service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}
