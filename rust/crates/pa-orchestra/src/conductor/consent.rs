//! The plan waits for the user's press; until then, and beyond what it listed, no child starts.

use std::collections::HashSet;

use serde_json::{Value, json};

use super::{Conductor, Effect};
use crate::wire::{ChatBody, JobState, Plan};
use crate::{job, permission, plan, question};

const NO_PLAN: &str = "Kế hoạch này không còn chờ nữa";
/// Told to the model, in the place of starting a child.
const NOT_YET: &str = "No child may start yet. Print the whole plan as one ```plan block if you have \
not, then end your turn and wait: the user starts the parts from the app.";
const NOT_LISTED: &str = "This part is not in the plan the user approved. To add work, print a new \
```plan block and wait for the user.";
/// The calls that start a child: Claude Code's and omp's.
const STARTS: [&str; 3] = ["Agent", "Task", "task"];

#[derive(Debug)]
pub(super) struct Consent {
    /// Ask before children start.
    ask: bool,
    pending: Option<Plan>,
    /// Titles of the parts a press let start on this computer.
    approved: HashSet<String>,
}

impl Default for Consent {
    fn default() -> Self {
        Self {
            ask: true,
            pending: None,
            approved: HashSet::new(),
        }
    }
}

impl Consent {
    pub(super) fn pending(&self) -> Option<&Plan> {
        self.pending.as_ref()
    }
}

/// The short names a starting call gives its children.
fn titles(input: &Value) -> Vec<String> {
    let one = |value: &Value| value["description"].as_str().map(job::title_of);
    match input["tasks"].as_array() {
        Some(tasks) => tasks
            .iter()
            .map(|task| one(task).unwrap_or_default())
            .collect(),
        None => one(input).into_iter().collect(),
    }
}

impl Conductor {
    /// The switch "ask before splitting work".
    pub fn set_ask_plan(&mut self, ask: bool) {
        self.consent.ask = ask;
    }

    pub(super) fn offer_plan(&mut self, entries: &[plan::Entry], jobs: &[String]) {
        self.consent.approved.clear();
        if !self.consent.ask {
            return;
        }
        let id_of = |name: &String| {
            let at = entries.iter().position(|entry| entry.id == *name)?;
            jobs.get(at).cloned()
        };
        let parts = entries
            .iter()
            .zip(jobs)
            .map(|(entry, job_id)| crate::wire::PlanPart {
                job_id: job_id.clone(),
                title: job::title_of(&entry.title),
                after: entry.after.iter().filter_map(id_of).collect(),
                files: entry.files.clone(),
                heavy: entry.heavy,
                home: entry.home,
                task: entry.task.clone(),
            });
        let parts = parts.collect();
        let plan_id = self.new_id('p');
        self.consent.pending = Some(Plan { plan_id, parts });
    }

    /// The answer to a request that would start a child; `None` for any other request.
    pub(super) fn gate_child(&mut self, request_id: &str, request: &Value) -> Option<Vec<Effect>> {
        let tool = request["tool_name"].as_str()?;
        if !STARTS.contains(&tool) {
            return None;
        }
        // A child of a child belongs to a part that was let start.
        let nested = !request["agent_id"].is_null();
        let refusal = if !self.consent.ask || nested {
            None
        } else if self.consent.pending.is_some() || self.consent.approved.is_empty() {
            Some(NOT_YET)
        } else {
            let asked = titles(&request["input"]);
            let listed = |title: &String| self.consent.approved.contains(title);
            (asked.is_empty() || !asked.iter().all(listed)).then_some(NOT_LISTED)
        };
        if let Some(why) = refusal {
            return Some(self.write(question::deny(request_id, why)));
        }
        if !nested {
            // A press lets each part start once.
            for title in titles(&request["input"]) {
                self.consent.approved.remove(&title);
            }
        }
        if permission::users_own_ask(request) {
            return None;
        }
        Some(self.write(question::allow(request_id, &request["input"])))
    }

    /// The user asked for this part once more.
    pub(super) fn approve_again(&mut self, title: &str) {
        self.consent.approved.insert(title.to_owned());
    }

    /// A new conversation: what was agreed in the old one is over.
    pub(super) fn forget_consent(&mut self) {
        self.consent.pending = None;
        self.consent.approved.clear();
    }

    /// The user pressed run. `remote`: (job id, machine, why) of the parts that run elsewhere.
    ///
    /// # Errors
    /// The plan is not the one that waits: another came, or it was already answered.
    pub fn approve(
        &mut self,
        plan_id: &str,
        remote: &[(String, String, String)],
        now: i64,
    ) -> Result<Vec<Effect>, &'static str> {
        let plan = self.answer_plan(plan_id)?;
        for (job_id, machine, why) in remote {
            if let Some(job) = self.jobs.iter_mut().find(|job| job.wire.id == *job_id) {
                job.wire.machine = Some(machine.clone());
                job.wire.reason = Some(why.clone());
            }
        }
        let away = |id: &str| remote.iter().any(|(job_id, ..)| job_id == id);
        let quoted = |here: bool| {
            let parts = plan.parts.iter().filter(|part| away(&part.job_id) != here);
            let names: Vec<String> = parts.map(|part| format!("\"{}\"", part.title)).collect();
            names.join(", ")
        };
        let (here, there) = (quoted(true), quoted(false));
        let titles = plan.parts.iter().filter(|part| !away(&part.job_id));
        self.consent.approved = titles.map(|part| part.title.clone()).collect();
        let mut words = "Người dùng đã bấm Chạy.".to_owned();
        if !here.is_empty() {
            words = [
                &words,
                " Bắt đầu các phần này, đúng thứ tự trong kế hoạch: ",
                &here,
                ".",
            ]
            .concat();
        }
        if !there.is_empty() {
            words = [
                &words,
                " Các phần ",
                &there,
                " chạy ở máy khác: đừng tự chạy chúng.",
            ]
            .concat();
        }
        self.say(
            ChatBody::User {
                text: "Chạy".to_owned(),
            },
            now,
        );
        let line = json!({ "type": "user", "message": { "role": "user", "content": words } });
        Ok(self.deliver(line.to_string()))
    }

    /// The user does not want the plan.
    ///
    /// # Errors
    /// As for [`Conductor::approve`].
    pub fn drop_plan(&mut self, plan_id: &str, now: i64) -> Result<Vec<Effect>, &'static str> {
        let plan = self.answer_plan(plan_id)?;
        for job in &mut self.jobs {
            let listed = plan.parts.iter().any(|part| part.job_id == job.wire.id);
            if listed && job.wire.state == JobState::Wait {
                job.end(JobState::Stopped, now);
            }
        }
        self.say(
            ChatBody::User {
                text: "Bỏ kế hoạch".to_owned(),
            },
            now,
        );
        let words = "Người dùng đã bỏ cả kế hoạch: đừng chạy phần nào.";
        let line = json!({ "type": "user", "message": { "role": "user", "content": words } });
        Ok(self.deliver(line.to_string()))
    }

    fn answer_plan(&mut self, plan_id: &str) -> Result<Plan, &'static str> {
        let waiting = self.consent.pending.take_if(|plan| plan.plan_id == plan_id);
        let plan = waiting.ok_or(NO_PLAN)?;
        self.error = None;
        self.changed();
        Ok(plan)
    }
}
