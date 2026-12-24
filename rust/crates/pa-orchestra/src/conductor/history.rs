//! The jobs a conductor remembers: they survive their turn and a restart.

use super::Conductor;
use crate::job::Child;
use crate::wire::JobState;

/// Jobs remembered per conductor. Those with a worktree are dropped last: without its record a
/// worktree can no longer be cleaned up.
const MAX_HISTORY: usize = 200;

impl Conductor {
    /// What is remembered of the jobs, the oldest first.
    #[must_use]
    pub fn children(&self) -> &[Child] {
        &self.history
    }

    /// Writes down the job at `at` as it is now.
    pub(super) fn record(&mut self, at: usize) {
        let child = self.jobs[at].remembered();
        // A job that goes on in a new worktree keeps the record of the old one too.
        let same = |old: &&mut Child| {
            old.job == child.job && (old.folder.is_none() || old.folder == child.folder)
        };
        match self.history.iter_mut().find(same) {
            Some(old) => *old = child,
            None => self.history.push(child),
        }
        if self.history.len() > MAX_HISTORY {
            let plain = self.history.iter().position(|old| old.folder.is_none());
            self.history.remove(plain.unwrap_or(0));
        }
    }
}

/// What ran when the app ended reads as stopped.
pub(super) fn restored(mut history: Vec<Child>) -> Vec<Child> {
    for child in &mut history {
        if matches!(child.state, JobState::Wait | JobState::Run | JobState::Ask) {
            child.state = JobState::Stopped;
        }
    }
    history
}
