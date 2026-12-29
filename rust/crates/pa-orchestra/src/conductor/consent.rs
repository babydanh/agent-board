//! The plan waits for the user's press; until then, and beyond what it listed, no child starts.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{Value, json};

use super::{Conductor, Effect};
use crate::wire::{ChatBody, JobState, Plan};
use crate::{defaults, job, permission, plan, question};

const NO_PLAN: &str = "Kế hoạch này không còn chờ nữa";
const NO_PART: &str = "Kế hoạch không có phần này";
/// Told to the model, in the place of starting a child.
const NOT_YET: &str = "No child may start yet. Print the whole plan as one ```plan block if you have \
not, then end your turn and wait: the user starts the parts from the app.";
const NOT_LISTED: &str = "This part is not in the plan the user approved. To add work, print a new \
```plan block and wait for the user.";
/// The calls that start a child: Claude Code's and omp's.
const STARTS: [&str; 3] = ["Agent", "Task", "task"];
/// Wakes a child that exists with new work.
const SENDS: &str = "SendMessage";
/// Runs a script that starts children of its own, which no plan names.
const SCRIPTS: &str = "Workflow";
const NO_PLACE: &str = "This computer already runs as many children as it may. Do not call \
again now: end your turn, and you are told when there is a place.";
const NO_SCRIPTS: &str = "Workflows are off while the user approves plans: print a ```plan block.";

#[derive(Debug)]
pub(super) struct Consent {
    /// Ask before children start.
    ask: bool,
    /// Ask only for commands that reach others.
    full_rights: bool,
    pending: Option<Plan>,
    /// Titles of the parts a press let start on this computer.
    approved: HashSet<String>,
    /// The model the user chose for a part, by title.
    models: HashMap<String, String>,
}

impl Default for Consent {
    fn default() -> Self {
        Self {
            ask: true,
            full_rights: false,
            pending: None,
            approved: HashSet::new(),
            models: HashMap::new(),
        }
    }
}

/// Messages that wait for a place, and what a press among them agreed to.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct Waiting {
    lines: Vec<String>,
    #[serde(default, skip_serializing_if = "HashSet::is_empty")]
    approved: HashSet<String>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    models: HashMap<String, String>,
}

impl Waiting {
    /// The lines, and the consent as they need it: a restart alone agrees to nothing.
    pub(super) fn restore(self, plan: Option<Plan>) -> (Vec<String>, Consent) {
        let mut consent = Consent::waiting(plan);
        if !self.lines.is_empty() {
            consent.approved = self.approved;
            consent.models = self.models;
        }
        (self.lines, consent)
    }
}

impl Consent {
    pub(super) fn keeping(&self, lines: &[String]) -> Option<Waiting> {
        (!lines.is_empty()).then(|| Waiting {
            lines: lines.to_vec(),
            approved: self.approved.clone(),
            models: self.models.clone(),
        })
    }

    /// As after a restart: the plan that waited still does; nothing was agreed to.
    pub(super) fn waiting(plan: Option<Plan>) -> Self {
        Self {
            pending: plan,
            ..Self::default()
        }
    }

    pub(super) fn asks(&self) -> bool {
        self.ask
    }

    pub(super) fn full_rights(&self) -> bool {
        self.full_rights
    }

    pub(super) fn pending(&self) -> Option<&Plan> {
        self.pending.as_ref()
    }

    /// The user dropped this part: no press, given or still to come, starts it.
    pub(super) fn revoke(&mut self, id: &str, title: &str) {
        if let Some(plan) = &mut self.pending {
            plan.parts.retain(|part| part.job_id != id);
        }
        self.approved.remove(title);
        self.pending.take_if(|plan| plan.parts.is_empty());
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

    /// The switch "full rights": says nothing about plans.
    pub fn set_full_rights(&mut self, full: bool) {
        self.consent.full_rights = full;
    }

    pub(super) fn offer_plan(&mut self, entries: &[plan::Entry], jobs: &[String], goal: String) {
        self.consent.approved.clear();
        self.consent.models.clear();
        self.places.clear();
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
                why: entry.why.clone(),
                done: entry.done.clone(),
                check: super::fields::command(&entry.check),
                join: entry.join.clone(),
                app: entry.app.clone(),
                to: entry.to.clone(),
                home: entry.home,
                task: entry.task.clone(),
            });
        let parts = parts.collect();
        // Part of the names of remote sessions: two installs on one machine must not collide.
        let random = pa_os::system::random_uuid().unwrap_or_default();
        let plan_id = format!(
            "{}-{}",
            self.new_id('p'),
            random.get(..4).unwrap_or_default()
        );
        self.consent.pending = Some(Plan {
            plan_id,
            goal,
            parts,
        });
    }

    /// The answer to a request that would start a child; `None` for any other request.
    pub(super) fn gate_child(
        &mut self,
        request_id: &str,
        request: &mut Value,
    ) -> Option<Vec<Effect>> {
        let tool = request["tool_name"].as_str()?;
        // A child of a child belongs to a part that was let start.
        let nested = !request["agent_id"].is_null();
        if self.consent.ask && !nested && (tool == SENDS || tool == SCRIPTS) {
            return self.gate_other(request_id, request, tool);
        }
        // With the question off, waking a child at rest still takes a place.
        if tool == SENDS && !nested {
            return self.full_to_wake(request_id, request);
        }
        if !STARTS.contains(&tool) {
            return None;
        }
        if !nested && let Some(open) = self.starts_double(&titles(&request["input"])) {
            let why = format!("Phần này trùng với phần {open} đang mở: chưa bắt đầu được.");
            return Some(self.write(question::deny(request_id, &why)));
        }
        // The app presses a plan itself with the question off: until then nothing starts twice.
        // A worker's part was let start as a whole.
        let free = self.is_worker() || (!self.consent.ask && self.consent.pending.is_none());
        let refusal = if free || nested {
            None
        } else if self.consent.pending.is_some() || self.consent.approved.is_empty() {
            Some(NOT_YET)
        } else {
            let asked = titles(&request["input"]);
            let once: HashSet<&String> = asked.iter().collect();
            let listed = |title: &String| self.consent.approved.contains(title);
            let fine = !asked.is_empty() && once.len() == asked.len() && asked.iter().all(listed);
            (!fine).then_some(NOT_LISTED)
        };
        if let Some(why) = refusal {
            return Some(self.write(question::deny(request_id, why)));
        }
        if !nested && let Some(full) = self.full(request_id, request, &titles(&request["input"])) {
            return Some(full);
        }
        let mut input = request["input"].clone();
        if !nested && let Some(model) = self.chosen_model(&input) {
            input["model"] = Value::String(model);
            // Who answers the user's own question replies with this input.
            request["input"] = input.clone();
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
        Some(self.write(question::allow(request_id, &input)))
    }

    /// The refusal of a call that finds no place on this computer; `None` takes the places.
    fn full(
        &mut self,
        request_id: &str,
        request: &Value,
        titles: &[String],
    ) -> Option<Vec<Effect>> {
        let tool_use = request["tool_use_id"].as_str().unwrap_or(request_id);
        let running = self.here();
        if self.held_for_memory(titles) {
            self.places.hold(titles);
        } else if self.places.take(running, tool_use, titles) {
            return None;
        }
        self.show_held();
        Some(self.write(question::deny(request_id, NO_PLACE)))
    }

    fn full_to_wake(&mut self, request_id: &str, request: &Value) -> Option<Vec<Effect>> {
        let to = request["input"]["to"].as_str()?;
        let theirs = self
            .jobs
            .iter()
            .find(|job| job.task.as_deref() == Some(to) || job.wire.title == to)?;
        if theirs.wire.state.is_active() {
            return None;
        }
        let title = theirs.wire.title.clone();
        self.full(request_id, request, &[title])
    }

    fn chosen_model(&self, input: &Value) -> Option<String> {
        let title = titles(input).into_iter().next()?;
        self.consent.models.get(&title).cloned()
    }

    /// Talking to a child at work starts nothing; waking another one needs the user's yes.
    fn gate_other(&mut self, request_id: &str, request: &Value, tool: &str) -> Option<Vec<Effect>> {
        if tool == SCRIPTS {
            return Some(self.write(question::deny(request_id, NO_SCRIPTS)));
        }
        let to = request["input"]["to"].as_str().unwrap_or_default();
        let theirs = self
            .jobs
            .iter()
            .find(|job| job.task.as_deref() == Some(to) || job.wire.title == to);
        let allowed = theirs.is_some_and(|job| job.wire.state.is_active())
            || theirs.is_some_and(|job| self.consent.approved.contains(&job.wire.title));
        if !allowed {
            return Some(self.write(question::deny(request_id, NOT_LISTED)));
        }
        // Waking one that had ended puts it to work again.
        let title = theirs.map(|job| job.wire.title.clone());
        let asleep = theirs.is_some_and(|job| !job.wire.state.is_active());
        if let Some(title) = &title
            && asleep
            && let Some(full) = self.full(request_id, request, std::slice::from_ref(title))
        {
            return Some(full);
        }
        if let Some(title) = &title {
            self.consent.approved.remove(title);
        }
        if permission::users_own_ask(request) {
            return None;
        }
        Some(self.write(question::allow(request_id, &request["input"])))
    }

    /// The models chosen for parts of the waiting plan, by job; `""` keeps the program's own.
    ///
    /// # Errors
    /// The plan is not the one that waits, or a name is not a model's.
    pub fn choose_models(
        &mut self,
        plan_id: &str,
        models: &BTreeMap<String, String>,
    ) -> Result<(), &'static str> {
        let plan = self.consent.pending.as_ref();
        let plan = plan.filter(|plan| plan.plan_id == plan_id).ok_or(NO_PLAN)?;
        let mut chosen = Vec::new();
        for part in &plan.parts {
            let Some(name) = models.get(&part.job_id).filter(|name| !name.is_empty()) else {
                continue;
            };
            chosen.push((
                part.job_id.clone(),
                part.title.clone(),
                defaults::model(name)?,
            ));
        }
        for (job_id, title, model) in chosen {
            if let Some(job) = self.jobs.iter_mut().find(|job| job.wire.id == job_id) {
                job.wire.model = Some(model.clone());
            }
            self.consent.models.insert(title, model);
        }
        Ok(())
    }

    /// The user leaves one part out of the waiting plan: it never starts.
    ///
    /// # Errors
    /// The plan is not the one that waits, or has no such part.
    pub fn drop_part(
        &mut self,
        plan_id: &str,
        job_id: &str,
        now: i64,
    ) -> Result<Vec<Effect>, &'static str> {
        let plan = self.consent.pending.as_ref();
        let plan = plan.filter(|plan| plan.plan_id == plan_id).ok_or(NO_PLAN)?;
        let part = plan.parts.iter().find(|part| part.job_id == job_id);
        if plan.parts.len() == 1 && part.is_some() {
            return self.drop_plan(plan_id, now);
        }
        let title = part.ok_or(NO_PART)?.title.clone();
        // Given a second time: what follows it here follows the open one.
        if let Some(open) = self.doubled(job_id) {
            self.relink(job_id, &open);
        }
        let followers = self.followers(&[job_id.to_owned()]);
        self.jobs.retain(|job| job.wire.id != job_id);
        for job in &mut self.jobs {
            job.wire.after.retain(|id| id != job_id);
        }
        if let Some(plan) = &mut self.consent.pending {
            for part in &mut plan.parts {
                part.after.retain(|id| id != job_id);
            }
        }
        self.consent.revoke(job_id, &title);
        self.places.forget(&title);
        self.follow_on(followers, &[], now);
        self.changed();
        Ok(Vec::new())
    }

    /// A plan nobody answered goes, with the jobs it listed.
    pub(super) fn drop_waiting_plan(&mut self) {
        if let Some(plan) = self.consent.pending.take() {
            let going: Vec<String> = plan.parts.into_iter().map(|part| part.job_id).collect();
            let followers = self.followers(&going);
            self.jobs.retain(|job| !going.contains(&job.wire.id));
            let now = self.chat.back().map_or(0, |item| item.at);
            self.follow_on(followers, &[], now);
        }
        self.consent.approved.clear();
    }

    /// The user asked for this part once more.
    pub(super) fn approve_again(&mut self, title: &str) {
        self.consent.approved.insert(title.to_owned());
    }

    /// A new conversation: what was agreed in the old one is over.
    pub(super) fn forget_consent(&mut self) {
        self.consent.pending = None;
        self.consent.approved.clear();
        self.consent.models.clear();
        self.places.clear();
    }

    /// The user pressed run. `remote`: (job id, machine, why) of the parts that run elsewhere.
    ///
    /// `remote` is where each part was put and why; an empty machine is this computer.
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
        self.take_places();
        for (job_id, machine, why) in remote {
            if let Some(job) = self.jobs.iter_mut().find(|job| job.wire.id == *job_id) {
                job.wire.machine = Some(machine.clone()).filter(|name| !name.is_empty());
                job.wire.reason = Some(why.clone());
            }
        }
        self.come_home();
        let doubles = self.doubles_of(&plan);
        let given = |job: &crate::job::Entry| job.wire.to.is_some();
        let below: Vec<String> = self
            .jobs
            .iter()
            .filter(|job| given(job))
            .map(|j| j.wire.id.clone())
            .collect();
        let is_below = |id: &str| below.iter().any(|one| one == id);
        let away = |id: &str| {
            let mut placed = remote.iter().filter(|(job_id, ..)| job_id == id);
            placed.any(|(_, machine, _)| !machine.is_empty())
        };
        // The head does nothing itself: what found no project is told apart, as failed.
        let lead = self.is_lead();
        // Nor does a project what no worker could take.
        let lost: Vec<String> = self.unplaced();
        let is_here =
            |id: &str| !lead && !is_below(id) && !away(id) && !lost.iter().any(|l| l == id);
        let quoted = |wanted: &dyn Fn(&str) -> bool| {
            let parts = plan.parts.iter().filter(|part| wanted(&part.job_id));
            let names: Vec<String> = parts.map(|part| format!("\"{}\"", part.title)).collect();
            names.join(", ")
        };
        let (here, given) = (quoted(&is_here), quoted(&is_below));
        let there = quoted(&|id| !is_below(id) && away(id));
        let titles = plan.parts.iter().filter(|part| is_here(&part.job_id));
        // Added to, not replaced: a part asked for again while the plan waited is in there.
        let titles = titles.map(|part| part.title.clone());
        self.consent.approved.extend(titles);
        let pressed = if self.consent.ask {
            "Người dùng đã bấm Chạy."
        } else {
            "App đã tự cho kế hoạch chạy."
        };
        let mut words = pressed.to_owned();
        if !here.is_empty() {
            words = [
                &words,
                " Bắt đầu các phần này, đúng thứ tự trong kế hoạch: ",
                &here,
                ".",
            ]
            .concat();
        }
        if !given.is_empty() {
            words = [
                &words,
                " Các phần ",
                &given,
                " thợ của bạn làm: đừng tự làm, chờ họ báo về.",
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
        words += &doubles;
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
