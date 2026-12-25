//! Jobs that run on another machine: the app follows them and says what it sees.

use serde_json::json;

use super::{Conductor, Effect};
use crate::wire::{JobState, LogKind};

/// What was seen of a group of jobs on another machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteUpdate {
    /// The jobs of the group.
    pub job_ids: Vec<String>,
    /// Where they are now.
    pub machine: String,
    /// Where they stand.
    pub state: JobState,
    /// A word about it, for the card.
    pub reason: Option<String>,
    /// The branch the machine works on.
    pub branch: Option<String>,
    /// A branch the user has to agree to before anything is pushed.
    pub consent: Option<String>,
    /// Newly said there.
    pub lines: Vec<String>,
}

impl Conductor {
    /// Takes over what was seen. A job the user stopped, or brought home, is left alone. The
    /// conductor hears of a group that ended, once.
    pub fn remote(&mut self, seen: &RemoteUpdate, now: i64) -> Vec<Effect> {
        let mut ended = Vec::new();
        let mut changed = false;
        for job in &mut self.jobs {
            let ours = seen.job_ids.contains(&job.wire.id);
            let over = matches!(
                job.wire.state,
                JobState::Done | JobState::Stopped | JobState::Failed
            );
            if !ours || over || job.wire.machine.is_none() {
                continue;
            }
            let before = job.wire.clone();
            job.wire.machine = Some(seen.machine.clone());
            job.wire.reason = seen.reason.clone().or_else(|| job.wire.reason.take());
            job.wire.branch = seen.branch.clone().or_else(|| job.wire.branch.take());
            job.wire.consent.clone_from(&seen.consent);
            for line in &seen.lines {
                job.log(LogKind::Text, line, now);
            }
            match seen.state {
                JobState::Done => {
                    job.end(JobState::Done, now);
                    ended.push(format!("\"{}\"", job.wire.title));
                }
                JobState::Stopped => job.end(JobState::Stopped, now),
                JobState::Failed => {
                    job.blame(seen.reason.as_deref());
                    job.end(JobState::Failed, now);
                }
                JobState::Run if job.wire.state != JobState::Run => job.start(now),
                other => job.wire.state = other,
            }
            changed |= job.wire != before || !seen.lines.is_empty();
        }
        if changed {
            self.changed();
        }
        match (&seen.branch, ended.is_empty()) {
            (Some(branch), false) => self.tell_ended(&ended.join(", "), &seen.machine, branch),
            _ => Vec::new(),
        }
    }

    fn tell_ended(&mut self, parts: &str, machine: &str, branch: &str) -> Vec<Effect> {
        let words = format!(
            "Các phần {parts} đã xong ở máy {machine}, trên nhánh origin/{branch}. Chạy \
             `git fetch origin {branch}`, xem thay đổi, rồi gộp (app sẽ hỏi người dùng)."
        );
        let line = json!({ "type": "user", "message": { "role": "user", "content": words } });
        self.deliver(line.to_string())
    }
}
