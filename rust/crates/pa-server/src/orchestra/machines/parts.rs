//! The parts of approved plans that run on other machines: kept on disk, started while their
//! machine has room, and followed. A silent machine is unknown, never free and never failed.

use std::collections::{BTreeSet, HashMap};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use pa_orchestra::conductor::{TOOL_MARK, is_check, proof_of};
use pa_orchestra::contract::route::{HOME, Slot};
use pa_orchestra::wire::{JobState, Proof};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::cloud::{Fleet, mark, now_ms, push, push_address};
use super::homes::{Home, Homes};
use super::ready::Probes;
use super::rest::Turn;
use super::tidy::{self, Look, There, Tidy};

const PUSH_TIMEOUT: Duration = Duration::from_mins(2);
/// Children at once, where the user set nothing.
pub(super) const HOME_LIMIT: u32 = 3;
const REMOTE_LIMIT: u32 = 2;
/// Sessions `cloud-giao` lets a machine hold, this app's or not; it refuses one more.
pub(super) const MACHINE_SESSIONS: u32 = 3;
/// The newest text kept of one poll.
const MAX_LINES: usize = 50;

const TOGETHER: &str = "Dừng cùng nhóm: một phiên làm chung các phần này";
const WAITING: &str = "Đợi máy còn chỗ";
const TWICE: &str = "Trùng với một phần đang mở: chờ phần đó xong hoặc bị bỏ";
const ITS_TURN: &str = "Thợ đang làm việc trước, xếp sau";
const ASLEEP: &str = "Chưa rõ: máy đang im lặng";
const MOVED: &str = "Máy cũ đã tắt, chuyển sang máy này";
const ELSEWHERE: &str = "Địa chỉ origin đã đổi từ lúc bấm Chạy";
const LOST: &str = "Phiên trên máy đã đóng mà chưa báo xong";
const NOWHERE: &str = "Máy đã tắt và không còn máy khác";
const NONE_READY: &str = "Đợi một máy sẵn sàng";
/// How long after a machine is back its sessions may still be missing.
const BEFORE_AT_HOME: &str = "Phần trước làm ở máy nhà: đưa phần này về máy nhà";
const BEFORE_FAILED: &str = "Phần trước không xong";
/// The most looks at one finished transcript in one go; the rest is read at the next.
const MAX_LOOKS: usize = 50;
/// Said of a question whose machine has been away for long.
const AWAY: &str = "máy đang im lặng";
/// How much of an older transcript is read again to learn where its session stands.
const RECALL_BYTES: u64 = 2_000_000;
const BOOT_GRACE_MS: f64 = 180_000.0;
/// What `cloud-giao` and `InstaBox` say when they refuse only for now.
const FOR_NOW: [&str; 2] = ["May da du", "đang bị InstaBox cho nghỉ"];
const NOT_PUSHED: &str = "Không đẩy được nhánh lên origin";
const NOT_AGREED: &str = "Cần đồng ý đẩy nhánh mới";
/// Between two branches of one question; no branch's name can hold it.
const BETWEEN: &str = ", ";
/// What `cloud-giao` says when the session to return to is not on the machine.
const SESSION_GONE: &str = "Khong con phien cu";
const LEFT: &str =
    "Claude trên máy đã thoát mà chưa báo xong (lỗi, chưa đăng nhập hoặc sai tên model)";
const ASKING: &str = "Phiên trên máy đang dừng lại hỏi, mở phiên đó để trả lời";
const RESTS: &str = "Thợ đã dừng lượt mà chưa báo xong, mở phiên đó để trả lời";
/// The most of a session's question shown on a card.
const QUESTION_CHARS: usize = 200;
/// Pushes of one branch that may fail before its part does.
const MAX_PUSHES: u8 = 5;
/// How long a machine says nothing before it is woken, once, for the result.
const WAKE_AFTER_MS: f64 = 600_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Stage {
    Waiting,
    Running,
    Over,
}

/// What a part is owed only so often; a part that starts over is owed it again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Tries {
    /// Pushes of its branch that did not go through.
    pub(super) pushes: u8,
    /// Since when its machine says nothing; 0 while it answers.
    pub(super) silent_since: f64,
    /// Its machine was woken for the result.
    pub(super) woken: bool,
}

/// One group of parts on one machine: one session, one branch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[expect(clippy::struct_excessive_bools, reason = "each is a fact of its own")]
pub(super) struct Part {
    pub(super) orchestra: String,
    pub(super) job_ids: Vec<String>,
    pub(super) machine: String,
    /// The project here, and its repository's name.
    pub(super) dir: PathBuf,
    pub(super) repo: String,
    /// The commit and branch the press agreed to push.
    pub(super) head: String,
    pub(super) branch: String,
    /// The mark of origin's address at the press.
    #[serde(default)]
    pub(super) origin: String,
    pub(super) slug: String,
    pub(super) engine: String,
    /// The model chosen in the plan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) model: Option<String>,
    /// What the session is told first.
    pub(super) text: String,
    /// The parts of the group, by job: only the ones still wanted are sent.
    #[serde(default)]
    pub(super) steps: Vec<(String, String)>,
    /// Jobs nobody wanted when the session started.
    #[serde(default)]
    pub(super) left_out: Vec<String>,
    pub(super) stage: Stage,
    /// The branches the user saw and agreed to; nothing else is ever pushed.
    #[serde(default)]
    pub(super) listed: Vec<String>,
    /// When its session was started.
    pub(super) since: f64,
    /// How far its text was read.
    pub(super) offset: u64,
    /// The last poll found its session open on an awake machine.
    #[serde(skip)]
    pub(super) reachable: bool,
    /// Its machine said nothing at the last look: it may be moved.
    #[serde(default)]
    pub(super) silent: bool,
    /// Its branch is on origin already.
    #[serde(default)]
    pub(super) pushed: bool,
    #[serde(default)]
    pub(super) tries: Tries,
    /// Sessions of machines it was taken from, to be closed when they answer: machine and name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) left_behind: Vec<(String, String)>,
    /// Set when it is over after it ran: what of it is left, and why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) tidy: Option<Tidy>,
    /// The conductor of the worker whose part this is: its notebook and its session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) worker: Option<String>,
    /// The number of the worker's Claude session, and whether it is one opened before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) session: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) resume: bool,
    /// It comes after work of the same worker, which is never started twice.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) queued: bool,
    /// Its turn has not come, as of this look.
    #[serde(skip)]
    pub(super) held: bool,
    /// The jobs of other parts of its press that are over before it starts.
    #[serde(default)]
    pub(super) waits: Vec<String>,
    /// Where those parts left their work, told when it starts.
    #[serde(default)]
    pub(super) after_branches: Vec<String>,
    /// Branches that earlier parts in the same folder pushed, with their commit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) earlier: Vec<(String, String)>,
    /// By job, the command that proves it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) checks: Vec<(String, String)>,
    /// Checks under way there: the tool use, and the job it proves.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) checking: Vec<(String, String)>,
    /// Where its session's turn stands; `None` until its transcript was read for that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) turn: Option<Turn>,
}

/// A group whose work came home and is gone from its machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Tidied {
    pub(super) orchestra: String,
    pub(super) job_ids: Vec<String>,
    pub(super) machine: String,
}

/// What is left on a machine of a part that is over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Left {
    pub(super) machine: String,
    pub(super) slug: String,
    pub(super) why: String,
    pub(super) kb: u64,
}

/// A group, by its conductor and its jobs: two conductors number their jobs alike.
type Key = (String, Vec<String>, String);

impl Part {
    fn key(&self) -> Key {
        (
            self.orchestra.clone(),
            self.job_ids.clone(),
            self.slug.clone(),
        )
    }
}

/// What a poll found out about a group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Update {
    pub(super) orchestra: String,
    pub(super) job_ids: Vec<String>,
    pub(super) machine: String,
    pub(super) state: JobState,
    pub(super) reason: Option<String>,
    /// The branch the session works on.
    pub(super) branch: Option<String>,
    /// A branch the user has to agree to before anything is pushed.
    pub(super) consent: Option<String>,
    pub(super) lines: Vec<String>,
    /// By job, the runs of its check seen in the transcript.
    pub(super) proofs: Vec<(String, Proof)>,
    pub(super) worker: Option<String>,
    pub changes: Counts,
    pub silent: bool,
}

/// What the user wants of a job now, as the conductor holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Wanted {
    Go,
    Stop,
    /// Gone or done with: the record goes.
    Forget,
    /// Done on this computer, where no machine can read it.
    DoneAtHome,
    /// Brought to this computer and not done there yet: the record goes, what comes after waits.
    AtHome,
    /// Brought to this computer and ended there without being done.
    LostAtHome,
    /// Given twice: it does not start while the other one is open.
    Hold,
    /// Over, but another part stands for it: what followed it waits for that one.
    Handed,
    /// It left for another part, which what followed it now waits for.
    Replaced,
    /// Nothing is known of its job: it is left alone, never closed on a guess.
    Unknown,
}

/// What a session waits for now: its conductor, its jobs and what it waited for so far.
type WaitsNow<'a> = dyn Fn(&str, &[String], &[String]) -> Vec<String> + 'a;

impl Wanted {
    /// Nothing of it is left to do on another machine.
    fn gone(self) -> bool {
        matches!(
            self,
            Self::Forget | Self::DoneAtHome | Self::AtHome | Self::LostAtHome
        )
    }
}

impl Part {
    /// The jobs the session was told about.
    pub(super) fn sent(&self) -> impl Iterator<Item = &String> {
        let jobs = self.job_ids.iter();
        jobs.filter(|job| !self.left_out.contains(job))
    }

    /// The branch the machine pushes the work back to.
    pub(super) fn back(&self) -> String {
        format!("cloud/{}-{}", self.machine, self.slug)
    }

    /// The branches of this part that no press has listed, as one question names them: the one
    /// that is sent, then the one that comes back, in the order a press lists them.
    fn unlisted(&self) -> Option<String> {
        let ours = [self.branch.clone(), self.back()];
        let new = ours.into_iter().filter(|one| !self.listed.contains(one));
        let new: Vec<String> = new.collect();
        (!new.is_empty()).then(|| new.join(BETWEEN))
    }

    /// What a line of the transcript shows of the checks: one that starts is remembered, one that
    /// ends is a proof.
    fn proven(&mut self, line: &str) -> Vec<(String, Proof)> {
        if self.checks.is_empty() {
            return Vec::new();
        }
        let event: Value = serde_json::from_str(line).unwrap_or_default();
        let mut proofs = Vec::new();
        for block in event["message"]["content"].as_array().into_iter().flatten() {
            let ran = block["input"]["command"].as_str();
            if let (Some(id), Some(command)) = (block["id"].as_str(), ran) {
                let waited = block["input"]["run_in_background"] != true;
                let here = |(_, check): &&(String, String)| waited && is_check(command, check);
                let started = self.checks.iter().filter(here);
                let started: Vec<_> = started
                    .map(|(job, _)| (id.to_owned(), job.clone()))
                    .collect();
                self.checking.extend(started);
            }
            let Some(id) = block["tool_use_id"].as_str() else {
                continue;
            };
            let ended: Vec<String> = self
                .checking
                .extract_if(.., |(one, _)| one == id)
                .map(|(_, job)| job)
                .collect();
            for job in ended {
                let check = self.checks.iter().find(|(one, _)| *one == job);
                let check = check.map_or("", |(_, check)| check);
                #[expect(clippy::cast_possible_truncation, reason = "milliseconds of today")]
                let at = now_ms() as i64;
                proofs.push((job, proof_of(check, block, at)));
            }
        }
        proofs
    }

    fn update(&self, state: JobState, reason: Option<&str>) -> Update {
        Update {
            orchestra: self.orchestra.clone(),
            job_ids: self.sent().cloned().collect(),
            machine: self.machine.clone(),
            state,
            reason: reason.map(str::to_owned),
            branch: (self.stage != Stage::Waiting).then(|| self.back()),
            consent: (self.stage == Stage::Waiting)
                .then(|| self.unlisted())
                .flatten(),
            lines: Vec::new(),
            proofs: Vec::new(),
            changes: None,
            silent: self.silent,
            worker: self.worker.clone(),
        }
    }
}

pub(super) fn slot(slots: &[Slot], machine: &str) -> Slot {
    let found = slots.iter().find(|slot| slot.machine == machine);
    found.cloned().unwrap_or_else(|| Slot {
        machine: machine.to_owned(),
        // Another machine takes work only once the user switched it on.
        on: machine == HOME,
        limit: if machine == HOME {
            HOME_LIMIT
        } else {
            REMOTE_LIMIT
        },
    })
}

/// The sessions a machine was last seen with.
pub(super) fn sessions(entry: &Value) -> u32 {
    let count = entry["tmux"].as_array().map_or(0, Vec::len);
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// The entry of a machine that has reported.
fn awake<'a>(listing: &'a [Value], machine: &str) -> Option<&'a Value> {
    let found = listing.iter().find(|entry| entry["agent_id"] == machine);
    found.filter(|entry| entry["received_at"].as_f64() > Some(0.0))
}

fn has_session(entry: &Value, slug: &str) -> bool {
    let there = entry["tmux"].as_array().into_iter().flatten();
    there.into_iter().any(|session| session["name"] == slug)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The saved parts. A list that cannot be read is put aside, so no save writes over it.
fn load(file: &Path) -> (Vec<Part>, Option<String>) {
    let Ok(text) = std::fs::read(file) else {
        return (Vec::new(), None);
    };
    if let Ok(all) = serde_json::from_slice(&text) {
        return (all, None);
    }
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let aside = format!("{name}.damaged-{:.0}", now_ms());
    let kept = std::fs::rename(file, file.with_file_name(&aside)).is_ok();
    let at = if kept { aside } else { name.into_owned() };
    let why = format!("Danh sách phần cloud bị hỏng, đã cất riêng ({at})");
    eprintln!("[Orchestra] the list of remote parts could not be read");
    (Vec::new(), Some(why))
}

pub(super) struct Parts {
    file: PathBuf,
    all: Mutex<Vec<Part>>,
    /// The jobs of the group a poll works on: it cannot be moved now.
    busy_with: Mutex<Vec<String>>,
    /// One poll at a time: two would start a waiting part twice.
    polling: tokio::sync::Mutex<()>,
    /// Workers at work on this computer: nothing of theirs starts on a machine meanwhile.
    busy_home: Mutex<BTreeSet<String>>,
    /// What each machine was seen to lack.
    pub(super) ready: Probes,
    /// Set when the list could not be read, with where it was put.
    damage: Option<String>,
    /// Where each worker last ran.
    pub(super) homes: Homes,
}

impl Parts {
    pub(super) fn new(file: PathBuf) -> Self {
        let (all, damage) = load(&file);
        Self {
            damage,
            ready: Probes::new(file.with_file_name("ready.json")),
            homes: Homes::new(file.with_file_name("workers.json")),
            file,
            all: Mutex::new(all),
            busy_with: Mutex::default(),
            polling: tokio::sync::Mutex::default(),
            busy_home: Mutex::default(),
        }
    }

    /// Why parts of an earlier run are missing.
    pub(super) fn damage(&self) -> Option<&str> {
        self.damage.as_deref()
    }

    pub(super) fn all(&self) -> Vec<Part> {
        lock(&self.all).clone()
    }

    pub(super) fn busy(&self) -> bool {
        lock(&self.all)
            .iter()
            .any(|part| part.stage != Stage::Over || !part.left_behind.is_empty())
    }

    /// Whether a part that is over is wanted again.
    pub(super) fn wanted_again(&self, wanted: &dyn Fn(&str, &str) -> Wanted) -> bool {
        self.all().iter().any(|part| {
            let mut jobs = part.job_ids.iter();
            part.stage == Stage::Over && jobs.any(|job| wanted(&part.orchestra, job) == Wanted::Go)
        })
    }

    /// Whether done work is still on its machine or on origin.
    pub(super) fn tidy_pending(&self) -> bool {
        lock(&self.all)
            .iter()
            .any(|part| part.tidy.as_ref().is_some_and(|tidy| tidy.done))
    }

    /// Children each machine has now.
    pub(super) fn running(&self) -> HashMap<String, u32> {
        let mut count = HashMap::new();
        for part in lock(&self.all).iter() {
            if part.stage == Stage::Running {
                *count.entry(part.machine.clone()).or_insert(0) += 1;
            }
        }
        count
    }

    pub(super) fn add(&self, parts: Vec<Part>) {
        lock(&self.all).extend(parts);
        self.save();
    }

    fn has(&self, orchestra: &str, job: &str) -> bool {
        let all = lock(&self.all);
        let mut theirs = all.iter().filter(|part| part.orchestra == orchestra);
        theirs.any(|part| part.job_ids.iter().any(|one| one == job))
    }

    /// Asks anew what each part that has not started waits for: its earlier ones may have left for
    /// others.
    pub(super) fn wait_anew(&self, now: &WaitsNow) {
        let mut changed = false;
        for part in lock(&self.all).iter_mut() {
            if part.stage != Stage::Waiting {
                continue;
            }
            let waits = now(&part.orchestra, &part.job_ids, &part.waits);
            changed |= waits != part.waits;
            part.waits = waits;
        }
        if changed {
            self.save();
        }
    }

    /// Moves a group that has not started, or one whose machine says nothing: that one starts
    /// again elsewhere, under a new name. `false` when the job is in no such group.
    pub(super) fn move_to(&self, orchestra: &str, job: &str, machine: &str) -> bool {
        let mut all = lock(&self.all);
        let found = all.iter_mut().find(|part| {
            let theirs = part.orchestra == orchestra && part.job_ids.iter().any(|j| j == job);
            let lost = part.stage == Stage::Running && part.silent && part.machine != machine;
            let free = part.stage == Stage::Waiting || lost;
            theirs && free && *lock(&self.busy_with) != part.job_ids
        });
        let moved = found.map(|part| {
            let old = part.back();
            let left = (part.stage == Stage::Running).then(|| leave(part));
            if part.machine != machine {
                new_session(part, &old);
            }
            machine.clone_into(&mut part.machine);
            left
        });
        let moved = moved.map(|left| all.extend(left));
        drop(all);
        self.save();
        moved.is_some()
    }

    /// The user agrees to the branches a waiting group now needs, named as they were shown.
    pub(super) fn allow(&self, orchestra: &str, job: &str, branch: &str) -> bool {
        let mut all = lock(&self.all);
        let found = all.iter_mut().find(|part| {
            let theirs = part.orchestra == orchestra && part.job_ids.iter().any(|j| j == job);
            theirs && part.stage == Stage::Waiting && part.unlisted().as_deref() == Some(branch)
        });
        let named = branch.split(BETWEEN).map(str::to_owned);
        let agreed = found.map(|part| part.listed.extend(named));
        drop(all);
        self.save();
        agreed.is_some()
    }

    /// The user agreed beforehand to every branch the app makes for a part.
    pub(super) fn allow_all(&self) {
        let mut new = false;
        for part in lock(&self.all).iter_mut() {
            if let Some(named) = part.unlisted() {
                part.listed.extend(named.split(BETWEEN).map(str::to_owned));
                new = true;
            }
        }
        if new {
            self.save();
        }
    }

    fn save(&self) {
        let Ok(text) = serde_json::to_vec(&*lock(&self.all)) else {
            return;
        };
        // A name of its own: two saves at once must not share one.
        let ending = pa_os::system::random_uuid().unwrap_or_default();
        let next = self.file.with_extension(format!("{ending}.tmp"));
        let written = std::fs::File::create(&next)
            .and_then(|mut file| file.write_all(&text).and_then(|()| file.sync_all()));
        if written
            .and_then(|()| std::fs::rename(&next, &self.file))
            .is_err()
        {
            let _ = std::fs::remove_file(&next);
            eprintln!("[Orchestra] the list of remote parts was not saved");
        }
    }

    /// Looks at every group once: ends, stops, moves and starts what is due. Each group is read
    /// anew just before and written just after, so a move or an addition meanwhile is kept and a
    /// restart knows what was started.
    pub(super) async fn poll(
        &self,
        fleet: &dyn Fleet,
        slots: &(dyn Fn() -> Vec<Slot> + Sync),
        wanted: &(dyn Fn(&str, &str) -> Wanted + Sync),
        tell: &(dyn Fn(Update) -> bool + Sync),
    ) -> Vec<Tidied> {
        let _one = self.polling.lock().await;
        let listing = fleet.call("readRunningTmux", json!([])).await;
        let mut listing = listing.ok().map(|answer| {
            let machines = answer["machines"].as_array().cloned();
            machines.unwrap_or_default()
        });
        {
            let mut all = lock(&self.all);
            let stays: Vec<Part> = all.iter_mut().filter_map(|p| revive(p, wanted)).collect();
            all.extend(stays);
        }
        self.close_left_behind(fleet, listing.as_deref()).await;
        // Running ones first: what ends now frees a place for one that waits.
        for stage in [Stage::Running, Stage::Waiting] {
            for key in self.at(stage) {
                let Some((mut part, count)) = self.take(&key) else {
                    continue;
                };
                let slots = slots();
                let ordered = part.queued || !part.waits.is_empty() || self.at_home(&part);
                part.held = part.stage == Stage::Waiting && ordered && !self.turn(&mut part);
                let before = part.clone();
                let started_from = part.stage;
                let listing_now = listing.as_deref();
                let found = step(fleet, self, &mut part, &slots, listing_now, wanted, count);
                // Told before it is saved: a close in between repeats it, never loses it.
                let update = found.await;
                let state = update.as_ref().map(|update| update.state);
                let refused = update.is_some_and(|update| !tell(update));
                // An end nobody took is not saved: it is seen again at the next start. One whose
                // conductor is gone has nobody left to take it.
                let mut jobs = part.job_ids.iter();
                let kept = jobs.any(|job| !wanted(&part.orchestra, job).gone());
                if refused && kept && part.stage == Stage::Over {
                    part = before;
                } else if part.stage == Stage::Over && before.stage == Stage::Running {
                    part.tidy = Some(match state {
                        Some(JobState::Done) => Tidy::done(),
                        Some(JobState::Failed) => Tidy::failed(),
                        _ => Tidy::stopped(),
                    });
                }
                if part.stage == Stage::Running && started_from == Stage::Waiting {
                    self.keep_home(&part);
                    // The listing was taken before this session: it holds a place all the same.
                    count_session(listing.as_deref_mut(), &part);
                }
                self.put_back(part);
            }
        }
        let tidied = self.tidy(fleet, listing.as_deref()).await;
        lock(&self.all).retain(|part| {
            let held = |job: &String| match wanted(&part.orchestra, job) {
                Wanted::Forget | Wanted::DoneAtHome | Wanted::AtHome | Wanted::LostAtHome => false,
                Wanted::Unknown | Wanted::Replaced => part.stage != Stage::Over,
                Wanted::Go | Wanted::Hold | Wanted::Stop | Wanted::Handed => true,
            };
            part.stage == Stage::Running
                || !part.left_behind.is_empty()
                || part.tidy.is_some()
                || part.job_ids.iter().any(held)
        });
        self.save();
        tidied
    }

    /// Whether a queued part may start: nothing of its worker before it still runs or has a
    /// session to be closed. What is over in the same folder is then its own: the records go and
    /// their branches are removed with it.
    fn turn(&self, part: &mut Part) -> bool {
        if self.at_home(part) {
            return false;
        }
        let mut all = lock(&self.all);
        let own = part.key();
        let first = |one: &Part| {
            one.orchestra == part.orchestra
                && one.stage != Stage::Over
                && one.job_ids.iter().any(|job| part.waits.contains(job))
        };
        if all.iter().any(first) {
            return false;
        }
        let done = all.iter().filter(|one| {
            one.orchestra == part.orchestra
                && one.key() != own
                && one.job_ids.iter().any(|job| part.waits.contains(job))
        });
        let done: Vec<String> = done.map(Part::back).collect();
        // Records tidied away meanwhile: what was seen before is kept.
        if !done.is_empty() {
            part.after_branches = done;
        }
        let theirs =
            |one: &&Part| part.worker.is_some() && one.worker == part.worker && one.key() != own;
        let mut before = all.iter().take_while(|one| one.key() != own).filter(theirs);
        if before.any(|one| one.stage != Stage::Over || !one.left_behind.is_empty()) {
            return false;
        }
        let same =
            |one: &Part| one.key() != own && one.machine == part.machine && one.slug == part.slug;
        let over: Vec<Part> = all.iter().filter(|one| same(one)).cloned().collect();
        all.retain(|one| !same(one));
        for one in over {
            part.earlier.extend(one.earlier);
            part.earlier.push((one.branch, one.head));
        }
        true
    }

    /// The workers at work on this computer right now.
    pub(super) fn busy_home(&self, workers: BTreeSet<String>) {
        *lock(&self.busy_home) = workers;
    }

    fn at_home(&self, part: &Part) -> bool {
        let busy = lock(&self.busy_home);
        part.worker.as_ref().is_some_and(|one| busy.contains(one))
    }

    /// A worker's session is there now: its next work goes back to it.
    fn keep_home(&self, part: &Part) {
        let (Some(worker), Some(session)) = (&part.worker, &part.session) else {
            return;
        };
        let home = Home {
            machine: part.machine.clone(),
            slug: part.slug.clone(),
            session: session.clone(),
            repo: part.repo.clone(),
            back: part.back(),
        };
        self.homes.keep(worker, home);
    }

    /// The machine, task and session of what this worker runs or is about to run.
    pub(super) fn live_of(&self, worker: &str) -> Option<(String, String, String)> {
        let all = lock(&self.all);
        let live = all
            .iter()
            .find(|part| part.worker.as_deref() == Some(worker) && part.stage != Stage::Over);
        live.and_then(|part| {
            let session = part.session.clone()?;
            Some((part.machine.clone(), part.slug.clone(), session))
        })
    }

    /// Takes the folder of an earlier part for a new one: its records go, and the branches they
    /// pushed come back to be removed with the new one. `None` while one of them still runs or
    /// still has a session to be closed.
    pub(super) fn take_over(&self, machine: &str, slug: &str) -> Option<Vec<(String, String)>> {
        let mut all = lock(&self.all);
        let same = |part: &Part| part.machine == machine && part.slug == slug;
        let held = all.iter().filter(|part| same(part));
        let mut busy = held.filter(|p| p.stage != Stage::Over || !p.left_behind.is_empty());
        if busy.next().is_some() {
            return None;
        }
        let mut branches = Vec::new();
        for part in all.iter().filter(|part| same(part)) {
            branches.extend(part.earlier.iter().cloned());
            branches.push((part.branch.clone(), part.head.clone()));
        }
        all.retain(|part| !same(part));
        drop(all);
        self.save();
        Some(branches)
    }

    /// Looks at what is over: tidies what came home, keeps the rest with why.
    async fn tidy(&self, fleet: &dyn Fleet, listing: Option<&[Value]>) -> Vec<Tidied> {
        let mut tidied = Vec::new();
        for key in self.at(Stage::Over) {
            let Some((mut part, _)) = self.take(&key) else {
                continue;
            };
            let (Some(listing), Some(tidy)) = (listing, part.tidy.clone()) else {
                self.put_back(part);
                continue;
            };
            let there = There {
                awake: awake(listing, &part.machine).is_some(),
                twin: twin(listing, &part.machine),
            };
            let save = |tidy: &Tidy| self.note(&part, tidy);
            match tidy::look(fleet, &part, tidy, there, &save).await {
                Look::Kept(tidy) => part.tidy = Some(tidy),
                Look::Gone => part.tidy = None,
                Look::Tidied => {
                    part.tidy = None;
                    tidied.push(Tidied {
                        orchestra: part.orchestra.clone(),
                        job_ids: part.sent().cloned().collect(),
                        machine: part.machine.clone(),
                    });
                }
            }
            self.put_back(part);
        }
        tidied
    }

    /// What is left on the machines of parts that are over.
    pub(super) fn kept(&self) -> Vec<Left> {
        let all = lock(&self.all);
        let over = all.iter().filter(|part| part.stage == Stage::Over);
        over.filter_map(|part| {
            let tidy = part.tidy.as_ref()?;
            Some(Left {
                machine: part.machine.clone(),
                slug: part.slug.clone(),
                why: tidy.why.clone(),
                kb: tidy.kb,
            })
        })
        .collect()
    }

    async fn close_left_behind(&self, fleet: &dyn Fleet, listing: Option<&[Value]>) {
        let Some(listing) = listing else { return };
        let left: Vec<(String, String)> = lock(&self.all)
            .iter()
            .flat_map(|part| part.left_behind.clone())
            .collect();
        for session in left {
            // Never woken for this.
            if awake(listing, &session.0).is_none() {
                continue;
            }
            let args = json!([session.0, session.1]);
            if fleet.call("stopTask", args).await.is_err() {
                continue;
            }
            for part in lock(&self.all).iter_mut() {
                part.left_behind.retain(|one| *one != session);
            }
        }
    }

    /// The groups at one stage.
    fn at(&self, stage: Stage) -> Vec<Key> {
        let all = lock(&self.all);
        let found = all.iter().filter(|part| part.stage == stage);
        found.map(Part::key).collect()
    }

    /// One group as it is now, marked as being worked on, and how many run on its machine.
    fn take(&self, key: &Key) -> Option<(Part, u32)> {
        let all = lock(&self.all);
        let part = all.iter().find(|part| part.key() == *key)?.clone();
        lock(&self.busy_with).clone_from(&part.job_ids);
        let count = running_on(&all, &part.machine);
        Some((part, count))
    }

    /// Saves how far the tidying of a part got, while it is still being worked on.
    fn note(&self, part: &Part, tidy: &Tidy) {
        let mut all = lock(&self.all);
        if let Some(found) = all.iter_mut().find(|one| one.key() == part.key()) {
            found.tidy = Some(tidy.clone());
        }
        drop(all);
        self.save();
    }

    /// Writes a part down while it is still being worked on.
    fn record(&self, part: &Part) {
        let mut all = lock(&self.all);
        if let Some(found) = all.iter_mut().find(|one| one.key() == part.key()) {
            found.clone_from(part);
        }
        drop(all);
        self.save();
    }

    fn put_back(&self, part: Part) {
        let mut all = lock(&self.all);
        if let Some(found) = all.iter_mut().find(|one| one.key() == part.key()) {
            *found = part;
        }
        lock(&self.busy_with).clear();
        drop(all);
        self.save();
    }
}

/// The record of a folder that stays on its machine while its part goes on under a new name. No
/// jobs: it is never started, and nothing of it is ever removed by the app.
fn left(part: &Part, tidy: Tidy) -> Part {
    Part {
        job_ids: Vec::new(),
        stage: Stage::Over,
        left_behind: Vec::new(),
        reachable: false,
        tidy: Some(Tidy {
            done: false,
            ..tidy
        }),
        ..part.clone()
    }
}

/// Its running session is left where it is, and the part waits again under a new name.
fn leave(part: &mut Part) -> Part {
    let stays = left(part, Tidy::stopped());
    let session = (part.machine.clone(), part.slug.clone());
    part.left_behind.push(session);
    part.stage = Stage::Waiting;
    part.slug.push_str("-r");
    part.offset = 0;
    part.turn = None;
    part.silent = false;
    part.tries = Tries::default();
    stays
}

/// A part that is over and wanted again starts anew, under a new name: the old folder is there,
/// and stays listed.
fn revive(part: &mut Part, wanted: &(dyn Fn(&str, &str) -> Wanted + Sync)) -> Option<Part> {
    let mut jobs = part.job_ids.iter();
    if part.stage != Stage::Over || !jobs.any(|job| wanted(&part.orchestra, job) == Wanted::Go) {
        return None;
    }
    let tidy = part.tidy.take();
    let stays = tidy.map(|tidy| left(part, tidy));
    part.stage = Stage::Waiting;
    part.slug.push_str("-r");
    part.offset = 0;
    part.turn = None;
    part.pushed = false;
    part.tries = Tries::default();
    stays
}

fn running_on(parts: &[Part], machine: &str) -> u32 {
    let here = parts
        .iter()
        .filter(|part| part.stage == Stage::Running && part.machine == machine);
    u32::try_from(here.count()).unwrap_or(u32::MAX)
}

async fn step(
    fleet: &dyn Fleet,
    parts: &Parts,
    part: &mut Part,
    slots: &[Slot],
    listing: Option<&[Value]>,
    wanted: &(dyn Fn(&str, &str) -> Wanted + Sync),
    count: u32,
) -> Option<Update> {
    let starting = part.stage == Stage::Waiting;
    let wish = |job: &String| match wanted(&part.orchestra, job) {
        // It has begun: too late to hold it back.
        Wanted::Hold if !starting => Wanted::Go,
        wish => wish,
    };
    let wishes: Vec<Wanted> = part.job_ids.iter().map(wish).collect();
    let forgotten = wishes.iter().all(|wish| wish.gone());
    // One that still runs is closed before it is forgotten.
    if forgotten && part.stage != Stage::Running {
        return None;
    }
    if wishes.contains(&Wanted::Unknown) {
        return None;
    }
    if part.stage == Stage::Waiting {
        let before: Vec<Wanted> = part
            .waits
            .iter()
            .map(|job| wanted(&part.orchestra, job))
            .collect();
        let lost = |wish: &Wanted| matches!(wish, Wanted::Stop | Wanted::LostAtHome);
        if before.iter().any(lost) {
            part.stage = Stage::Over;
            return Some(part.update(JobState::Failed, Some(BEFORE_FAILED)));
        }
        if before.contains(&Wanted::DoneAtHome) {
            part.stage = Stage::Over;
            return Some(part.update(JobState::Failed, Some(BEFORE_AT_HOME)));
        }
        let moved =
            |wish: &Wanted| matches!(wish, Wanted::AtHome | Wanted::Replaced | Wanted::Handed);
        // One that is open has a record, but for the moment between a press and its parts.
        let unseen = |(job, wish): (&String, &Wanted)| {
            matches!(wish, Wanted::Go | Wanted::Hold) && !parts.has(&part.orchestra, job)
        };
        if before.iter().any(moved) || part.waits.iter().zip(&before).any(unseen) {
            return Some(part.update(JobState::Wait, Some(ITS_TURN)));
        }
    }
    if wishes.contains(&Wanted::Hold) {
        return Some(part.update(JobState::Wait, Some(TWICE)));
    }
    // Stopped, or brought home: either way it must not be worked on there any more.
    let dropped =
        |(job, wish): (&String, &Wanted)| *wish != Wanted::Go && !part.left_out.contains(job);
    // One session works on all of them: it cannot go on without the one that was stopped.
    let cut = part.stage == Stage::Running && part.job_ids.iter().zip(&wishes).any(dropped);
    if cut || !wishes.contains(&Wanted::Go) {
        return stop(fleet, part, listing).await;
    }
    if part.stage == Stage::Running {
        return follow(fleet, part, listing?).await;
    }
    let unwanted = part.job_ids.iter().zip(&wishes);
    let unwanted = unwanted.filter(|(_, wish)| **wish != Wanted::Go);
    part.left_out = unwanted.map(|(job, _)| job.clone()).collect();
    start(fleet, parts, part, slots, listing?, count).await
}

/// The words a session starts with: the parts nobody dropped, numbered.
fn prompt(part: &Part) -> String {
    let wanted = part.steps.iter();
    let wanted = wanted.filter(|(job, _)| !part.left_out.contains(job));
    let lines = wanted
        .enumerate()
        .map(|(n, (_, line))| format!("\n{}. {line}", n + 1));
    let mut text = format!("{}{}", part.text, lines.collect::<String>());
    for branch in &part.after_branches {
        text = format!(
            "Phần trước ở nhánh origin/{branch}: fetch rồi merge nó trước khi làm.\n\n{text}"
        );
    }
    if part.worker.is_some() {
        text = format!("{text}\n\n{}", pa_orchestra::ask_notes_at_end());
    }
    text
}

/// What was to be resumed cannot be: a new session, which starts from the notebook it is told,
/// and from the branch its work on `old` went to.
pub(super) fn new_session(part: &mut Part, old: &str) {
    if part.resume {
        part.text = format!(
            "Việc trước của bạn ở nhánh origin/{old}: còn trên origin mà chưa gộp thì merge \
             nó.\n\n{}",
            part.text
        );
    }
    if part.session.is_some() {
        part.resume = false;
        part.session = pa_os::system::random_uuid().ok();
    }
}

/// The group does not go on. A running session is closed and its folder stays, with everything in
/// it: removing it would take files git does not see.
async fn stop(fleet: &dyn Fleet, part: &mut Part, listing: Option<&[Value]>) -> Option<Update> {
    if part.stage == Stage::Running {
        // A machine that is silent is asked again next time, never woken for this.
        awake(listing?, &part.machine)?;
        let args = json!([part.machine, part.slug]);
        fleet.call("stopTask", args).await.ok()?;
        part.stage = Stage::Over;
        // The others of the group end with it; the stopped one is already over.
        return Some(part.update(JobState::Stopped, Some(TOGETHER)));
    }
    part.stage = Stage::Over;
    None
}

/// Its result may be waiting on a machine that went to sleep: woken once for it, after a while.
async fn wake_once(fleet: &dyn Fleet, part: &mut Part, listing: &[Value]) {
    if part.tries.silent_since == 0.0 {
        part.tries.silent_since = now_ms().ceil();
    }
    let mut names = listing.iter().map(|entry| &entry["agent_id"]);
    let listed = names.any(|name| name == part.machine.as_str()) && !twin(listing, &part.machine);
    let waited = now_ms() - part.tries.silent_since;
    if listed && !part.tries.woken && waited >= WAKE_AFTER_MS {
        part.tries.woken = true;
        let _ = fleet.call("wakeMachine", json!([part.machine])).await;
    }
}

/// The question a session stopped at, as the machine shows it.
async fn asking(fleet: &dyn Fleet, part: &Part) -> Option<String> {
    let args = json!([part.machine, [part.slug]]);
    let all = fleet.call("peekAsking", args).await.ok()?;
    let question = all[part.slug.as_str()].as_str()?;
    Some(question.chars().take(QUESTION_CHARS).collect())
}

/// Why a part waits for the user: its session ended its turn, did not say it is done, and nothing
/// of it runs.
fn resting(part: &Part) -> Option<String> {
    let last = part.turn.as_ref()?.at_rest(now_ms())?;
    let last = if last.is_empty() {
        String::new()
    } else {
        format!(": {last}")
    };
    Some(format!("{RESTS}{last}"))
}

/// Where a session stands that was followed before that was kept: read once from the end of what
/// it said so far. Tried again when the machine does not answer.
async fn recall(fleet: &dyn Fleet, part: &mut Part) {
    if part.turn.is_some() {
        return;
    }
    let mut turn = Turn::default();
    let mut at = part.offset.saturating_sub(RECALL_BYTES);
    while at < part.offset {
        let args = json!([part.machine, part.slug, at]);
        let Ok(answer) = fleet.call("tailTask", args).await else {
            return;
        };
        let (text, next) = whole_lines(&answer, at);
        // Started inside a letter: each byte of the rest of it came as a mark three bytes long.
        let mut marks = text.chars();
        let marks = marks
            .by_ref()
            .take_while(|c| *c == char::REPLACEMENT_CHARACTER);
        let next = next.saturating_sub(2 * u64::try_from(marks.count()).unwrap_or(0));
        for line in text.lines() {
            turn.hear(line, now_ms());
        }
        if next <= at {
            break;
        }
        at = next;
    }
    part.turn = Some(turn);
}

/// The whole lines of one look, and where the next one starts: a cut line is read again.
fn whole_lines(answer: &Value, asked: u64) -> (&str, u64) {
    let text = answer["text"].as_str().unwrap_or_default();
    let whole = text.rfind('\n').map_or(0, |end| end + 1);
    let from = answer["from"].as_u64().unwrap_or(asked);
    (&text[..whole], from + u64::try_from(whole).unwrap_or(0))
}

/// Closes a session that has nothing left to do, or asks again later. Its folder stays.
async fn close(fleet: &dyn Fleet, part: &mut Part) {
    let args = json!([part.machine, part.slug]);
    if fleet.call("stopTask", args).await.is_err() {
        let session = (part.machine.clone(), part.slug.clone());
        part.left_behind.push(session);
    }
}

/// A part is done when its session says so; one that is gone, or whose agent left, without saying
/// so has failed.
async fn follow(fleet: &dyn Fleet, part: &mut Part, listing: &[Value]) -> Option<Update> {
    part.reachable = false;
    let was_silent = part.silent;
    part.silent = awake(listing, &part.machine).is_none();
    let Some(entry) = awake(listing, &part.machine) else {
        wake_once(fleet, part, listing).await;
        // A short sleep changes nothing: it waits for the same answer. That stays so when the
        // machine stays away, and is said.
        let short = now_ms() - part.tries.silent_since < WAKE_AFTER_MS;
        let (state, reason) = match resting(part) {
            None => (JobState::Run, ASLEEP.to_owned()),
            Some(why) if short => (JobState::Ask, why),
            Some(why) => (JobState::Ask, format!("{why} · {AWAY}")),
        };
        return Some(part.update(state, Some(&reason)));
    };
    part.tries.silent_since = 0.0;
    if was_silent {
        // Its sessions are reopened a while after it boots: none yet is not one lost.
        part.since = (now_ms() + BOOT_GRACE_MS).ceil();
    }
    recall(fleet, part).await;
    let mut proofs = Vec::new();
    let (lines, heard, changes) = tail(fleet, part, &mut proofs).await;
    let gone = !has_session(entry, &part.slug);
    // The fleet keeps a listing for a while: one taken before the session knows nothing of it.
    // `since` is ahead of the clock while a machine that is back reopens its sessions.
    let due = part.since <= now_ms() + 1.0;
    let lost = gone && due && entry["received_at"].as_f64() > Some(part.since);
    let (mut state, mut reason) = match heard {
        Some(Heard::Done) => (JobState::Done, None),
        Some(Heard::Left) => (JobState::Failed, Some(LEFT.to_owned())),
        Some(Heard::Works) if lost => (JobState::Failed, Some(LOST.to_owned())),
        _ => (JobState::Run, None),
    };
    if state != JobState::Run {
        part.stage = Stage::Over;
    }
    // Over, and its session would idle on and hold a place.
    if state != JobState::Run && !gone {
        close(fleet, part).await;
    }
    part.reachable = state == JobState::Run && !gone;
    // One that stopped to ask says nothing more; nothing is typed into its question.
    let quiet = part.reachable && lines.is_empty();
    if quiet && let Some(question) = asking(fleet, part).await {
        state = JobState::Ask;
        reason = Some(format!("{ASKING}: {question}"));
        part.reachable = false;
    } else if quiet && let Some(why) = resting(part) {
        // Said a look after its last words: a hook may still send it on. It sits at its prompt,
        // so a letter can be typed there.
        state = JobState::Ask;
        reason = Some(why);
    }
    let mut update = part.update(state, reason.as_deref());
    update.lines = lines;
    update.proofs = proofs;
    update.changes = changes;
    Some(update)
}

/// What a machine counted of its work: lines added, removed, and files.
type Counts = Option<(u32, u32, u32)>;

fn counts(said: &Value) -> Counts {
    let one = |key: &str| said[key].as_u64().and_then(|n| u32::try_from(n).ok());
    Some((one("added")?, one("removed")?, one("files")?))
}

/// What a machine says of its session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Heard {
    Works,
    /// It said it is finished.
    Done,
    /// Its agent has exited without saying so; an older `cloud-giao` never tells.
    Left,
}

fn heard(status: &Value) -> Heard {
    match status.as_str() {
        Some("xong") => Heard::Done,
        Some("het") => Heard::Left,
        _ => Heard::Works,
    }
}

/// What the session said since the last poll, where it stands (`None` where the machine cannot
/// tell), and what it counted.
async fn tail(
    fleet: &dyn Fleet,
    part: &mut Part,
    proofs: &mut Vec<(String, Proof)>,
) -> (Vec<String>, Option<Heard>, Counts) {
    let (mut lines, mut changes) = (Vec::new(), None);
    for _ in 0..MAX_LOOKS {
        let args = json!([part.machine, part.slug, part.offset]);
        let Ok(answer) = fleet.call("tailTask", args).await else {
            // What is left of a finished one is read the next time.
            return (lines, None, changes);
        };
        let now = heard(&answer["status"]);
        changes = counts(&answer["changes"]);
        let (text, next) = whole_lines(&answer, part.offset);
        let moved = next != part.offset;
        part.offset = next;
        for line in text.lines() {
            proofs.extend(part.proven(line));
            if let Some(turn) = &mut part.turn {
                turn.hear(line, now_ms());
            }
            lines.extend(said(line));
        }
        let skip = lines.len().saturating_sub(MAX_LINES);
        lines.drain(..skip);
        // One look answers only so much: an ended session is read to its end.
        if now == Heard::Works || !moved {
            return (lines, Some(now), changes);
        }
    }
    (lines, None, changes)
}

/// One line of a Claude Code transcript as the card shows it.
fn said(line: &str) -> Option<String> {
    let event: Value = serde_json::from_str(line).ok()?;
    if event["type"] != "assistant" {
        return None;
    }
    let blocks = event["message"]["content"].as_array()?;
    let shown = blocks
        .iter()
        .filter_map(|block| match block["type"].as_str() {
            Some("text") => block["text"].as_str().map(str::to_owned),
            Some("tool_use") => block["name"]
                .as_str()
                .map(|name| format!("{TOOL_MARK}{name}")),
            _ => None,
        });
    let shown = shown.collect::<Vec<_>>().join(" ");
    (!shown.trim().is_empty()).then_some(shown)
}

/// Whether two accounts have a machine of this name.
fn twin(listing: &[Value], name: &str) -> bool {
    let mut theirs = listing.iter().filter(|e| e["agent_id"] == name);
    theirs.any(|e| e["twin"] == true)
}

fn full(listing: &[Value], machine: &str) -> bool {
    awake(listing, machine).is_some_and(|e| sessions(e) >= MACHINE_SESSIONS)
}

/// The listing with one more session on the machine of a part that just started.
fn count_session(listing: Option<&mut [Value]>, part: &Part) {
    let mut entries = listing.into_iter().flatten();
    let entry = entries.find(|e| e["agent_id"] == part.machine.as_str());
    let tmux = entry.and_then(|e| e["tmux"].as_array_mut());
    let Some(tmux) = tmux else { return };
    if !tmux.iter().any(|one| one["name"] == part.slug.as_str()) {
        tmux.push(json!({ "name": part.slug }));
    }
}

/// The switched-on machines that lack nothing for this part's repository, as last seen.
async fn other_ready(
    fleet: &dyn Fleet,
    ready: &Probes,
    part: &Part,
    slots: &[Slot],
    listing: &[Value],
) -> Option<String> {
    let name = |e: &Value| e["agent_id"].as_str().unwrap_or_default().to_owned();
    let others = listing.iter().filter(|e| {
        let other = name(e);
        other != part.machine && slot(slots, &other).on && !twin(listing, &other)
    });
    let others: Vec<Value> = others.cloned().collect();
    let lacking = ready.lacking(fleet, &others, &part.repo).await;
    let mut ready = others.iter().map(name);
    let free = |one: &String| !lacking.contains_key(one) && !full(listing, one);
    ready.find(|one| free(one))
}

/// Sends the branch; a push that does not go through is tried again a few times.
async fn send_branch(part: &mut Part) -> Option<Update> {
    let sent = push(&part.dir, &part.head, &part.branch, PUSH_TIMEOUT).await;
    if sent.is_ok() {
        part.pushed = true;
        return None;
    }
    part.tries.pushes = part.tries.pushes.saturating_add(1);
    if part.tries.pushes < MAX_PUSHES {
        return Some(part.update(JobState::Wait, Some(NOT_PUSHED)));
    }
    part.stage = Stage::Over;
    Some(part.update(JobState::Failed, Some(NOT_PUSHED)))
}

/// What a failed `createTask` comes to; `None` when the session is there all the same. While the
/// machine cannot be seen the part waits: the session may have been made.
async fn not_created(fleet: &dyn Fleet, part: &mut Part, why: &str) -> Option<Update> {
    // A call that ran out of time may have started the session all the same.
    let again = fleet.call("readRunningTmux", json!([])).await.ok();
    let list = again.as_ref().and_then(|a| a["machines"].as_array());
    let Some(entry) = list.and_then(|list| awake(list, &part.machine)) else {
        return Some(part.update(JobState::Wait, Some(why)));
    };
    if has_session(entry, &part.slug) {
        return None;
    }
    if part.resume && why.contains(SESSION_GONE) {
        let old = part.back();
        new_session(part, &old);
        return Some(part.update(JobState::Wait, Some(why)));
    }
    if FOR_NOW.iter().any(|words| why.contains(words)) {
        return Some(part.update(JobState::Wait, Some(why)));
    }
    part.stage = Stage::Over;
    Some(part.update(JobState::Failed, Some(why)))
}

async fn start(
    fleet: &dyn Fleet,
    parts: &Parts,
    part: &mut Part,
    slots: &[Slot],
    listing: &[Value],
    count: u32,
) -> Option<Update> {
    if part.held {
        return Some(part.update(JobState::Wait, Some(ITS_TURN)));
    }
    let ready = &parts.ready;
    // Started already, by a call that seemed to fail or before a close: followed, not made twice.
    let there = awake(listing, &part.machine).filter(|_| !twin(listing, &part.machine));
    if there.is_some_and(|entry| has_session(entry, &part.slug)) {
        // The listing still shows the work before this one, under the same name.
        if (part.queued || part.resume) && !part.pushed {
            return Some(part.update(JobState::Wait, Some(ITS_TURN)));
        }
        part.pushed = true;
        part.stage = Stage::Running;
        part.since = now_ms().ceil();
        return Some(part.update(JobState::Run, None));
    }
    let mine = slot(slots, &part.machine);
    let mut moved = None;
    // A name two accounts have counts as off: which machine it would reach is a guess. Only such
    // a part leaves its machine: a new one means a new branch to agree to, so one that is merely
    // waiting would be stuck elsewhere.
    if !mine.on || twin(listing, &part.machine) {
        let Some(other) = other_ready(fleet, ready, part, slots, listing).await else {
            let mut names = listing.iter().filter_map(|e| e["agent_id"].as_str());
            if names.any(|n| slot(slots, n).on && !twin(listing, n)) {
                return Some(part.update(JobState::Wait, Some(NONE_READY)));
            }
            part.stage = Stage::Over;
            return Some(part.update(JobState::Failed, Some(NOWHERE)));
        };
        let old = part.back();
        part.machine = other;
        new_session(part, &old);
        moved = Some(MOVED);
    }
    // A worker does not wait for its old machine while another has room.
    if part.resume
        && moved.is_none()
        && (count >= mine.limit || full(listing, &part.machine))
        && let Some(other) = other_ready(fleet, ready, part, slots, listing).await
    {
        let old = part.back();
        part.machine = other;
        new_session(part, &old);
        moved = Some(MOVED);
    }
    // Asked for before a place is waited for, so the user can answer in time.
    if part.unlisted().is_some() {
        return Some(part.update(JobState::Wait, Some(moved.unwrap_or(NOT_AGREED))));
    }
    // After a move the count is of the old machine; the next poll counts again.
    if moved.is_some() || count >= mine.limit || full(listing, &part.machine) {
        return Some(part.update(JobState::Wait, Some(moved.unwrap_or(WAITING))));
    }
    let to = push_address(&part.dir).await;
    if to.map(|address| mark(&address)).ok() != Some(part.origin.clone()) {
        part.stage = Stage::Over;
        return Some(part.update(JobState::Failed, Some(ELSEWHERE)));
    }
    // Sent once: a machine that refuses for now is asked again every minute, and each push runs
    // the project's hook.
    if !part.pushed
        && let Some(update) = send_branch(part).await
    {
        return Some(update);
    }
    // Before the call, which may take minutes: after a restart the session is then its own.
    parts.record(part);
    let session = part.session.as_ref();
    let session = session.map(|id| json!({ "id": id, "resume": part.resume }));
    let args = json!([
        part.machine,
        part.repo,
        part.slug,
        prompt(part),
        part.engine,
        part.model,
        session
    ]);
    let sent = fleet.call("createTask", args).await;
    if let Err(why) = sent
        && let Some(update) = not_created(fleet, part, &why).await
    {
        return Some(update);
    }
    part.stage = Stage::Running;
    // Taken after the call: a listing from while it ran knows nothing of the session.
    // Whole milliseconds: a fraction does not survive the file unchanged.
    part.since = now_ms().ceil();
    Some(part.update(JobState::Run, None))
}

/// Where a group's records are kept, beside the conductors' file.
pub(super) fn file(beside: &Path) -> PathBuf {
    beside.with_file_name("remote.json")
}
