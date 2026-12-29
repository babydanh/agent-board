//! The remote parts with a pretended fleet and a real repository.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use pa_orchestra::contract::route::Slot;
use pa_orchestra::wire::JobState;
use serde_json::{Value, json};

use super::cloud::{Fleet, mark};
use super::parts::{Part, Parts, Stage, Tries, Wanted};
use super::tests::{git, held, project};
use crate::orchestra::feature::Task;

/// A machine and its sessions; `None` for one that says nothing.
type Machine = (&'static str, Option<Vec<String>>);

#[derive(Default)]
pub(super) struct Fake {
    pub(super) calls: Mutex<Vec<(&'static str, Value)>>,
    pub(super) machines: Mutex<Vec<Machine>>,
    /// `createTask` fails with this, after starting the session when the flag is set.
    refuses: Mutex<Option<(&'static str, bool)>>,
    /// The transcript on the machine.
    pub(super) text: Mutex<String>,
    /// The session said `cloud-xong`.
    pub(super) finished: Mutex<bool>,
    /// The session cannot be closed.
    stuck: Mutex<bool>,
    /// What `readyTask` says of a machine, by name; an error is a machine that does not answer.
    pub(super) lacks: Mutex<std::collections::BTreeMap<String, Result<String, String>>>,
    /// Names two accounts have.
    twins: Mutex<Vec<String>>,
    /// Why the machine keeps a done task when asked to tidy it.
    keeps: Mutex<Option<&'static str>>,
    /// The machine holds nothing of a task any more.
    emptied: Mutex<bool>,
    /// The machine's `cloud-giao` cannot tidy.
    refuses_tidy: Mutex<bool>,
    /// The most bytes one look at a transcript answers; 0 is all of it.
    pub(super) window: Mutex<usize>,
    /// The agent left its session without saying it is done.
    pub(super) left: Mutex<bool>,
    /// What a session stopped to ask.
    asking: Mutex<Option<&'static str>>,
    /// The list of parts to read when a session is asked for, and what it held then.
    list: Mutex<Option<PathBuf>>,
    at_create: Mutex<String>,
}

impl Fake {
    pub(super) fn count(&self, name: &str) -> usize {
        held(&self.calls).iter().filter(|(n, _)| *n == name).count()
    }
}

impl Fleet for Arc<Fake> {
    fn call(&self, method: &'static str, args: Value) -> Task<Result<Value, String>> {
        held(&self.calls).push((method, args.clone()));
        let answer = match method {
            "doneTask" => {
                let old = held(&self.refuses_tidy).then_some("cloud-giao còn bản cũ");
                let why = old.or(held(&self.keeps).filter(|_| args[2] != ""));
                let kb = if *held(&self.emptied) { 0 } else { 12 };
                Ok(json!({ "done": why.is_none(), "why": why.unwrap_or(""), "kb": kb }))
            }
            "readyTask" => {
                let said = held(&self.lacks).get(args[0].as_str().unwrap()).cloned();
                said.unwrap_or_else(|| Ok(String::new())).map(Value::from)
            }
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
                        let twin = held(&self.twins).iter().any(|one| one == name);
                        json!({ "agent_id": name, "received_at": at, "tmux": tmux, "twin": twin })
                    })
                    .collect();
                Ok(json!({ "machines": list }))
            }
            "createTask" => {
                if let Some(list) = held(&self.list).as_ref() {
                    *held(&self.at_create) = std::fs::read_to_string(list).unwrap_or_default();
                }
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
                } else if *held(&self.left) {
                    "het"
                } else {
                    "dang-lam"
                };
                let window = *held(&self.window);
                let end = if window == 0 {
                    text.len()
                } else {
                    text.len().min(from + window)
                };
                Ok(json!({ "from": from, "text": &text[from..end], "status": status }))
            }
            "stopTask" if *held(&self.stuck) => Err("Không tắt được".to_owned()),
            "stopTask" => {
                for (name, sessions) in held(&self.machines).iter_mut() {
                    if let (true, Some(sessions)) = (args[0] == *name, sessions) {
                        sessions.retain(|slug| args[1] != *slug);
                    }
                }
                Ok(Value::Null)
            }
            "peekAsking" => {
                let asked = *held(&self.asking);
                Ok(asked.map_or(Value::Null, |ask| json!({ "orch-o1-j1": ask })))
            }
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
        let lab = Self {
            root,
            origin,
            fake,
            parts,
            work,
        };
        lab.parts
            .add(jobs.iter().map(|job| lab.part(job)).collect());
        lab
    }

    /// A part of the press for `job`, on danh3.
    fn part(&self, job: &str) -> Part {
        let work = &self.work;
        let origin_mark = mark(&git(work, &["remote", "get-url", "--push", "origin"]));
        Part {
            orchestra: "o1".to_owned(),
            job_ids: vec![job.to_owned()],
            machine: "danh3".to_owned(),
            dir: work.clone(),
            repo: "sporto".to_owned(),
            head: git(work, &["rev-parse", "HEAD"]),
            origin: origin_mark,
            branch: format!("orch/{job}"),
            slug: format!("orch-o1-{job}"),
            engine: "claude".to_owned(),
            text: "Chạy test".to_owned(),
            steps: Vec::new(),
            left_out: Vec::new(),
            stage: Stage::Waiting,
            // What the press listed: the branch sent and the branch the machine sends back.
            model: None,
            listed: vec![format!("orch/{job}"), format!("cloud/danh3-orch-o1-{job}")],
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

    async fn poll(&self, slots: &[Slot]) -> Vec<(String, JobState, String)> {
        self.poll_wanting(slots, Wanted::Go).await
    }

    async fn poll_wanting(&self, slots: &[Slot], wish: Wanted) -> Vec<(String, JobState, String)> {
        let slots = || slots.to_vec();
        let updates = look(&self.parts, &self.fake, &slots, &|_, _| wish).await;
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

/// The two machines of these tests, as a user who switched them on has them.
fn both_on() -> Vec<Slot> {
    vec![slot("danh3", true, 2), slot("danh4", true, 2)]
}

/// One look at every group, and what it told. A switch a test does not set is on.
async fn look(
    parts: &Parts,
    fake: &Arc<Fake>,
    slots: &(dyn Fn() -> Vec<Slot> + Sync),
    wanted: &(dyn Fn(&str, &str) -> Wanted + Sync),
) -> Vec<super::parts::Update> {
    let slots = || {
        let mut all = slots();
        for one in both_on() {
            if !all.iter().any(|slot| slot.machine == one.machine) {
                all.push(one);
            }
        }
        all
    };
    let told = Mutex::new(Vec::new());
    let tell = |update| {
        held(&told).push(update);
        true
    };
    parts.poll(fake, &slots, wanted, &tell).await;
    told.into_inner().unwrap()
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

/// A call that seemed to fail, or a close before the list was saved: the session is there.
#[tokio::test]
async fn a_session_that_runs_already_is_followed_not_made_again() {
    let lab = Lab::new(&["j1"]);
    held(&lab.fake.machines)[0].1 = Some(vec!["orch-o1-j1".to_owned()]);
    let updates = lab.poll(&[]).await;
    assert_eq!(updates, [run("j1", JobState::Run, "danh3")]);
    assert_eq!(lab.fake.count("createTask"), 0);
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
    let said = look(&lab.parts, &lab.fake, &both_on, &|_, _| Wanted::Go).await;
    assert_eq!(said[0].lines, ["một"]);
    let again = Parts::new(lab.root.join("remote.json"));
    let mut before = lab.parts.all();
    before[0].reachable = false;
    assert_eq!(again.all(), before);
    *held(&lab.fake.text) = format!("{}\n{second}\n", line("một"));
    let said = look(&again, &lab.fake, &both_on, &|_, _| Wanted::Go).await;
    assert_eq!(said[0].lines, ["hai"]);
    assert_eq!(lab.fake.count("createTask"), 1, "not started a second time");
    lab.end();
}

/// The command is seen at one look and its end at the next, after a restart of the app.
#[tokio::test]
async fn a_check_that_ran_on_the_machine_is_a_proof_of_its_job() {
    let lab = Lab::new(&[]);
    let mut part = lab.part("j1");
    part.checks = vec![("j1".to_owned(), "node --test".to_owned())];
    lab.parts.add(vec![part]);
    lab.poll(&[]).await;
    let bash = |id: &str, command: &str| {
        json!({ "type": "assistant", "message": { "content": [
            { "type": "tool_use", "id": id, "name": "Bash", "input": { "command": command } }] } })
    };
    let ended = |id: &str, failed: bool, text: &str| {
        json!({ "type": "user", "message": { "content": [
            { "type": "tool_result", "tool_use_id": id, "is_error": failed, "content": text }] } })
    };
    let first = format!(
        "{}\n{}\n",
        bash("b1", "ls"),
        bash("b2", "cd /x/backend && node --test")
    );
    held(&lab.fake.text).clone_from(&first);
    let said = look(&lab.parts, &lab.fake, &both_on, &|_, _| Wanted::Go).await;
    assert_eq!(said[0].proofs, []);
    let again = Parts::new(lab.root.join("remote.json"));
    let ends = [
        ended("b1", false, "a.rs"),
        ended("b2", true, "Exit code 2\n1 hỏng"),
    ];
    *held(&lab.fake.text) = format!("{first}{}\n{}\n", ends[0], ends[1]);
    let said = look(&again, &lab.fake, &both_on, &|_, _| Wanted::Go).await;
    let [(job, proof)] = said[0].proofs.as_slice() else {
        panic!("one proof: {:?}", said[0].proofs);
    };
    assert_eq!((job.as_str(), proof.ok, proof.exit), ("j1", false, Some(2)));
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
    assert_eq!(lab.poll(&off).await[1], run("j2", JobState::Wait, "danh4"));
    assert!(lab.parts.allow("o1", "j2", "cloud/danh4-orch-o1-j2"));
    assert_eq!(lab.poll(&off).await[1], run("j2", JobState::Run, "danh4"));
    lab.end();
}

#[tokio::test]
async fn a_part_waiting_for_a_name_two_accounts_have_moves_and_asks_first() {
    let lab = Lab::new(&["j1"]);
    held(&lab.fake.twins).push("danh3".to_owned());
    assert_eq!(lab.poll(&[]).await, [run("j1", JobState::Wait, "danh4")]);
    assert_eq!(lab.fake.count("createTask"), 0);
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
    assert!(
        calls.iter().all(|(name, _)| *name != "cleanTask"),
        "a stop removes nothing: ignored files would go with the folder"
    );
    assert!(!lab.parts.busy());
    lab.forgotten_once_the_machine_holds_nothing().await;
    lab.end();
}

#[tokio::test]
async fn a_dropped_part_of_a_group_is_not_sent_and_stopping_one_at_work_ends_the_group() {
    let lab = Lab::new(&["j1"]);
    let mut group = lab.parts.all()[0].clone();
    group.job_ids = vec!["j1".to_owned(), "j2".to_owned(), "j3".to_owned()];
    group.steps = group
        .job_ids
        .iter()
        .map(|job| (job.clone(), format!("phần {job}")))
        .collect();
    let parts = Parts::new(lab.root.join("group.json"));
    parts.add(vec![group]);
    let none = Vec::new;
    let drop_one = |_: &str, job: &str| match job {
        "j1" => Wanted::Stop,
        _ => Wanted::Go,
    };
    let said = look(&parts, &lab.fake, &none, &drop_one).await;
    assert_eq!(said[0].job_ids, ["j2", "j3"], "the dropped one did no work");
    let calls = held(&lab.fake.calls).clone();
    let (_, sent) = calls
        .iter()
        .find(|(name, _)| *name == "createTask")
        .unwrap();
    assert_eq!(sent[3], "Chạy test\n1. phần j2\n2. phần j3");
    // The dropped one does not end the session that never had it.
    look(&parts, &lab.fake, &none, &drop_one).await;
    assert_eq!(lab.fake.count("stopTask"), 0);
    // Asked for again while the others run: not reported with them.
    let said = look(&parts, &lab.fake, &none, &|_, _| Wanted::Go).await;
    assert_eq!(said[0].job_ids, ["j2", "j3"]);
    // One stopped and brought home before the next look.
    let drop_two = |_: &str, job: &str| match job {
        "j2" => Wanted::Forget,
        _ => Wanted::Go,
    };
    let said = look(&parts, &lab.fake, &none, &drop_two).await;
    assert_eq!(lab.fake.count("stopTask"), 1);
    assert_eq!(said[0].state, JobState::Stopped);
    lab.end();
}

#[tokio::test]
async fn an_end_that_nobody_took_is_looked_at_again() {
    let lab = Lab::new(&["j1"]);
    lab.poll(&[]).await;
    *held(&lab.fake.finished) = true;
    // The app is closing: the conductor takes nothing any more.
    let refused = |_| false;
    lab.parts
        .poll(&lab.fake, &both_on, &|_, _| Wanted::Go, &refused)
        .await;
    assert_eq!(lab.poll(&[]).await, [run("j1", JobState::Done, "danh3")]);
    lab.end();
}

#[tokio::test]
async fn a_part_of_a_removed_conductor_is_closed_once_and_gives_its_place_back() {
    let lab = Lab::new(&["j1"]);
    lab.poll(&[]).await;
    // A conductor that is gone takes nothing.
    let refused = |_| false;
    let gone = |_: &str, _: &str| Wanted::Forget;
    lab.parts.poll(&lab.fake, &both_on, &gone, &refused).await;
    assert_eq!(lab.fake.count("stopTask"), 1);
    lab.forgotten_once_the_machine_holds_nothing().await;
    lab.end();
}

#[tokio::test]
async fn a_running_part_nobody_wants_is_closed_before_it_is_forgotten() {
    let lab = Lab::new(&["j1"]);
    lab.poll(&[]).await;
    lab.poll_wanting(&[], Wanted::Forget).await;
    assert_eq!(lab.fake.count("stopTask"), 1);
    lab.forgotten_once_the_machine_holds_nothing().await;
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
    assert_eq!(lab.poll(&[]).await, [run("j1", JobState::Wait, "danh3")]);
    assert!(lab.parts.allow("o1", "j1", "cloud/danh3-orch-o1-j1-r"));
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
    assert!(lab.parts.allow("o1", "j2", "cloud/danh4-orch-o1-j2"));
    assert_eq!(lab.poll(&one).await[1], run("j2", JobState::Run, "danh4"));
    lab.end();
}

/// What the last look asked the user to agree to.
async fn asked(lab: &Lab, slots: &[Slot]) -> Option<String> {
    let slots = || slots.to_vec();
    let updates = look(&lab.parts, &lab.fake, &slots, &|_, _| Wanted::Go).await;
    updates.into_iter().find_map(|update| update.consent)
}

#[tokio::test]
async fn a_moved_part_pushes_nothing_until_its_new_branch_is_agreed_to() {
    let lab = Lab::new(&["j1"]);
    assert!(lab.parts.move_to("o1", "j1", "danh4"));
    for _ in 0..2 {
        let branch = asked(&lab, &[]).await;
        assert_eq!(branch.as_deref(), Some("cloud/danh4-orch-o1-j1"));
    }
    assert_eq!(lab.pushed(), "main", "the press never listed that branch");
    assert_eq!(lab.fake.count("createTask"), 0);
    // A yes to another name is no yes to this one.
    assert!(!lab.parts.allow("o1", "j1", "cloud/danh3-orch-o1-j1"));
    assert!(lab.parts.allow("o1", "j1", "cloud/danh4-orch-o1-j1"));
    assert_eq!(asked(&lab, &[]).await, None);
    assert_eq!(lab.pushed(), "main\norch/j1");
    lab.end();
}

#[tokio::test]
async fn a_revived_part_starts_nothing_until_its_r_branch_is_agreed_to_over_a_restart() {
    let mut lab = Lab::new(&["j1"]);
    *held(&lab.fake.refuses) = Some(("Máy chưa clone", false));
    lab.poll(&[]).await;
    lab.poll_wanting(&[], Wanted::Stop).await;
    *held(&lab.fake.refuses) = None;
    assert_eq!(
        asked(&lab, &[]).await.as_deref(),
        Some("cloud/danh3-orch-o1-j1-r")
    );
    lab.parts = Parts::new(lab.root.join("remote.json"));
    assert_eq!(
        asked(&lab, &[]).await.as_deref(),
        Some("cloud/danh3-orch-o1-j1-r")
    );
    assert_eq!(
        lab.fake.count("createTask"),
        1,
        "only the one that was refused"
    );
    lab.end();
}

#[tokio::test]
async fn a_part_recorded_before_branches_were_listed_asks_first() {
    let lab = Lab::new(&["j1"]);
    let mut old = lab.parts.all()[0].clone();
    old.listed = Vec::new();
    let parts = Parts::new(lab.root.join("old.json"));
    parts.add(vec![old]);
    // Both branches, one question.
    let both = "orch/j1, cloud/danh3-orch-o1-j1";
    let said = look(&parts, &lab.fake, &both_on, &|_, _| Wanted::Go).await;
    assert_eq!(said[0].consent.as_deref(), Some(both));
    assert_eq!(lab.pushed(), "main");
    assert!(!parts.allow("o1", "j1", "orch/j1"), "a yes to one of them");
    assert!(parts.allow("o1", "j1", both));
    look(&parts, &lab.fake, &both_on, &|_, _| Wanted::Go).await;
    assert_eq!(lab.pushed(), "main\norch/j1");
    lab.end();
}

#[tokio::test]
async fn a_part_on_a_lost_machine_moves_when_asked_and_the_old_session_is_closed_later() {
    let lab = Lab::new(&["j1"]);
    lab.poll(&[]).await;
    held(&lab.fake.machines)[0].1 = None;
    lab.poll(&[]).await;
    assert!(lab.parts.move_to("o1", "j1", "danh4"), "nobody knows");
    // The new branch was in no press.
    let branch = "cloud/danh4-orch-o1-j1-r";
    assert_eq!(asked(&lab, &[]).await.as_deref(), Some(branch));
    assert_eq!(lab.fake.count("createTask"), 1);
    assert!(lab.parts.allow("o1", "j1", branch));
    assert_eq!(lab.poll(&[]).await, [run("j1", JobState::Run, "danh4")]);
    assert_eq!(lab.fake.count("stopTask"), 0, "still silent");
    // It is back: what it was doing there is closed, once, also after a restart.
    held(&lab.fake.machines)[0].1 = Some(vec!["orch-o1-j1".to_owned()]);
    let again = Parts::new(lab.root.join("remote.json"));
    for _ in 0..2 {
        look(&again, &lab.fake, &both_on, &|_, _| Wanted::Go).await;
    }
    let calls = held(&lab.fake.calls).clone();
    let stopped: Vec<&Value> = calls
        .iter()
        .filter(|(name, _)| *name == "stopTask")
        .map(|(_, args)| args)
        .collect();
    assert_eq!(stopped, [&json!(["danh3", "orch-o1-j1"])]);
    lab.end();
}

#[tokio::test]
async fn a_forgotten_part_stays_until_the_session_left_behind_is_closed() {
    let lab = Lab::new(&["j1"]);
    lab.poll(&[]).await;
    held(&lab.fake.machines)[0].1 = None;
    lab.poll(&[]).await;
    assert!(lab.parts.move_to("o1", "j1", "danh4"));
    lab.poll_wanting(&[], Wanted::Forget).await;
    assert!(lab.parts.busy(), "a session may still run on danh3");
    held(&lab.fake.machines)[0].1 = Some(Vec::new());
    lab.poll_wanting(&[], Wanted::Forget).await;
    assert_eq!(lab.fake.count("stopTask"), 1);
    lab.forgotten_once_the_machine_holds_nothing().await;
    lab.end();
}

impl Lab {
    /// The machine does its part and pushes it back, then says it is done.
    async fn done_elsewhere(&self, job: &str) -> String {
        self.poll(&[]).await;
        let clone = self.root.join(format!("machine-{job}"));
        git(
            &self.root,
            &[
                "clone",
                "-q",
                self.origin.to_str().unwrap(),
                clone.to_str().unwrap(),
            ],
        );
        git(&clone, &["checkout", "-q", &format!("orch/{job}")]);
        git(&clone, &["commit", "-qm", "work", "--allow-empty"]);
        let back = format!("HEAD:refs/heads/cloud/danh3-orch-o1-{job}");
        git(&clone, &["push", "-q", "origin", &back]);
        *held(&self.fake.finished) = true;
        git(&clone, &["rev-parse", "HEAD"])
    }

    fn merge_here(&self, job: &str) {
        let back = format!("cloud/danh3-orch-o1-{job}");
        git(&self.work, &["fetch", "-q", "origin", &back]);
        git(&self.work, &["merge", "-q", "--no-edit", "FETCH_HEAD"]);
    }

    /// Work that was stopped is listed while its folder is there, over restarts too.
    async fn forgotten_once_the_machine_holds_nothing(&self) {
        self.tidy().await;
        assert_eq!(self.whys(), ["Đã dừng"]);
        // Asked again at the next start of the app: the user tidied it by hand meanwhile.
        *held(&self.fake.emptied) = true;
        let parts = Parts::new(self.root.join("remote.json"));
        let gone = |_: &str, _: &str| Wanted::Forget;
        parts.poll(&self.fake, &both_on, &gone, &|_| true).await;
        assert_eq!(parts.all(), []);
    }

    /// One look, with the job done as the conductor then holds it.
    async fn tidy(&self) -> usize {
        let wanted = |_: &str, _: &str| Wanted::Forget;
        self.parts
            .poll(&self.fake, &both_on, &wanted, &|_| true)
            .await
            .len()
    }

    /// The commits `doneTask` was given.
    fn asked_to_tidy(&self) -> Vec<String> {
        let calls = held(&self.fake.calls);
        let tidy = calls.iter().filter(|(name, _)| *name == "doneTask");
        tidy.map(|(_, args)| args[2].as_str().unwrap().to_owned())
            .collect()
    }

    fn whys(&self) -> Vec<String> {
        self.parts.kept().into_iter().map(|kept| kept.why).collect()
    }
}

#[tokio::test]
async fn what_came_home_and_was_merged_is_tidied_once() {
    let lab = Lab::new(&["j1"]);
    let tip = lab.done_elsewhere("j1").await;
    lab.poll(&[]).await;
    assert_eq!(
        lab.asked_to_tidy(),
        [""],
        "only the size is asked before the merge"
    );
    assert_eq!(lab.parts.kept()[0].kb, 12);
    assert!(lab.whys()[0].starts_with("Chưa gộp"), "{:?}", lab.whys());
    lab.merge_here("j1");
    let (first, second) = tokio::join!(lab.tidy(), lab.tidy());
    assert_eq!(first + second, 1);
    assert_eq!(lab.asked_to_tidy(), [String::new(), tip]);
    assert_eq!(lab.pushed(), "main");
    assert_eq!(lab.parts.all(), []);
    lab.end();
}

/// A review or a look into something makes no commit and pushes nothing back.
#[tokio::test]
async fn work_that_made_no_commit_is_tidied_at_the_commit_it_was_sent() {
    let lab = Lab::new(&["j1"]);
    lab.poll(&[]).await;
    *held(&lab.fake.finished) = true;
    lab.poll(&[]).await;
    let sent = git(&lab.work, &["rev-parse", "HEAD"]);
    for _ in 0..2 {
        lab.tidy().await;
    }
    assert_eq!(lab.asked_to_tidy().last(), Some(&sent));
    assert_eq!(lab.pushed(), "main");
    assert_eq!(lab.parts.all(), []);
    lab.end();
}

#[tokio::test]
async fn a_sleeping_machine_is_tidied_when_it_is_back_even_after_a_restart() {
    let mut lab = Lab::new(&["j1"]);
    lab.done_elsewhere("j1").await;
    lab.poll(&[]).await;
    lab.merge_here("j1");
    held(&lab.fake.machines)[0].1 = None;
    assert_eq!(lab.tidy().await, 0);
    assert_eq!(lab.asked_to_tidy(), [""]);
    lab.parts = Parts::new(lab.root.join("remote.json"));
    held(&lab.fake.machines)[0].1 = Some(Vec::new());
    assert_eq!(lab.tidy().await, 1);
    assert_eq!(lab.pushed(), "main");
    lab.end();
}

#[tokio::test]
async fn what_the_machine_keeps_stays_on_origin_and_is_listed_with_why_and_size() {
    let lab = Lab::new(&["j1"]);
    lab.done_elsewhere("j1").await;
    lab.poll(&[]).await;
    lab.merge_here("j1");
    *held(&lab.fake.keeps) = Some("con file chua commit");
    assert_eq!(lab.tidy().await, 0);
    let kept = lab.parts.kept();
    assert_eq!((kept[0].machine.as_str(), kept[0].kb), ("danh3", 12));
    assert!(
        kept[0].why.ends_with("con file chua commit"),
        "{}",
        kept[0].why
    );
    assert_eq!(lab.pushed(), "cloud/danh3-orch-o1-j1\nmain\norch/j1");
    lab.end();
}

#[tokio::test]
async fn a_branch_that_moved_after_the_machine_was_tidied_is_not_deleted() {
    let lab = Lab::new(&["j1"]);
    lab.done_elsewhere("j1").await;
    lab.poll(&[]).await;
    lab.merge_here("j1");
    // Someone else's commit lands on the branch that was sent, between the look and the delete.
    let clone = lab.root.join("machine-j1");
    git(&clone, &["commit", "-qm", "someone", "--allow-empty"]);
    git(&clone, &["push", "-q", "origin", "HEAD:refs/heads/orch/j1"]);
    assert_eq!(lab.tidy().await, 0);
    assert_eq!(lab.pushed(), "main\norch/j1");
    assert!(lab.whys()[0].contains("orch/j1"), "{:?}", lab.whys());
    lab.end();
}

#[tokio::test]
async fn a_failed_part_is_never_tidied_only_listed() {
    let lab = Lab::new(&["j1"]);
    lab.poll(&[]).await;
    held(&lab.fake.machines)[0].1 = Some(Vec::new());
    assert_eq!(lab.poll(&[]).await, [run("j1", JobState::Failed, "danh3")]);
    assert_eq!(lab.tidy().await, 0);
    assert_eq!(lab.asked_to_tidy(), [""]);
    assert_eq!(lab.whys(), ["Việc hỏng"]);
    assert!(lab.pushed().contains("orch/j1"));
    lab.end();
}

#[tokio::test]
async fn a_record_kept_for_tidying_does_not_stand_in_for_another_conductors_job() {
    let lab = Lab::new(&["j1"]);
    lab.done_elsewhere("j1").await;
    lab.poll(&[]).await;
    let mut other = lab.parts.all().remove(0);
    other.orchestra = "o2".to_owned();
    other.stage = Stage::Waiting;
    other.tidy = None;
    other.since = 0.0;
    other.pushed = false;
    other.branch = "orch/o2".to_owned();
    other.slug = "orch-o2-j1".to_owned();
    other.listed = vec!["orch/o2".to_owned(), "cloud/danh3-orch-o2-j1".to_owned()];
    lab.parts.add(vec![other]);
    *held(&lab.fake.finished) = false;
    lab.poll(&[]).await;
    assert!(lab.pushed().contains("orch/o2"), "{}", lab.pushed());
    lab.end();
}

#[tokio::test]
async fn a_machine_already_holding_three_sessions_is_waited_for_not_refused() {
    let lab = Lab::new(&["j1"]);
    held(&lab.fake.machines)[0].1 = Some(["a", "b", "c"].map(str::to_owned).to_vec());
    assert_eq!(lab.poll(&[]).await, [run("j1", JobState::Wait, "danh3")]);
    assert_eq!(lab.fake.count("createTask"), 0);
    held(&lab.fake.machines)[0].1 = Some(vec!["a".to_owned()]);
    assert_eq!(lab.poll(&[]).await, [run("j1", JobState::Run, "danh3")]);
    lab.end();
}

#[test]
fn another_machine_is_off_until_the_user_switches_it_on() {
    assert!(super::parts::slot(&[], "").on);
    assert!(!super::parts::slot(&[], "chatbot").on);
}

#[cfg(unix)]
fn hook(dir: &std::path::Path, name: &str, script: &str) {
    use std::os::unix::fs::PermissionsExt as _;

    let file = dir.join(name);
    std::fs::write(&file, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Removing a branch sends nothing: the project's push hook has no say, no tag goes along, and
/// the conductor's last fetch stays what it was.
#[cfg(unix)]
#[tokio::test]
async fn tidying_runs_no_push_hook_sends_no_tag_and_leaves_the_last_fetch() {
    let lab = Lab::new(&["j1"]);
    lab.done_elsewhere("j1").await;
    lab.poll(&[]).await;
    lab.merge_here("j1");
    hook(&lab.work.join(".git/hooks"), "pre-push", "exit 1");
    git(&lab.work, &["config", "push.followTags", "true"]);
    git(&lab.work, &["tag", "-a", "v1", "-m", "v1", "main"]);
    let fetched = lab.work.join(".git/FETCH_HEAD");
    std::fs::write(&fetched, "mine\n").unwrap();
    assert_eq!(lab.tidy().await, 1, "{:?}", lab.whys());
    assert_eq!(lab.pushed(), "main");
    assert_eq!(std::fs::read_to_string(fetched).unwrap(), "mine\n");
    lab.end();
}

/// Closing the app between the machine and origin must not lose which commit was tidied.
#[cfg(unix)]
#[tokio::test]
async fn what_the_machine_removed_is_saved_before_origin_is_touched() {
    let lab = Lab::new(&["j1"]);
    lab.done_elsewhere("j1").await;
    lab.poll(&[]).await;
    lab.merge_here("j1");
    let copy = lab.root.join("at-delete.json");
    let script = format!(
        "cp '{}' '{}'",
        lab.root.join("remote.json").display(),
        copy.display()
    );
    hook(&lab.origin.join("hooks"), "pre-receive", &script);
    assert_eq!(lab.tidy().await, 1);
    assert!(
        std::fs::read_to_string(copy)
            .unwrap()
            .contains("\"cleaned\"")
    );
    lab.end();
}

#[tokio::test]
async fn a_machine_that_cannot_tidy_and_a_twin_name_keep_the_record() {
    let lab = Lab::new(&["j1"]);
    lab.poll(&[]).await;
    held(&lab.fake.machines)[0].1 = Some(Vec::new());
    lab.poll(&[]).await;
    *held(&lab.fake.emptied) = true;
    *held(&lab.fake.refuses_tidy) = true;
    let parts = Parts::new(lab.root.join("remote.json"));
    let gone = |_: &str, _: &str| Wanted::Forget;
    parts.poll(&lab.fake, &both_on, &gone, &|_| true).await;
    assert_eq!(
        parts.kept().len(),
        1,
        "no size and not done: it is still there"
    );
    lab.end();
    let lab = Lab::new(&["j1"]);
    lab.done_elsewhere("j1").await;
    lab.poll(&[]).await;
    lab.merge_here("j1");
    held(&lab.fake.twins).push("danh3".to_owned());
    assert_eq!(lab.tidy().await, 0);
    assert!(
        lab.whys()[0].contains("cùng có máy tên này"),
        "{:?}",
        lab.whys()
    );
    assert!(!lab.asked_to_tidy().iter().any(|sha| !sha.is_empty()));
    lab.end();
}

#[tokio::test]
async fn the_folder_of_a_run_that_is_started_again_stays_listed() {
    let lab = Lab::new(&["j1"]);
    lab.poll(&[]).await;
    held(&lab.fake.machines)[0].1 = Some(Vec::new());
    lab.poll_wanting(&[], Wanted::Forget).await;
    // Its new name sends back on a branch no press listed: asked first.
    assert_eq!(lab.poll(&[]).await, [run("j1", JobState::Wait, "danh3")]);
    let kept = lab.parts.kept();
    assert_eq!(kept.len(), 1, "{:?}", lab.parts.all());
    assert_eq!(kept[0].slug, "orch-o1-j1");
    let slugs: Vec<String> = lab.parts.all().into_iter().map(|p| p.slug).collect();
    assert!(slugs.contains(&"orch-o1-j1-r".to_owned()), "{slugs:?}");
    assert!(lab.parts.allow("o1", "j1", "cloud/danh3-orch-o1-j1-r"));
    assert_eq!(lab.poll(&[]).await, [run("j1", JobState::Run, "danh3")]);
    assert_eq!(
        lab.fake.count("createTask"),
        2,
        "the old one never starts again"
    );
    lab.end();
}

#[tokio::test]
async fn a_second_part_waits_when_the_first_one_took_the_last_place() {
    let lab = Lab::new(&["j1", "j2"]);
    held(&lab.fake.machines)[0].1 = Some(["a", "b"].map(str::to_owned).to_vec());
    let only = [slot("danh3", true, 3), slot("danh4", false, 2)];
    assert_eq!(
        lab.poll(&only).await,
        [
            run("j1", JobState::Run, "danh3"),
            run("j2", JobState::Wait, "danh3")
        ]
    );
    assert_eq!(lab.fake.count("createTask"), 1);
    lab.end();
}

#[tokio::test]
async fn a_machine_that_refuses_for_now_is_waited_for() {
    for why in [
        "May da du 3 viec dang chay, chon may khac hoac doi mot viec xong",
        "Máy danh3 đang bị InstaBox cho nghỉ tới 15:00 (gói miễn phí).",
    ] {
        let lab = Lab::new(&["j1"]);
        *held(&lab.fake.refuses) = Some((why, false));
        assert_eq!(lab.poll(&[]).await, [run("j1", JobState::Wait, "danh3")]);
        assert_eq!(lab.poll(&[]).await, [run("j1", JobState::Wait, "danh3")]);
        lab.end();
    }
}

/// A new machine means a new branch to agree to: a part that is only waiting stays.
#[tokio::test]
async fn a_full_machine_is_waited_for_and_a_switched_off_one_is_left_for_a_ready_one() {
    for full in [true, false] {
        let lab = Lab::new(&["j1"]);
        held(&lab.fake.machines).push(("danh5", Some(Vec::new())));
        held(&lab.fake.lacks).insert("danh4".to_owned(), Ok("repo".to_owned()));
        if full {
            held(&lab.fake.machines)[0].1 = Some(["a", "b", "c"].map(str::to_owned).to_vec());
        }
        let slots = [
            slot("danh3", full, 2),
            slot("danh4", true, 2),
            slot("danh5", true, 2),
        ];
        let stays = if full { "danh3" } else { "danh5" };
        assert_eq!(lab.poll(&slots).await, [run("j1", JobState::Wait, stays)]);
        lab.end();
    }
}

#[tokio::test]
async fn a_sleeping_machine_known_to_lack_something_is_not_moved_to() {
    let lab = Lab::new(&["j1"]);
    held(&lab.fake.machines).push(("danh5", Some(Vec::new())));
    held(&lab.fake.lacks).insert("danh4".to_owned(), Ok("login".to_owned()));
    let slots = [
        slot("danh3", false, 2),
        slot("danh4", true, 2),
        slot("danh5", false, 2),
    ];
    // Seen while awake, then asleep.
    lab.poll(&slots).await;
    held(&lab.fake.machines)[1].1 = None;
    let slots = [
        slot("danh3", false, 2),
        slot("danh4", true, 2),
        slot("danh5", true, 2),
    ];
    assert_eq!(lab.poll(&slots).await, [run("j1", JobState::Wait, "danh5")]);
    lab.end();
}

/// Its session may still be coming back.
#[tokio::test]
async fn a_machine_that_just_came_back_has_not_lost_its_session_yet() {
    let lab = Lab::new(&["j1"]);
    lab.poll(&[]).await;
    held(&lab.fake.machines)[0].1 = None;
    lab.poll(&[]).await;
    held(&lab.fake.machines)[0].1 = Some(Vec::new());
    assert_eq!(lab.poll(&[]).await, [run("j1", JobState::Run, "danh3")]);
    assert_eq!(lab.poll(&[]).await, [run("j1", JobState::Run, "danh3")]);
    lab.end();
}

#[cfg(unix)]
#[tokio::test]
async fn a_part_that_waits_for_a_resting_machine_is_pushed_once() {
    let lab = Lab::new(&["j1"]);
    *held(&lab.fake.refuses) = Some(("May da du 3 viec dang chay", false));
    let pushes = lab.root.join("pushes");
    let script = format!("echo x >> '{}'", pushes.display());
    hook(&lab.work.join(".git/hooks"), "pre-push", &script);
    lab.poll(&[]).await;
    lab.poll(&[]).await;
    assert_eq!(lab.fake.count("createTask"), 2);
    assert_eq!(std::fs::read_to_string(pushes).unwrap(), "x\n");
    lab.end();
}

/// The session to return to is gone from the machine: a new one, not a part that fails.
#[tokio::test]
async fn a_session_that_is_gone_is_replaced_by_a_new_one() {
    let lab = Lab::new(&[]);
    let mut part = lab.part("j1");
    part.session = Some("0f0f0f0f-1111-2222-3333-444444444444".to_owned());
    part.resume = true;
    lab.parts.add(vec![part]);
    *held(&lab.fake.refuses) = Some(("Khong con phien cu tren may nay", false));
    let updates = lab.poll(&[]).await;
    assert_eq!(updates, [run("j1", JobState::Wait, "danh3")]);
    *held(&lab.fake.refuses) = None;
    let updates = lab.poll(&[]).await;
    assert_eq!(updates, [run("j1", JobState::Run, "danh3")]);
    let calls = held(&lab.fake.calls).clone();
    let asked: Vec<&Value> = calls
        .iter()
        .filter(|(name, _)| *name == "createTask")
        .map(|(_, args)| &args[6])
        .collect();
    assert_eq!(asked[0]["resume"], true);
    assert_eq!(asked[1]["resume"], false);
    assert_ne!(asked[1]["id"], asked[0]["id"]);
    lab.end();
}

/// A new session on another machine knows where the last work went, as at the press.
#[test]
fn a_resumed_part_moved_at_its_start_is_told_the_earlier_branch() {
    let (root, _origin, orchestra) = project();
    let mut part = super::plans::tests::sent(&orchestra.folder, "j1", "danh3");
    part.session = Some("s".to_owned());
    part.resume = true;
    let old = part.back();
    part.machine = "danh4".to_owned();
    super::parts::new_session(&mut part, &old);
    assert!(
        part.text.contains(&format!("origin/{old}")),
        "{}",
        part.text
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn a_session_whose_agent_left_without_saying_done_fails_with_the_reason() {
    let lab = Lab::new(&["j1"]);
    lab.poll(&[]).await;
    *held(&lab.fake.left) = true;
    let said = look(&lab.parts, &lab.fake, &both_on, &|_, _| Wanted::Go).await;
    assert_eq!(said[0].state, JobState::Failed);
    let why = said[0].reason.clone().unwrap_or_default();
    assert!(why.starts_with("Claude trên máy đã thoát"), "{why}");
    assert_eq!(lab.fake.count("stopTask"), 1, "its place is freed");
    lab.end();
}

#[tokio::test]
async fn a_failed_call_to_a_machine_that_cannot_be_seen_is_waited_for() {
    let lab = Lab::new(&["j1"]);
    *held(&lab.fake.refuses) = Some(("Quá thời gian", false));
    held(&lab.fake.machines)[0].1 = None;
    assert_eq!(lab.poll(&[]).await, [run("j1", JobState::Wait, "danh3")]);
    // It answers, and there is really no session.
    held(&lab.fake.machines)[0].1 = Some(Vec::new());
    assert_eq!(lab.poll(&[]).await, [run("j1", JobState::Failed, "danh3")]);
    lab.end();
}

#[tokio::test]
async fn a_push_that_does_not_go_through_is_tried_a_few_times() {
    let lab = Lab::new(&[]);
    let mut part = lab.part("j1");
    part.head = "1".repeat(40);
    lab.parts.add(vec![part]);
    for _ in 0..4 {
        assert_eq!(lab.poll(&[]).await, [run("j1", JobState::Wait, "danh3")]);
    }
    assert_eq!(lab.poll(&[]).await, [run("j1", JobState::Failed, "danh3")]);
    assert_eq!(lab.fake.count("createTask"), 0);
    lab.end();
}

#[tokio::test]
async fn the_push_is_on_disk_before_the_session_is_asked_for() {
    let lab = Lab::new(&["j1"]);
    *held(&lab.fake.list) = Some(lab.root.join("remote.json"));
    lab.poll(&[]).await;
    let saved = held(&lab.fake.at_create).clone();
    assert!(saved.contains("\"pushed\":true"), "{saved}");
    lab.end();
}

#[tokio::test]
async fn a_session_that_stops_to_ask_shows_it_on_the_card() {
    let lab = Lab::new(&["j1"]);
    lab.poll(&[]).await;
    *held(&lab.fake.asking) = Some("Cho chạy lệnh này?");
    let said = look(&lab.parts, &lab.fake, &both_on, &|_, _| Wanted::Go).await;
    assert_eq!(said[0].state, JobState::Ask);
    let why = said[0].reason.clone().unwrap_or_default();
    assert!(why.contains("Cho chạy lệnh này?"), "{why}");
    *held(&lab.fake.asking) = None;
    assert_eq!(lab.poll(&[]).await, [run("j1", JobState::Run, "danh3")]);
    lab.end();
}

#[tokio::test]
async fn a_machine_asleep_for_long_is_woken_once_for_the_result() {
    let lab = Lab::new(&[]);
    let mut part = lab.part("j1");
    part.stage = Stage::Running;
    part.tries.silent_since = 1.0;
    lab.parts.add(vec![part]);
    held(&lab.fake.machines)[0].1 = None;
    lab.poll(&[]).await;
    lab.poll(&[]).await;
    assert_eq!(lab.fake.count("wakeMachine"), 1);
    lab.end();
}

/// A line of a Claude Code transcript: what the assistant said, and why it stopped there.
fn spoke(text: &str, stop: &str) -> String {
    let said = json!({ "type": "assistant", "message": { "stop_reason": stop,
        "content": [{ "type": "text", "text": text }] } });
    format!("{said}\n")
}

/// The answer of a tool, with what Claude Code notes of it beside it.
fn answered(result: &Value) -> String {
    let line = json!({ "type": "user", "toolUseResult": result, "message": { "content":
        [{ "type": "tool_result", "tool_use_id": "t1", "content": "ok" }] } });
    format!("{line}\n")
}

fn notified(task: &str, status: &str) -> String {
    let words =
        format!("<task-notification>\n<task-id>{task}</task-id>\n{status}</task-notification>");
    let line = json!({ "type": "queue-operation", "operation": "enqueue", "content": words });
    format!("{line}\n")
}

/// A part whose session is on danh3, and what each look at it finds.
async fn at_work() -> (Lab, impl AsyncFn(&Lab, &str) -> super::parts::Update) {
    let lab = Lab::new(&["j1"]);
    lab.poll(&[]).await;
    let see = async |lab: &Lab, more: &str| {
        held(&lab.fake.text).push_str(more);
        let slots = || Vec::new();
        let mut seen = look(&lab.parts, &lab.fake, &slots, &|_, _| Wanted::Go).await;
        seen.remove(0)
    };
    (lab, see)
}

/// TC-CLOUD-03: a session that ended its turn without `cloud-xong` waits for an answer.
#[tokio::test]
async fn a_session_at_rest_that_did_not_report_done_asks_with_its_last_words() {
    let (lab, see) = at_work().await;
    let first = see(&lab, &spoke("Em đang chờ commit nền e0b0ae86.", "end_turn")).await;
    assert_eq!(first.state, JobState::Run, "it has just spoken");
    let asks = see(&lab, "").await;
    assert_eq!(asks.state, JobState::Ask);
    let why = asks.reason.clone().unwrap();
    assert!(why.contains("chưa báo xong"), "{why}");
    assert!(why.ends_with("Em đang chờ commit nền e0b0ae86."), "{why}");
    // The same again is nothing new, also when only the session's own notes were written.
    assert_eq!(see(&lab, "{\"type\":\"last-prompt\"}\n").await, asks);
    let summary = json!({ "type": "user", "isCompactSummary": true,
        "message": { "content": "Tóm tắt" } });
    assert_eq!(see(&lab, &format!("{summary}\n")).await, asks);
    // It sits at its prompt: a letter can be typed there.
    assert!(lab.parts.all()[0].reachable);
    // Answered, it works again.
    let answer = json!({ "type": "user", "message": { "content": "Commit đây" } });
    assert_eq!(see(&lab, &format!("{answer}\n")).await.state, JobState::Run);
    lab.end();
}

/// Its machine falls asleep meanwhile: the question stays, and is not told again later.
#[tokio::test]
async fn a_question_at_rest_outlives_the_sleep_of_its_machine() {
    let (lab, see) = at_work().await;
    see(&lab, &spoke("Chờ commit.", "end_turn")).await;
    let asks = see(&lab, "").await;
    assert_eq!(asks.state, JobState::Ask);
    let open = held(&lab.fake.machines)[0].1.take();
    let asleep = see(&lab, "").await;
    assert_eq!((asleep.state, asleep.reason), (asks.state, asks.reason));
    assert!(asleep.silent);
    held(&lab.fake.machines)[0].1 = open;
    assert_eq!(see(&lab, "").await.state, JobState::Ask);
    lab.end();
}

/// Whatever of it still runs, a command, an assistant of its own or a timer, it is at work.
#[tokio::test]
async fn a_session_whose_own_work_still_runs_does_not_ask() {
    let started = [
        json!({ "backgroundTaskId": "b1" }),
        json!({ "isAsync": true, "status": "async_launched", "agentId": "b1" }),
        json!({ "success": true, "resumedAgentId": "b1" }),
        json!({ "taskId": "b1", "timeoutMs": 0, "persistent": true }),
    ];
    for result in started {
        let (lab, see) = at_work().await;
        let rests = spoke("Chờ test chạy xong.", "end_turn");
        see(&lab, &(answered(&result) + &rests)).await;
        assert_eq!(see(&lab, "").await.state, JobState::Run, "{result}");
        // A word of it on the way is not its end.
        see(&lab, &notified("b1", "")).await;
        assert_eq!(see(&lab, "").await.state, JobState::Run, "{result}");
        see(&lab, &notified("b1", "<status>completed</status>\n")).await;
        assert_eq!(see(&lab, "").await.state, JobState::Ask, "{result}");
        lab.end();
    }
    // A long command in front, and one that wakes itself up.
    let (lab, see) = at_work().await;
    see(&lab, &spoke("Chạy test.", "tool_use")).await;
    assert_eq!(see(&lab, "").await.state, JobState::Run);
    let later = json!({ "scheduledFor": 9e15 });
    see(
        &lab,
        &(answered(&later) + &spoke("Lát xem lại.", "end_turn")),
    )
    .await;
    assert_eq!(see(&lab, "").await.state, JobState::Run);
    lab.end();
}

/// One that watches for a while: its notice ends it, however long it could have gone on.
#[tokio::test]
async fn a_watch_that_ended_early_does_not_hold_the_question_back() {
    let (lab, see) = at_work().await;
    let watch = json!({ "taskId": "m1", "timeoutMs": 3_600_000, "persistent": false });
    see(&lab, &(answered(&watch) + &spoke("Đang canh.", "end_turn"))).await;
    assert_eq!(see(&lab, "").await.state, JobState::Run);
    see(&lab, &notified("m1", "<status>completed</status>\n")).await;
    assert_eq!(see(&lab, "").await.state, JobState::Ask);
    lab.end();
}

/// Silent for long: the question and its words stay, and it is said that the machine is away.
#[tokio::test]
async fn a_question_on_a_machine_that_stays_away_says_so() {
    let (lab, see) = at_work().await;
    see(&lab, &spoke("Chờ commit.", "end_turn")).await;
    see(&lab, "").await;
    held(&lab.fake.machines)[0].1 = None;
    assert_eq!(see(&lab, "").await.state, JobState::Ask);
    let file = lab.root.join("remote.json");
    let mut saved: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    saved[0]["tries"]["silent_since"] = json!(1.0);
    std::fs::write(&file, saved.to_string()).unwrap();
    let parts = Parts::new(file);
    let slots = || Vec::new();
    let seen = look(&parts, &lab.fake, &slots, &|_, _| Wanted::Go).await;
    assert_eq!(seen[0].state, JobState::Ask);
    let why = seen[0].reason.clone().unwrap();
    assert!(why.contains("Chờ commit."), "{why}");
    assert!(why.ends_with("máy đang im lặng"), "{why}");
    assert!(parts.move_to("o1", "j1", "danh4"), "it can be moved");
    lab.end();
}

/// The machine was started again: what ran in the background there is gone.
#[tokio::test]
async fn a_session_opened_again_has_nothing_running() {
    let (lab, see) = at_work().await;
    let runs = answered(&json!({ "backgroundTaskId": "b1" }));
    see(&lab, &(runs + &spoke("Chờ test.", "end_turn"))).await;
    assert_eq!(see(&lab, "").await.state, JobState::Run);
    let opened = json!({ "type": "attachment", "attachment":
        { "type": "hook_success", "hookName": "SessionStart:resume" } });
    see(&lab, &format!("{opened}\n")).await;
    assert_eq!(see(&lab, "").await.state, JobState::Ask);
    lab.end();
}

/// A part an older app followed: where its session stands is read once from what it said.
#[tokio::test]
async fn a_session_that_rested_before_this_app_knew_of_rest_asks_too() {
    let (lab, see) = at_work().await;
    see(&lab, &spoke("Chờ commit.", "end_turn")).await;
    let file = lab.root.join("remote.json");
    let mut saved: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    saved[0].as_object_mut().unwrap().remove("turn");
    std::fs::write(&file, saved.to_string()).unwrap();
    let parts = Parts::new(file);
    let slots = || Vec::new();
    let seen = look(&parts, &lab.fake, &slots, &|_, _| Wanted::Go).await;
    assert_eq!(seen[0].state, JobState::Ask);
    assert_eq!(seen[0].lines, [""; 0], "nothing is told twice");
    lab.end();
}
