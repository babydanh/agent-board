//! What the user does to one job: stop it, drop it, go on with it.

use serde_json::{Value, json};

use super::{Conductor, Effect, MAX_QUEUED, NO_JOB, TOO_MANY};
use crate::wire::{ChatBody, JobState, LogKind};

const NOT_RUNNING: &str = "Việc này không chạy";
const NOT_STOPPED: &str = "Chỉ làm tiếp việc đã dừng hoặc lỗi";
const NOT_OVER: &str = "Việc chưa xong thì chưa xoá được: dừng nó trước";
const STOP_REFUSED: &str = "Không dừng được việc";
const NOT_DROPPED: &str = "Phần này đã xong, không còn gì để dừng";
const SAME_TITLE: &str = "Nhiều phần trùng tên: gọi bằng mã trong ngoặc mà read_work ghi";
/// Starts the `request_id` of a stop, so its refusal is told from other answers.
const STOP_PREFIX: &str = "stop-";
const MAX_TASK: usize = 100;

impl Conductor {
    /// Stops one job; the others go on. A planned one is dropped.
    ///
    /// # Errors
    /// There is no such job, or it does not run.
    pub fn stop_job(&mut self, id: &str, now: i64) -> Result<Vec<Effect>, &'static str> {
        let job = self.jobs.iter_mut().find(|job| job.wire.id == id);
        let job = job.ok_or(NO_JOB)?;
        // A stopped part asks to push nothing.
        job.wire.consent = None;
        // Given below: the service takes it back there.
        if job.wire.to.is_some() && !job.over() {
            job.end(JobState::Stopped, now);
            self.changed();
            return Ok(Vec::new());
        }
        // Another machine has it: what follows it there closes the session.
        if job.wire.machine.is_some()
            && !matches!(
                job.wire.state,
                JobState::Done | JobState::Stopped | JobState::Failed
            )
        {
            job.end(JobState::Stopped, now);
            self.changed();
            return Ok(Vec::new());
        }
        if job.wire.state == JobState::Wait {
            job.end(JobState::Stopped, now);
            let title = job.wire.title.clone();
            self.consent.revoke(id, &title);
            self.places.forget(&title);
            return Ok(self.tell_dropped(&title));
        }
        if !job.wire.state.is_active() {
            return Err(NOT_RUNNING);
        }
        // A second press while the first is on its way.
        if job.stopping {
            return Ok(Vec::new());
        }
        let task = job.task.clone().ok_or(NOT_RUNNING)?;
        job.stopping = true;
        let line = json!({ "type": "control_request", "request_id": format!("{STOP_PREFIX}{task}"),
            "request": { "subtype": "stop_task", "task_id": task } });
        Ok(self.write(line.to_string()))
    }

    /// Takes a job that is over from the list, or all that are.
    ///
    /// # Errors
    /// There is no such job, or it is not over.
    pub fn forget_job(&mut self, id: Option<&str>) -> Result<Vec<Effect>, &'static str> {
        let mut named = self
            .jobs
            .iter()
            .filter(|job| id.is_none_or(|id| job.wire.id == id))
            .peekable();
        named.peek().ok_or(NO_JOB)?;
        if !named.any(super::Entry::over) {
            return Err(NOT_OVER);
        }
        self.keep_jobs(|job| !job.over() || id.is_some_and(|id| job.wire.id != id));
        self.changed();
        Ok(Vec::new())
    }

    /// The conductor takes back a part of its own, by its id or its title: one that runs or waits
    /// stops, one that failed or was stopped leaves the list.
    ///
    /// # Errors
    /// There is no such part, several have that title, or it is done.
    pub fn drop_own(&mut self, part: &str, now: i64) -> Result<Vec<Effect>, &'static str> {
        let named = |job: &&super::Entry| job.wire.id == part || job.wire.title == part;
        let mut all = self.jobs.iter().filter(named);
        let job = all.next().ok_or(NO_JOB)?;
        if all.next().is_some() {
            return Err(SAME_TITLE);
        }
        let (id, title) = (job.wire.id.clone(), job.wire.title.clone());
        match job.wire.state {
            JobState::Failed | JobState::Stopped => return self.forget_job(Some(&id)),
            JobState::Run | JobState::Ask => return self.stop_job(&id, now),
            JobState::Done => return Err(NOT_DROPPED),
            JobState::Wait => {}
        }
        for job in self.jobs.iter_mut().filter(|job| job.wire.id == id) {
            job.wire.consent = None;
            job.end(JobState::Stopped, now);
        }
        self.consent.revoke(&id, &title);
        self.places.forget(&title);
        self.changed();
        Ok(Vec::new())
    }

    /// Only a live process can still start a planned part.
    fn tell_dropped(&mut self, title: &str) -> Vec<Effect> {
        self.changed();
        // With lines waiting for the next process, this one must follow them.
        if self.queued.is_empty() && self.process.as_ref().is_none_or(|p| p.closing) {
            return Vec::new();
        }
        let words = format!("Người dùng đã bỏ phần \"{title}\": đừng chạy phần này.");
        self.deliver(user_line(&words))
    }

    /// Claude Code (or omp) could not stop a job: the user hears it and may press again.
    pub(super) fn on_response(&mut self, event: &Value, now: i64) {
        let response = &event["response"];
        let task = response["request_id"].as_str();
        let Some(task) = task.and_then(|id| id.strip_prefix(STOP_PREFIX)) else {
            return;
        };
        if response["subtype"] != "error" {
            return;
        }
        let job = self
            .jobs
            .iter_mut()
            .find(|j| j.task.as_deref() == Some(task));
        // One that ended meanwhile has nothing left to stop.
        let Some(job) = job.filter(|job| job.wire.state.is_active()) else {
            return;
        };
        job.stopping = false;
        let title = job.wire.title.clone();
        self.fail(&format!("{STOP_REFUSED} \"{title}\""), now);
    }

    /// Asks the conductor to go on with a stopped or failed job. It waits until its subagent starts.
    ///
    /// # Errors
    /// There is no such job, it is not stopped or failed, or too much waits already.
    pub fn continue_job(
        &mut self,
        id: &str,
        home: bool,
        now: i64,
    ) -> Result<Vec<Effect>, &'static str> {
        if self.queued.len() >= MAX_QUEUED {
            return Err(TOO_MANY);
        }
        let active = self.is_active();
        let job = self.jobs.iter_mut().find(|job| job.wire.id == id);
        let job = job.ok_or(NO_JOB)?;
        if !matches!(job.wire.state, JobState::Stopped | JobState::Failed) {
            return Err(NOT_STOPPED);
        }
        if job.wire.machine.is_some() && !home {
            // The same machine takes it up again.
            job.wire.state = JobState::Wait;
            job.wire.ended_at = None;
            job.wire.error = None;
            self.changed();
            return Ok(Vec::new());
        }
        // Its worker had it on another machine: brought home, it is the worker's again.
        if home && let Some(worker) = self.away.remove(id) {
            job.wire.to = Some(worker);
            job.wire.machine = None;
        }
        // Given below: it is sent down again, not run here beside them.
        if job.wire.to.is_some() {
            job.wire.state = JobState::Wait;
            job.wire.ended_at = None;
            job.wire.error = None;
            job.log(LogKind::User, "Làm tiếp", now);
            self.changed();
            return Ok(Vec::new());
        }
        let title = job.wire.title.clone();
        let mut words = going_on(&title, job.task.as_deref(), job.wire.branch.as_deref());
        if home {
            words += " Người dùng muốn phần này chạy ở máy này, đừng đưa nó sang máy khác.";
            job.wire.machine = None;
        }
        job.wire.state = JobState::Wait;
        job.wire.ended_at = None;
        job.wire.error = None;
        job.stopping = false;
        job.tool_use = None;
        job.resuming = true;
        job.log(LogKind::User, "Làm tiếp", now);
        if !active {
            // The others that failed or stopped keep their cards and their buttons.
            self.keep_jobs(|job| job.wire.state != JobState::Done);
            self.ended.clear();
            self.follows.clear();
        }
        self.error = None;
        self.signed_out = false;
        self.approve_again(&title);
        let text = format!("Làm tiếp: {title}");
        self.say(ChatBody::User { text }, now);
        Ok(self.deliver(user_line(&words)))
    }
}

fn going_on(title: &str, task: Option<&str>, branch: Option<&str>) -> String {
    let mut words = format!("Làm tiếp phần \"{title}\" đã dừng hoặc lỗi.");
    // The engine's own name of the agent, quoted only when it is a plain one.
    let plain = |task: &&str| {
        task.len() <= MAX_TASK
            && task
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    if let Some(task) = task.filter(plain) {
        words += " Nếu còn agent ";
        words += task;
        words += " thì gửi tiếp cho nó bằng SendMessage; nếu không thì mở agent mới với đúng tên phần đó.";
    }
    if let Some(branch) = branch {
        words += " Việc đã commit nằm ở nhánh ";
        words += branch;
        words += ": làm tiếp từ commit cuối của nhánh đó, đừng làm lại từ đầu.";
    }
    words
}

fn user_line(words: &str) -> String {
    json!({ "type": "user", "message": { "role": "user", "content": words } }).to_string()
}
