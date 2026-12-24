//! The parts of approved plans that run on other machines: kept on disk, started while their
//! machine has room, and followed. A silent machine is unknown, never free and never failed.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use pa_orchestra::contract::route::{HOME, Slot};
use pa_orchestra::wire::JobState;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::cloud::{Fleet, now_ms, push};

const PUSH_TIMEOUT: Duration = Duration::from_mins(2);
/// Children at once, where the user set nothing.
pub(super) const HOME_LIMIT: u32 = 3;
const REMOTE_LIMIT: u32 = 2;
/// The newest text kept of one poll.
const MAX_LINES: usize = 50;

const WAITING: &str = "Đợi máy còn chỗ";
const ASLEEP: &str = "Chưa rõ: máy đang im lặng";
const MOVED: &str = "Máy cũ đã tắt, chuyển sang máy này";
const NOWHERE: &str = "Máy đã tắt và không còn máy khác";
const NOT_PUSHED: &str = "Không đẩy được nhánh lên origin";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Stage {
    Waiting,
    Running,
    Over,
}

/// One group of parts on one machine: one session, one branch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    pub(super) slug: String,
    pub(super) engine: String,
    pub(super) text: String,
    pub(super) stage: Stage,
    /// When its session was started.
    pub(super) since: f64,
    /// How far its text was read.
    pub(super) offset: u64,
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
    pub(super) lines: Vec<String>,
}

/// What the user wants of a job now, as the conductor holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Wanted {
    Go,
    Stop,
    /// Gone, brought home or done with: the record goes.
    Forget,
}

impl Part {
    fn update(&self, state: JobState, reason: Option<&str>) -> Update {
        Update {
            orchestra: self.orchestra.clone(),
            job_ids: self.job_ids.clone(),
            machine: self.machine.clone(),
            state,
            reason: reason.map(str::to_owned),
            branch: (self.stage != Stage::Waiting)
                .then(|| format!("cloud/{}-{}", self.machine, self.slug)),
            lines: Vec::new(),
        }
    }
}

pub(super) fn slot(slots: &[Slot], machine: &str) -> Slot {
    let found = slots.iter().find(|slot| slot.machine == machine);
    found.cloned().unwrap_or_else(|| Slot {
        machine: machine.to_owned(),
        on: true,
        limit: if machine == HOME {
            HOME_LIMIT
        } else {
            REMOTE_LIMIT
        },
    })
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

pub(super) struct Parts {
    file: PathBuf,
    all: Mutex<Vec<Part>>,
    /// One poll at a time: two would start a waiting part twice.
    polling: tokio::sync::Mutex<()>,
}

impl Parts {
    pub(super) fn new(file: PathBuf) -> Self {
        let text = std::fs::read(&file).ok();
        let all = text.and_then(|text| serde_json::from_slice(&text).ok());
        Self {
            file,
            all: Mutex::new(all.unwrap_or_default()),
            polling: tokio::sync::Mutex::default(),
        }
    }

    pub(super) fn all(&self) -> Vec<Part> {
        lock(&self.all).clone()
    }

    pub(super) fn busy(&self) -> bool {
        lock(&self.all).iter().any(|part| part.stage != Stage::Over)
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

    /// Moves a group that has not started; `false` when the job is in no such group.
    pub(super) fn move_to(&self, orchestra: &str, job: &str, machine: &str) -> bool {
        let mut all = lock(&self.all);
        let found = all.iter_mut().find(|part| {
            let theirs = part.orchestra == orchestra && part.job_ids.iter().any(|j| j == job);
            theirs && part.stage == Stage::Waiting
        });
        let moved = found.map(|part| machine.clone_into(&mut part.machine));
        drop(all);
        self.save();
        moved.is_some()
    }

    fn save(&self) {
        let Ok(text) = serde_json::to_vec(&*lock(&self.all)) else {
            return;
        };
        let next = self.file.with_extension("tmp");
        if std::fs::write(&next, text).is_ok() && std::fs::rename(&next, &self.file).is_err() {
            eprintln!("[Orchestra] the list of remote parts was not saved");
        }
    }

    /// Looks at every group once: ends, stops, moves and starts what is due.
    pub(super) async fn poll(
        &self,
        fleet: &dyn Fleet,
        slots: &[Slot],
        wanted: &(dyn Fn(&str, &str) -> Wanted + Sync),
    ) -> Vec<Update> {
        let _one = self.polling.lock().await;
        let listing = fleet.call("readRunningTmux", json!([])).await;
        let listing = listing.ok().map(|answer| {
            let machines = answer["machines"].as_array().cloned();
            machines.unwrap_or_default()
        });
        let mut parts = self.all();
        for part in &mut parts {
            revive(part, wanted);
        }
        let known: HashSet<String> = parts.iter().map(|part| part.slug.clone()).collect();
        let mut updates = Vec::new();
        // Running ones first: what ends now frees a place for one that waits.
        for stage in [Stage::Running, Stage::Waiting] {
            for at in 0..parts.len() {
                if parts[at].stage != stage {
                    continue;
                }
                let count = running_on(&parts, &parts[at].machine);
                let found = step(
                    fleet,
                    &mut parts[at],
                    slots,
                    listing.as_deref(),
                    wanted,
                    count,
                );
                updates.extend(found.await);
            }
        }
        parts.retain(|part| {
            let mut jobs = part.job_ids.iter();
            jobs.any(|job| wanted(&part.orchestra, job) != Wanted::Forget)
        });
        // Parts added while this poll ran are kept.
        let mut now = lock(&self.all);
        parts.extend(now.drain(..).filter(|part| !known.contains(&part.slug)));
        *now = parts;
        drop(now);
        self.save();
        updates
    }
}

/// A part that is over and wanted again starts anew, under a new name: the old folder is there.
fn revive(part: &mut Part, wanted: &(dyn Fn(&str, &str) -> Wanted + Sync)) {
    let mut jobs = part.job_ids.iter();
    if part.stage == Stage::Over && jobs.any(|job| wanted(&part.orchestra, job) == Wanted::Go) {
        part.stage = Stage::Waiting;
        part.slug.push_str("-r");
        part.offset = 0;
    }
}

fn running_on(parts: &[Part], machine: &str) -> u32 {
    let here = parts
        .iter()
        .filter(|part| part.stage == Stage::Running && part.machine == machine);
    u32::try_from(here.count()).unwrap_or(u32::MAX)
}

async fn step(
    fleet: &dyn Fleet,
    part: &mut Part,
    slots: &[Slot],
    listing: Option<&[Value]>,
    wanted: &(dyn Fn(&str, &str) -> Wanted + Sync),
    count: u32,
) -> Option<Update> {
    let wishes: Vec<Wanted> = part
        .job_ids
        .iter()
        .map(|job| wanted(&part.orchestra, job))
        .collect();
    if wishes.iter().all(|wish| *wish == Wanted::Forget) {
        return None;
    }
    if !wishes.contains(&Wanted::Go) {
        return stop(fleet, part, listing).await;
    }
    match part.stage {
        Stage::Running => follow(fleet, part, listing?).await,
        _ => start(fleet, part, slots, listing?, count).await,
    }
}

/// The user stopped every part of the group. A running session is closed after its branch is
/// pushed, so committed work is not lost.
async fn stop(fleet: &dyn Fleet, part: &mut Part, listing: Option<&[Value]>) -> Option<Update> {
    if part.stage == Stage::Running {
        // A machine that is silent is asked again next time, never woken for this.
        awake(listing?, &part.machine)?;
        let args = json!([part.machine, part.slug, true]);
        fleet.call("cleanTask", args).await.ok()?;
    }
    part.stage = Stage::Over;
    None
}

async fn follow(fleet: &dyn Fleet, part: &mut Part, listing: &[Value]) -> Option<Update> {
    let Some(entry) = awake(listing, &part.machine) else {
        return Some(part.update(JobState::Run, Some(ASLEEP)));
    };
    let lines = tail(fleet, part).await;
    let gone = !has_session(entry, &part.slug);
    // The fleet keeps a listing for a while: one taken before the session knows nothing of it.
    let state = if gone && entry["received_at"].as_f64() > Some(part.since) {
        part.stage = Stage::Over;
        JobState::Done
    } else {
        JobState::Run
    };
    let mut update = part.update(state, None);
    update.lines = lines;
    Some(update)
}

/// What the session said since the last poll; nothing where the machine cannot tell.
async fn tail(fleet: &dyn Fleet, part: &mut Part) -> Vec<String> {
    let args = json!([part.machine, part.slug, part.offset]);
    let Ok(answer) = fleet.call("tailTask", args).await else {
        return Vec::new();
    };
    let text = answer["text"].as_str().unwrap_or_default();
    // Only whole lines count: a cut one is read again from its start.
    let whole = text.rfind('\n').map_or(0, |end| end + 1);
    let next = answer["from"].as_u64().unwrap_or(part.offset);
    part.offset = next + u64::try_from(whole).unwrap_or(0);
    let mut lines: Vec<String> = text[..whole].lines().filter_map(said).collect();
    let skip = lines.len().saturating_sub(MAX_LINES);
    lines.split_off(skip)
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
            Some("tool_use") => block["name"].as_str().map(|name| format!("→ {name}")),
            _ => None,
        });
    let shown = shown.collect::<Vec<_>>().join(" ");
    (!shown.trim().is_empty()).then_some(shown)
}

async fn start(
    fleet: &dyn Fleet,
    part: &mut Part,
    slots: &[Slot],
    listing: &[Value],
    count: u32,
) -> Option<Update> {
    let mine = slot(slots, &part.machine);
    let mut moved = None;
    if !mine.on {
        let mut others = listing.iter().filter_map(|e| e["agent_id"].as_str());
        let Some(other) = others.find(|name| slot(slots, name).on) else {
            part.stage = Stage::Over;
            return Some(part.update(JobState::Failed, Some(NOWHERE)));
        };
        other.clone_into(&mut part.machine);
        moved = Some(MOVED);
    }
    // After a move the count is of the old machine; the next poll counts again.
    if moved.is_some() || count >= mine.limit {
        return Some(part.update(JobState::Wait, Some(moved.unwrap_or(WAITING))));
    }
    if push(&part.dir, &part.head, &part.branch, PUSH_TIMEOUT)
        .await
        .is_err()
    {
        part.stage = Stage::Over;
        return Some(part.update(JobState::Failed, Some(NOT_PUSHED)));
    }
    let since = now_ms();
    let args = json!([part.machine, part.repo, part.slug, part.text, part.engine]);
    let sent = fleet.call("createTask", args).await;
    if let Err(why) = sent {
        // A call that ran out of time may have started the session all the same.
        let again = fleet.call("readRunningTmux", json!([])).await.ok();
        let there = again.as_ref().and_then(|answer| {
            let list = answer["machines"].as_array()?;
            awake(list, &part.machine)
        });
        if !there.is_some_and(|entry| has_session(entry, &part.slug)) {
            part.stage = Stage::Over;
            return Some(part.update(JobState::Failed, Some(&why)));
        }
    }
    part.stage = Stage::Running;
    part.since = since;
    Some(part.update(JobState::Run, None))
}

/// Where a group's records are kept, beside the conductors' file.
pub(super) fn file(beside: &Path) -> PathBuf {
    beside.with_file_name("remote.json")
}
