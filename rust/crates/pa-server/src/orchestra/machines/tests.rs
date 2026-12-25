//! F8 with a pretended fleet and a real repository whose origin is a folder. No machine, no
//! network.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pa_orchestra::contract::machines::{MachineState, WorkState};
use pa_orchestra::wire::Orchestra;
use serde_json::{Value, json};

use super::cloud::{Cloud, Fleet, push, push_command};
use crate::orchestra::feature::Task;

pub(super) fn held<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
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

pub(in crate::orchestra) fn git(dir: &Path, args: &[&str]) -> String {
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
pub(super) fn project() -> (PathBuf, PathBuf, Orchestra) {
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
    let repo = plan.repo.replace('\\', "/");
    assert!(repo.ends_with("/sporto") && repo.contains("pa-server-machines-"));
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
    // What the machine pushes back was in the list the user read.
    assert_eq!(
        plan.back,
        format!("cloud/danh3-{}", args[2].as_str().unwrap())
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
async fn a_remote_that_pushes_to_several_places_is_refused() {
    let (root, origin, orchestra) = project();
    let (_, cloud) = cloud();
    let other = root.join("other.git");
    for address in [&origin, &other] {
        git(
            Path::new(&orchestra.folder),
            &[
                "remote",
                "set-url",
                "--add",
                "--push",
                "origin",
                address.to_str().unwrap(),
            ],
        );
    }
    let refused = cloud.plan(&orchestra, "danh3", "x").await;
    assert!(refused.unwrap_err().contains("nhiều nơi"));
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn commits_on_main_are_refused_however_its_name_is_written() {
    let (root, _, orchestra) = project();
    let (_, cloud) = cloud();
    let work = Path::new(&orchestra.folder);
    git(work, &["checkout", "-q", "main"]);
    git(work, &["commit", "-qm", "on main", "--allow-empty"]);
    // Where file names ignore case this is the same branch; elsewhere there is none.
    git(work, &["symbolic-ref", "HEAD", "refs/heads/Main"]);
    assert!(cloud.plan(&orchestra, "danh3", "x").await.is_err());
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn the_users_push_settings_add_nothing_to_what_was_confirmed() {
    let (root, origin, orchestra) = project();
    let (_, cloud) = cloud();
    let work = Path::new(&orchestra.folder);
    git(work, &["tag", "-am", "secret", "v-next"]);
    git(work, &["config", "push.followTags", "true"]);
    // Would push the submodules instead of the branch.
    git(work, &["config", "push.recurseSubmodules", "only"]);
    let plan = cloud.plan(&orchestra, "danh3", "x").await.unwrap();
    cloud.give(&orchestra, &plan.plan_id).await.unwrap();
    assert_ne!(git(&origin, &["branch", "--list", "fix/roster"]), "");
    assert_eq!(git(&origin, &["tag", "--list"]), "");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_push_reads_the_project_whatever_repository_the_app_was_started_in() {
    let command = push_command(Path::new("x"), "abc", "b");
    for name in ["GIT_DIR", "GIT_WORK_TREE"] {
        let mut all = command.as_std().get_envs();
        assert!(
            all.any(|(key, value)| key == name && value.is_none()),
            "{name}"
        );
    }
}

#[tokio::test]
async fn a_push_past_its_limit_leaves_nothing_running() {
    let (root, _, orchestra) = project();
    let work = Path::new(&orchestra.folder);
    let beat = work.join("beat");
    let hook = work.join(".git/hooks/pre-push");
    // Bounded, so that a failure of this test ends too.
    let text =
        "#!/bin/sh\nn=0\nwhile [ $n -lt 150 ]; do echo x >> beat; n=$((n+1)); sleep 0.1; done\n";
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, text).unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let pushed = push(work, "HEAD", "fix/roster", Duration::from_secs(4)).await;
    assert!(pushed.is_err());
    let size = || std::fs::metadata(&beat).map_or(0, |file| file.len());
    assert!(size() > 0, "the hook ran");
    tokio::time::sleep(Duration::from_secs(1)).await;
    let stopped = size();
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(size(), stopped, "the hook still runs");
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn a_text_is_counted_as_the_fleet_counts_it() {
    let (root, _, orchestra) = project();
    let (_, cloud) = cloud();
    // Each is one character and two UTF-16 units.
    for (count, fits) in [(9_000, true), (9_001, false)] {
        let plan = cloud.plan(&orchestra, "danh3", &"😀".repeat(count)).await;
        assert_eq!(plan.is_ok(), fits, "{count}");
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn given_work_keeps_the_feature_until_it_ended_or_failed() {
    let (root, _, orchestra) = project();
    let (fake, cloud) = cloud();
    assert!(!cloud.busy());
    let plan = cloud.plan(&orchestra, "danh3", "x").await.unwrap();
    assert!(!cloud.busy(), "nothing given yet");
    cloud.give(&orchestra, &plan.plan_id).await.unwrap();
    assert!(cloud.busy(), "a page that reloads must find it again");
    *held(&fake.listing) = listing(&json!([]), 0);
    cloud.work("o1").await;
    assert!(cloud.busy(), "asleep is not ended");
    *held(&fake.listing) = listing(&json!([]), u64::MAX);
    cloud.work("o1").await;
    assert!(!cloud.busy());

    let plan = cloud.plan(&orchestra, "danh3", "x").await.unwrap();
    std::fs::rename(root.join("sporto.git"), root.join("away.git")).unwrap();
    assert!(cloud.give(&orchestra, &plan.plan_id).await.is_err());
    assert!(!cloud.busy(), "it failed");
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

#[tokio::test]
async fn github_is_ready_only_when_the_origin_answers() {
    let (root, origin, orchestra) = project();
    let folder = Path::new(&orchestra.folder);
    assert!(super::cloud::reachable(folder).await);
    std::fs::remove_dir_all(origin).unwrap();
    assert!(!super::cloud::reachable(folder).await);
    std::fs::remove_dir_all(root).unwrap();
}
