//! What each job's card says it changed: counted only for work that moves, and seldom.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use pa_orchestra::contract::changes::JobTotal;
use pa_orchestra::wire::{Job, JobState, Orchestra};

/// A job is counted again no sooner than this.
const RECOUNT: Duration = Duration::from_secs(15);

struct Counted {
    mark: String,
    at: Instant,
    total: Option<JobTotal>,
}

/// The last count of each job, kept for as long as a page looks.
#[derive(Default)]
pub(super) struct Tally(Mutex<HashMap<(String, String), Counted>>);

/// What shows that a job did something since it was counted: its state and its last line, and for
/// one given below how much its worker has said.
fn mark(job: &Job, orchestras: &[Orchestra]) -> String {
    let worker = orchestras
        .iter()
        .find(|one| Some(&one.id) == job.to.as_ref());
    let said = worker.and_then(|one| one.chat.last());
    format!(
        "{:?}|{}|{}",
        job.state,
        job.tail.last().map_or("", String::as_str),
        said.map_or("", |item| item.id.as_str())
    )
}

/// Never for a job that is not at work and never was; after that only once it moved.
fn due(counted: Option<(&str, Instant)>, running: bool, mark: &str, now: Instant) -> bool {
    match counted {
        None => running,
        Some((last, at)) => last != mark && now.duration_since(at) >= RECOUNT,
    }
}

impl Tally {
    /// The jobs of `orchestras` with files of their own here that are to be counted now.
    pub(super) fn due(
        &self,
        orchestras: &[Orchestra],
        now: Instant,
    ) -> Vec<(String, String, String)> {
        let counted = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let jobs = orchestras
            .iter()
            .flat_map(|o| o.jobs.iter().map(move |job| (o, job)));
        let here = |job: &Job| (job.branch.is_some() || job.to.is_some()) && job.machine.is_none();
        jobs.filter(|(_, job)| here(job))
            .filter_map(|(o, job)| {
                let key = (o.id.clone(), job.id.clone());
                let mark = mark(job, orchestras);
                let last = counted.get(&key).map(|c| (c.mark.as_str(), c.at));
                let running = matches!(job.state, JobState::Run | JobState::Ask);
                due(last, running, &mark, now).then_some((key.0, key.1, mark))
            })
            .collect()
    }

    /// A count that failed keeps the numbers it had: no answer is never "nothing changed".
    pub(super) fn keep(&self, id: String, job: String, mark: String, total: Option<JobTotal>) {
        let mut counted = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let at = Instant::now();
        let total = total.or_else(|| counted.remove(&(id.clone(), job.clone()))?.total);
        counted.insert((id, job), Counted { mark, at, total });
    }

    pub(super) fn totals(&self) -> Vec<JobTotal> {
        let counted = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut totals: Vec<JobTotal> = counted
            .values()
            .filter_map(|c| c.total.clone())
            .filter(|total| total.files > 0)
            .collect();
        totals.sort_by(|a, b| (&a.id, &a.job_id).cmp(&(&b.id, &b.job_id)));
        totals
    }
}

/// The counts of this run, then those kept on jobs: of a machine elsewhere, or of a run before.
pub(super) fn with_kept(mut counted: Vec<JobTotal>, orchestras: &[Orchestra]) -> Vec<JobTotal> {
    for orchestra in orchestras {
        for job in &orchestra.jobs {
            let known = |one: &JobTotal| one.id == orchestra.id && one.job_id == job.id;
            let Some(changes) = job.changes.filter(|c| c.files > 0) else {
                continue;
            };
            if counted.iter().any(known) {
                continue;
            }
            counted.push(JobTotal {
                id: orchestra.id.clone(),
                job_id: job.id.clone(),
                added: changes.added,
                removed: changes.removed,
                files: changes.files,
                worktree: String::new(),
                branch: job.branch.clone().unwrap_or_default(),
                at: changes.stale.then_some(changes.at),
            });
        }
    }
    counted.sort_by(|a, b| (&a.id, &a.job_id).cmp(&(&b.id, &b.job_id)));
    counted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counted_only_at_work_and_at_most_once_in_fifteen_seconds() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        // Off: never. At work: at once.
        assert!(!due(None, false, "a", at(0)));
        assert!(due(None, true, "a", at(0)));
        // Edits one after the other wait for the fifteen seconds.
        assert!(!due(Some(("a", at(0))), true, "b", at(14)));
        assert!(due(Some(("a", at(0))), true, "b", at(15)));
        // Nothing new: nothing to count. Its last step is counted once it ended.
        assert!(!due(Some(("a", at(0))), true, "a", at(60)));
        assert!(due(Some(("a", at(0))), false, "done", at(60)));
    }

    #[test]
    fn a_job_given_below_is_counted_again_when_its_worker_said_something() {
        let all = |said: &[&str]| -> Vec<Orchestra> {
            let chat: Vec<_> = said
                .iter()
                .map(
                    |text| serde_json::json!({ "id": text, "at": 1, "kind": "text", "text": text }),
                )
                .collect();
            serde_json::from_value(serde_json::json!([
                { "id": "o1", "name": "n", "folder": "/x", "look": 0, "state": "idle", "chat": [],
                    "jobs": [{ "id": "j1", "title": "t", "after": [], "state": "run", "tail": [], "to": "w" }] },
                { "id": "w", "name": "w", "folder": "/x", "look": 0, "state": "running",
                    "chat": chat, "jobs": [] },
            ]))
            .expect("orchestras")
        };
        let tally = Tally::default();
        let now = Instant::now();
        let first = tally.due(&all(&["a"]), now);
        assert_eq!(first.len(), 1);
        let (id, job, mark) = first[0].clone();
        tally.keep(id, job, mark, None);
        let later = Instant::now() + RECOUNT;
        assert!(tally.due(&all(&["a"]), later).is_empty());
        assert_eq!(tally.due(&all(&["a", "b"]), later).len(), 1);
    }

    #[test]
    fn kept_numbers_show_after_a_restart_and_old_ones_say_when() {
        let job = |id: &str, stale: bool| {
            serde_json::json!({ "id": id, "title": id, "after": [], "state": "done", "tail": [],
                "branch": "b", "changes": { "added": 5, "removed": 1, "files": 2, "at": 77,
                    "stale": stale } })
        };
        let one: Orchestra = serde_json::from_value(serde_json::json!({
            "id": "o1", "name": "n", "folder": "/x", "look": 0, "state": "idle", "chat": [],
            "jobs": [job("j1", false), job("j2", true)] }))
        .expect("an orchestra");
        // Nothing counted yet in this run.
        let shown = with_kept(Vec::new(), std::slice::from_ref(&one));
        let said: Vec<_> = shown
            .iter()
            .map(|t| (t.job_id.as_str(), t.added, t.at))
            .collect();
        assert_eq!(said, [("j1", 5, None), ("j2", 5, Some(77))]);
        // A count of this run is the newer one.
        let mut fresh = shown[0].clone();
        fresh.added = 9;
        let shown = with_kept(vec![fresh], &[one]);
        assert_eq!((shown.len(), shown[0].added), (2, 9));
    }
}
