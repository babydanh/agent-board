//! The remote parts with a pretended fleet and a real repository.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use pa_orchestra::contract::route::Slot;
use pa_orchestra::wire::JobState;
use serde_json::{Value, json};

use super::cloud::{Fleet, mark};
use super::parts::{Part, Parts, Stage, Wanted};
use super::tests::{git, held, project};
use crate::orchestra::feature::Task;

/// A machine and its sessions; `None` for one that says nothing.
type Machine = (&'static str, Option<Vec<String>>);

#[derive(Default)]
struct Fake {
    calls: Mutex<Vec<(&'static str, Value)>>,
    machines: Mutex<Vec<Machine>>,
    /// `createTask` fails with this, after starting the session when the flag is set.
    refuses: Mutex<Option<(&'static str, bool)>>,
    /// The transcript on the machine.
    text: Mutex<String>,
    /// The session said `cloud-xong`.
    finished: Mutex<bool>,
    /// The session cannot be closed.
    stuck: Mutex<bool>,
}

impl Fake {
    fn count(&self, name: &str) -> usize {
        held(&self.calls).iter().filter(|(n, _)| *n == name).count()
    }
}

impl Fleet for Arc<Fake> {
    fn call(&self, method: &'static str, args: Value) -> Task<Result<Value, String>> {
        held(&self.calls).push((method, args.clone()));
        let answer = match method {
            "readRunningTmux" => {
                let list: Vec<Value> = held(&self.machines)
                    .iter()
                    .map(|(name, sessions)| {
                        let tmux: Vec<Value> = sessions
                            .iter()
                            .flatten()
                            .map(|slug| json!({ "name": slug }))
                            .collect();
                        let at = if sessions.is_some() { 9e15 } else { 0.0 };
                        json!({ "agent_id": name, "received_at": at, "tmux": tmux })
                    })
                    .collect();
                Ok(json!({ "machines": list }))
            }
            "createTask" => {
                let refused = *held(&self.refuses);
                if refused.is_none_or(|(_, started)| started) {
                    let mut machines = held(&self.machines);
                    let there = machines.iter_mut().find(|(name, _)| args[0] == *name);
                    if let Some((_, Some(sessions))) = there {
                        sessions.push(args[2].as_str().unwrap().to_owned());
                    }
                }
                refused.map_or(Ok(Value::Null), |(why, _)| Err(why.to_owned()))
            }
            "tailTask" => {
                let text = held(&self.text).clone();
                let from = usize::try_from(args[2].as_u64().unwrap())
                    .unwrap()
                    .min(text.len());
                let status = if *held(&self.finished) {
                    "xong"
                } else {
                    "dang-lam"
                };
                Ok(json!({ "from": from, "text": &text[from..], "status": status }))
            }
            "stopTask" if *held(&self.stuck) => Err("Không tắt được".to_owned()),
            "cleanTask" => Err("Con file chua commit".to_owned()),
            _ => Ok(Value::Null),
        };
        Box::pin(async move { answer })
    }
}

struct Lab {
    root: PathBuf,
    origin: PathBuf,
    fake: Arc<Fake>,
    parts: Parts,
    work: PathBuf,
}

impl Lab {
    fn new(jobs: &[&str]) -> Self {
        let (root, origin, orchestra) = project();
        let work = PathBuf::from(&orchestra.folder);
        let fake = Arc::new(Fake::default());
        *held(&fake.machines) = vec![("danh3", Some(Vec::new())), ("danh4", Some(Vec::new()))];
        let parts = Parts::new(root.join("remote.json"));
        let head = git(&work, &["rev-parse", "HEAD"]);
        let origin_mark = mark(&git(&work, &["remote", "get-url", "--push", "origin"]));
        let part = |job: &&str| Part {
            orchestra: "o1".to_owned(),
            job_ids: vec![(*job).to_owned()],
            machine: "danh3".to_owned(),
            dir: work.clone(),
            repo: "sporto".to_owned(),
            head: head.clone(),
            origin: origin_mark.clone(),
            branch: format!("orch/{job}"),
            slug: format!("orch-o1-{job}"),
            engine: "claude".to_owned(),
            text: "Chạy test".to_owned(),
            stage: Stage::Waiting,
            since: 0.0,
            offset: 0,
            reachable: false,
        };
        parts.add(jobs.iter().map(part).collect());
        Self {
            root,
            origin,
            fake,
            parts,
            work,
        }
    }

    async fn poll(&self, slots: &[Slot]) -> Vec<(String, JobState, String)> {
        self.poll_wanting(slots, Wanted::Go).await
    }

    async fn poll_wanting(&self, slots: &[Slot], wish: Wanted) -> Vec<(String, JobState, String)> {
        let slots = || slots.to_vec();
        let updates = self.parts.poll(&self.fake, &slots, &|_, _| wish).await;
        updates
            .into_iter()
            .map(|u| (u.job_ids[0].clone(), u.state, u.machine))
            .collect()
    }

    fn pushed(&self) -> String {
        git(&self.origin, &["for-each-ref", "--format=%(refname:short)"])
    }

    fn end(self) {
        assert!(self.work.starts_with(&self.root));
        std::fs::remove_dir_all(self.root).unwrap();
    }
}

fn slot(machine: &str, on: bool, limit: u32) -> Slot {
    Slot {
        machine: machine.to_owned(),
        on,
        limit,
    }
}

fn run(job: &str, state: JobState, machine: &str) -> (String, JobState, String) {
    (job.to_owned(), state, machine.to_owned())
}

#[tokio::test]
async fn exactly_the_named_branches_are_pushed_and_main_is_not_touched() {
    let lab = Lab::new(&["j1", "j2"]);
    let main = git(&lab.origin, &["rev-parse", "main"]);
    let updates = lab.poll(&[]).await;
    assert_eq!(
        updates,
        [
            run("j1", JobState::Run, "danh3"),
            run("j2", JobState::Run, "danh3")
        ]
    );
    assert_eq!(lab.pushed(), "main\norch/j1\norch/j2");
    assert_eq!(git(&lab.origin, &["rev-parse", "main"]), main);
    assert_eq!(lab.fake.count("createTask"), 2);
    lab.end();
}

#[tokio::test]
async fn a_restart_keeps_the_parts_and_the_text_goes_on_where_it_stopped() {
    let lab = Lab::new(&["j1"]);
    lab.poll(&[]).await;
    let line = |text: &str| {
        json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": text }] } })
            .to_string()
    };
    // The second line is cut in the middle.
    let second = line("hai");
    *held(&lab.fake.text) = format!("{}\n{}", line("một"), &second[..10]);
    let said = lab
        .parts
        .poll(&lab.fake, &Vec::new, &|_, _| Wanted::Go)
        .await;
    assert_eq!(said[0].lines, ["một"]);
    let again = Parts::new(lab.root.join("remote.json"));
    let mut before = lab.parts.all();
    before[0].reachable = false;
    assert_eq!(again.all(), before);
    *held(&lab.fake.text) = format!("{}\n{second}\n", line("một"));
    let said = again.poll(&lab.fake, &Vec::new, &|_, _| Wanted::Go).await;
    assert_eq!(said[0].lines, ["hai"]);
    assert_eq!(lab.fake.count("createTask"), 1, "not started a second time");
    lab.end();
}

#[tokio::test]
async fn a_timeout_after_the_session_started_is_no_failure_and_a_real_one_is() {
    let lab = Lab::new(&["j1"]);
    *held(&lab.fake.refuses) = Some(("Quá thời gian", true));
    assert_eq!(lab.poll(&[]).await, [run("j1", JobState::Run, "danh3")]);
    lab.end();
    let lab = Lab::new(&["j1"]);
    *held(&lab.fake.refuses) = Some(("Máy chưa clone", false));
    assert_eq!(lab.poll(&[]).await, [run("j1", JobState::Failed, "danh3")]);
    lab.end();
}

#[tokio::test]
async fn a_machine_switched_off_finishes_what_runs_and_the_waiting_one_moves() {
    let lab = Lab::new(&["j1", "j2"]);
    let one = [slot("danh3", true, 1)];
    assert_eq!(lab.poll(&one).await[1], run("j2", JobState::Wait, "danh3"));
    let off = [slot("danh3", false, 1)];
    assert_eq!(
        lab.poll(&off).await,
        [
            run("j1", JobState::Run, "danh3"),
            run("j2", JobState::Wait, "danh4")
        ]
    );
    assert_eq!(lab.poll(&off).await[1], run("j2", JobState::Run, "danh4"));
    lab.end();
}

#[tokio::test]
async fn a_silent_machine_is_unknown_and_a_part_is_done_when_the_session_says_so() {
    let lab = Lab::new(&["j1"]);
    lab.poll(&[]).await;
    held(&lab.fake.machines)[0].1 = None;
    assert_eq!(lab.poll(&[]).await, [run("j1", JobState::Run, "danh3")]);
    assert!(lab.parts.busy());
    // The session stays open after its work: its note says it is over.
    held(&lab.fake.machines)[0].1 = Some(vec!["orch-o1-j1".to_owned()]);
    *held(&lab.fake.finished) = true;
    assert_eq!(lab.poll(&[]).await, [run("j1", JobState::Done, "danh3")]);
    assert!(!lab.parts.busy());
    lab.end();
}

#[tokio::test]
async fn a_session_that_is_gone_without_saying_so_has_failed() {
    let lab = Lab::new(&["j1"]);
    lab.poll(&[]).await;
    held(&lab.fake.machines)[0].1 = Some(Vec::new());
    assert_eq!(lab.poll(&[]).await, [run("j1", JobState::Failed, "danh3")]);
    lab.end();
}

#[tokio::test]
async fn a_stopped_part_is_closed_even_when_its_folder_must_stay() {
    let lab = Lab::new(&["j1"]);
    lab.poll(&[]).await;
    *held(&lab.fake.stuck) = true;
    lab.poll_wanting(&[], Wanted::Stop).await;
    assert!(lab.parts.busy(), "asked again: it still runs");
    *held(&lab.fake.stuck) = false;
    lab.poll_wanting(&[], Wanted::Stop).await;
    let calls = held(&lab.fake.calls).clone();
    let clean = calls.iter().find(|(name, _)| *name == "cleanTask").unwrap();
    assert_eq!(clean.1, json!(["danh3", "orch-o1-j1", true]));
    assert!(!lab.parts.busy(), "cleanTask refused: the folder stays");
    lab.poll_wanting(&[], Wanted::Forget).await;
    assert_eq!(lab.parts.all(), []);
    lab.end();
}

#[tokio::test]
async fn a_running_part_nobody_wants_is_closed_before_it_is_forgotten() {
    let lab = Lab::new(&["j1"]);
    lab.poll(&[]).await;
    lab.poll_wanting(&[], Wanted::Forget).await;
    assert_eq!(lab.fake.count("stopTask"), 1);
    assert_eq!(lab.parts.all(), []);
    lab.end();
}

#[tokio::test]
async fn a_failed_part_that_is_wanted_again_starts_under_a_new_name() {
    let lab = Lab::new(&["j1"]);
    *held(&lab.fake.refuses) = Some(("Máy chưa clone", false));
    lab.poll(&[]).await;
    lab.poll_wanting(&[], Wanted::Stop).await;
    assert!(!lab.parts.busy());
    *held(&lab.fake.refuses) = None;
    assert_eq!(lab.poll(&[]).await, [run("j1", JobState::Run, "danh3")]);
    assert_eq!(lab.parts.all()[0].slug, "orch-o1-j1-r");
    lab.poll(&[]).await;
    assert_eq!(
        (lab.parts.all().len(), lab.fake.count("createTask")),
        (1, 2)
    );
    lab.end();
}

#[tokio::test]
async fn only_a_part_that_waits_can_be_moved() {
    let lab = Lab::new(&["j1", "j2"]);
    let one = [slot("danh3", true, 1)];
    lab.poll(&one).await;
    assert!(!lab.parts.move_to("o1", "j1", "danh4"), "it runs");
    assert!(lab.parts.move_to("o1", "j2", "danh4"));
    assert_eq!(lab.poll(&one).await[1], run("j2", JobState::Run, "danh4"));
    lab.end();
}
