//! F8 with a pretended fleet and a real repository whose origin is a folder. No machine, no
//! network.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use pa_orchestra::contract::machines::{MachineState, WorkState};
use pa_orchestra::wire::Orchestra;
use serde_json::{Value, json};

use super::cloud::{Cloud, Fleet};
use crate::orchestra::feature::Task;

fn held<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Default)]
struct Fake {
    calls: Mutex<Vec<(String, Value)>>,
    listing: Mutex<Value>,
    asking: Mutex<Value>,
}

impl Fake {
    fn names(&self) -> Vec<String> {
        let calls = self
            .calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        calls.iter().map(|(name, _)| name.clone()).collect()
    }
}

impl Fleet for Arc<Fake> {
    fn call(&self, method: &'static str, args: Value) -> Task<Result<Value, String>> {
        let lock = std::sync::PoisonError::into_inner;
        self.calls
            .lock()
            .unwrap_or_else(lock)
            .push((method.to_owned(), args.clone()));
        let answer = match method {
            "readRunningTmux" => held(&self.listing).clone(),
            "peekAsking" => held(&self.asking).clone(),
            _ => args[2].clone(),
        };
        Box::pin(async move { Ok(answer) })
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let done = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .output()
        .unwrap();
    assert!(done.status.success(), "git {args:?}: {done:?}");
    String::from_utf8_lossy(&done.stdout).trim().to_owned()
}

/// A project on `fix/roster`, one commit and one loose file ahead of its origin.
fn project() -> (PathBuf, PathBuf, Orchestra) {
    let id = pa_os::system::random_uuid().unwrap();
    let root = std::env::temp_dir().join(format!("pa-server-machines-{id}"));
    let (origin, work) = (root.join("sporto.git"), root.join("work"));
    std::fs::create_dir_all(&origin).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    git(&origin, &["init", "-q", "--bare"]);
    git(&work, &["init", "-q", "-b", "main"]);
    git(
        &work,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    git(&work, &["commit", "-qm", "start", "--allow-empty"]);
    git(&work, &["push", "-q", "origin", "main"]);
    git(&work, &["checkout", "-qb", "fix/roster"]);
    git(&work, &["commit", "-qm", "more", "--allow-empty"]);
    std::fs::write(work.join("loose.txt"), "x").unwrap();
    let orchestra = serde_json::from_value(json!({ "id": "o1", "name": "Cáo", "folder": work,
        "look": 0, "state": "idle", "jobs": [], "chat": [] }))
    .unwrap();
    (root, origin, orchestra)
}

fn cloud() -> (Arc<Fake>, Cloud) {
    let fake = Arc::new(Fake::default());
    let cloud = Cloud::new(Box::new(Arc::clone(&fake)));
    (fake, cloud)
}

fn listing(tmux: &Value, received: u64) -> Value {
    json!({ "now": 5, "machines": [
        { "agent_id": "danh3", "received_at": received, "tmux": tmux },
        { "agent_id": "danh4", "received_at": 0, "tmux": [] } ] })
}

#[tokio::test]
async fn machines_are_listed_without_waking_one_and_an_empty_list_says_why() {
    let (fake, cloud) = cloud();
    *held(&fake.listing) = listing(&json!([{ "name": "a" }]), 7);
    let shown = cloud.machines().await;
    let seen: Vec<_> = shown
        .machines
        .iter()
        .map(|m| (m.machine.as_str(), m.state, m.sessions))
        .collect();
    assert_eq!(
        seen,
        [
            ("danh3", MachineState::Awake, 1),
            ("danh4", MachineState::Asleep, 0)
        ]
    );
    assert_eq!(shown.trouble, None);
    *held(&fake.listing) = json!({ "machines": [] });
    assert!(cloud.machines().await.trouble.is_some());
    assert_eq!(fake.names(), ["readRunningTmux", "readRunningTmux"]);
}

#[tokio::test]
async fn nothing_leaves_before_the_yes_and_the_yes_sends_exactly_the_plan_once() {
    let (root, origin, orchestra) = project();
    let (fake, cloud) = cloud();
    let plan = cloud
        .plan(&orchestra, "danh3", "Chạy hết test")
        .await
        .unwrap();
    assert_eq!(
        (plan.machine.as_str(), plan.branch.as_str()),
        ("danh3", "fix/roster")
    );
    // The whole address is shown, so the user sees where the commits would go.
    assert!(plan.repo.ends_with("/sporto") && plan.repo.contains("pa-server-machines-"));
    assert_eq!((plan.commits, plan.uncommitted), (1, 1));
    assert_eq!(fake.names(), Vec::<String>::new());
    assert_eq!(git(&origin, &["branch", "--list", "fix/roster"]), "");

    cloud.give(&orchestra, &plan.plan_id).await.unwrap();
    let head = git(Path::new(&orchestra.folder), &["rev-parse", "HEAD"]);
    assert_eq!(git(&origin, &["rev-parse", "fix/roster"]), head);
    let calls = held(&fake.calls).clone();
    let (name, args) = &calls[0];
    assert_eq!(name, "createTask");
    assert_eq!(
        (&args[0], &args[1], &args[4]),
        (&json!("danh3"), &json!("sporto"), &json!("claude"))
    );
    let prompt = args[3].as_str().unwrap();
    assert!(
        prompt.contains("git merge --no-edit origin/fix/roster")
            && prompt.ends_with("Chạy hết test")
    );
    assert!(
        cloud.give(&orchestra, &plan.plan_id).await.is_err(),
        "one use"
    );
    assert_eq!(fake.names().len(), 1);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn a_plan_is_refused_when_it_cannot_be_what_the_user_read() {
    let (root, _, orchestra) = project();
    let (fake, cloud) = cloud();
    let work = PathBuf::from(&orchestra.folder);
    for (machine, text) in [("danh3; rm", "x"), ("danh3", "  ")] {
        assert!(
            cloud.plan(&orchestra, machine, text).await.is_err(),
            "{machine} {text}"
        );
    }
    let plan = cloud.plan(&orchestra, "danh3", "x").await.unwrap();
    git(&work, &["commit", "-qm", "later", "--allow-empty"]);
    assert!(
        cloud.give(&orchestra, &plan.plan_id).await.is_err(),
        "moved since"
    );
    // Its own commits would have to go straight to main.
    git(&work, &["checkout", "-q", "main"]);
    git(&work, &["commit", "-qm", "on main", "--allow-empty"]);
    assert!(cloud.plan(&orchestra, "danh3", "x").await.is_err());
    assert_eq!(fake.names(), Vec::<String>::new());
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn given_work_is_followed_until_its_session_is_gone() {
    let (root, _, orchestra) = project();
    let (fake, cloud) = cloud();
    assert_eq!(cloud.work("o1").await, None);
    let plan = cloud.plan(&orchestra, "danh3", "x").await.unwrap();
    cloud.give(&orchestra, &plan.plan_id).await.unwrap();
    let slug = held(&fake.calls)[0].1[2].as_str().unwrap().to_owned();
    let state = |work: Option<pa_orchestra::contract::machines::Work>| {
        let work = work.unwrap();
        (work.state, work.question)
    };
    *held(&fake.listing) = listing(&json!([]), 0);
    assert_eq!(state(cloud.work("o1").await), (WorkState::Unknown, None));
    *held(&fake.listing) = listing(&json!([{ "name": slug }]), 7);
    *held(&fake.asking) = json!({});
    assert_eq!(state(cloud.work("o1").await), (WorkState::Running, None));
    *held(&fake.asking) = json!({ slug.clone(): "Chạy tiếp?" });
    assert_eq!(
        state(cloud.work("o1").await),
        (WorkState::Asking, Some("Chạy tiếp?".to_owned()))
    );
    *held(&fake.listing) = listing(&json!([]), 7);
    assert_eq!(
        state(cloud.work("o1").await).0,
        WorkState::Asking,
        "an older listing"
    );
    *held(&fake.listing) = listing(&json!([]), u64::MAX);
    assert_eq!(state(cloud.work("o1").await), (WorkState::Ended, None));
    assert!(!fake.names().contains(&"wakeMachine".to_owned()));
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn a_remote_that_changed_since_the_plan_gets_nothing() {
    let (root, _, orchestra) = project();
    let (fake, cloud) = cloud();
    let plan = cloud.plan(&orchestra, "danh3", "x").await.unwrap();
    let other = root.join("other/sporto.git");
    std::fs::create_dir_all(&other).unwrap();
    git(&other, &["init", "-q", "--bare"]);
    let work = Path::new(&orchestra.folder);
    git(
        work,
        &["config", "remote.origin.pushurl", other.to_str().unwrap()],
    );
    assert!(cloud.give(&orchestra, &plan.plan_id).await.is_err());
    assert_eq!(git(&other, &["branch", "--list"]), "");
    assert_eq!(fake.names(), Vec::<String>::new());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_address_is_shown_without_its_login() {
    for (address, shown) in [
        ("https://tok:x@github.com/o/r.git", "github.com/o/r"),
        ("git@github.com:o/r.git", "github.com:o/r"),
        ("ssh://git@host:22/o/r", "host:22/o/r"),
        ("https://host/o/r.git?token=x", "host/o/r"),
    ] {
        assert_eq!(super::cloud::shown(address), shown, "{address}");
    }
}
