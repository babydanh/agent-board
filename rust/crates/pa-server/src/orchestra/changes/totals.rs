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

/// What shows that a job did something since it was counted: its state and its last line.
fn mark(job: &Job) -> String {
    format!(
        "{:?}|{}",
        job.state,
        job.tail.last().map_or("", String::as_str)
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
    /// The jobs of `orchestras` with a worktree here that are to be counted now.
    pub(super) fn due(
        &self,
        orchestras: &[Orchestra],
        now: Instant,
    ) -> Vec<(String, String, String)> {
        let counted = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let jobs = orchestras
            .iter()
            .flat_map(|o| o.jobs.iter().map(move |job| (o, job)));
        jobs.filter(|(_, job)| job.branch.is_some() && job.machine.is_none())
            .filter_map(|(o, job)| {
                let key = (o.id.clone(), job.id.clone());
                let mark = mark(job);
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
}
