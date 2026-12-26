//! The tree of conductors: the head, the projects below it, and each project's workers. Work goes
//! down one step at a time and reports come back up.

use std::collections::HashMap;
use std::sync::Arc;

use super::{Service, State, free_look, next_id, now_ms};
use crate::conductor::Conductor;
use crate::wire::{PlanPart, Role};

/// Workers one project may have.
const MAX_WORKERS: usize = 12;

/// Before a press is taken: each part for someone below gets the conductor it names, a worker
/// being made when the project has none of that name.
pub(super) fn assign(state: &mut State, id: &str, parts: &[PlanPart]) {
    // The files this press has given each one so far; empty once a part names none.
    let mut given: HashMap<String, Vec<String>> = HashMap::new();
    for part in parts.iter().filter(|part| !part.to.is_empty()) {
        let Some(below) = below(state, id, part, &given) else {
            continue;
        };
        let before = given.get(&below);
        let files = if part.files.is_empty() || before.is_some_and(Vec::is_empty) {
            Vec::new()
        } else {
            [before.map_or(&[][..], Vec::as_slice), &part.files].concat()
        };
        given.insert(below.clone(), files);
        if let Some(conductor) = state.find(id) {
            conductor.set_below(&part.job_id, &below, &part.files);
        }
    }
}

/// Who is named by a part of `id`; `None` leaves the part with `id` itself.
fn below(
    state: &mut State,
    id: &str,
    part: &PlanPart,
    given: &HashMap<String, Vec<String>>,
) -> Option<String> {
    let above = state.find(id)?;
    let (lead, has_head) = (above.is_lead(), above.parent().is_some());
    let named = |c: &&Conductor| c.name().to_lowercase() == part.to.to_lowercase();
    if lead {
        let mut projects = state.conductors.iter().filter(|c| c.parent() == Some(id));
        return projects.find(named).map(|c| c.id().to_owned());
    }
    // Three steps: a worker gives nothing further down, and without a head there are none.
    if !has_head || above.is_worker() {
        return None;
    }
    let workers = || state.conductors.iter().filter(|c| c.parent() == Some(id));
    if let Some(worker) = workers().find(named) {
        let worker = worker.id().to_owned();
        let taken = given.get(&worker).map(Vec::as_slice);
        let second = super::beside::beside(state, id, &worker, part, taken);
        return Some(second.unwrap_or(worker));
    }
    if workers().count() >= MAX_WORKERS {
        return None;
    }
    Some(hire(state, id, part))
}

/// The press above counts for a plan made below it that only hands work further down.
pub(super) fn press_below(state: &mut State, id: &str) -> Option<Vec<crate::conductor::Effect>> {
    let conductor = state.find(id)?;
    let plan = conductor.plan_from_above()?;
    assign(state, id, &plan.parts);
    let conductor = state.find(id)?;
    conductor.approve(&plan.plan_id, &[], now_ms()).ok()
}

impl Service {
    /// Takes back what is no longer wanted, takes reports up and starts what is due, until nothing
    /// more follows. `true` when anything did.
    pub(super) fn settle(self: &Arc<Self>, state: &mut State) -> bool {
        let mut any = false;
        while self.step_down(state) || step_up(state) {
            any = true;
        }
        if any {
            self.unsaved.notify_one();
        }
        any
    }

    fn step_down(self: &Arc<Self>, state: &mut State) -> bool {
        let now = now_ms();
        let above: Vec<_> = state
            .conductors
            .iter()
            .flat_map(Conductor::due_below)
            .collect();
        let mut did = false;
        for due in above {
            let Some(below) = state.find(&due.to) else {
                // Removed: the job cannot run.
                if let Some(giver) = state.find(&due.work.from) {
                    giver.reported(
                        &due.work.job,
                        "?",
                        &Err(super::NO_CONDUCTOR.to_owned()),
                        now,
                    );
                    did = true;
                }
                continue;
            };
            if !below.holds(&due.work.from, &due.work.job) {
                below.queue_work(due.work);
                did = true;
            }
        }
        for at in 0..state.conductors.len() {
            let id = state.conductors[at].id().to_owned();
            let wanted = wanted_work(&state.conductors);
            let effects = state.conductors[at].take_back(
                |work| wanted.contains(&(work.from.clone(), work.job.clone())),
                now,
            );
            did |= !effects.is_empty();
            for effect in effects {
                self.carry_out(state, &id, effect);
            }
            if let Some((work, effects)) = state.conductors[at].next_work(now) {
                did = true;
                if let Some(giver) = state.find(&work.from) {
                    giver.started_below(&work.job, now);
                }
                for effect in effects {
                    self.carry_out(state, &id, effect);
                }
            }
        }
        did
    }
}

/// Makes a worker of project `id`, in the repository of the part's app.
fn hire(state: &mut State, id: &str, part: &PlanPart) -> String {
    let (folder, engine_of) = state.find(id).map_or_else(Default::default, |project| {
        let apps = project.apps();
        let named = |name: &str| {
            let app = apps.iter().find(|a| a.name.eq_ignore_ascii_case(name));
            app.map(|a| a.folder.clone())
        };
        let folder = named(&part.app).or_else(|| named(&part.to));
        let folder = folder.unwrap_or_else(|| project.folder().to_owned());
        (folder, project.account().cloned())
    });
    let worker_id = next_id(state);
    let look = free_look(state);
    let mut worker = Conductor::new(&worker_id, &part.to, &folder, look);
    worker.make_worker(id);
    // Cannot be refused: it has not started.
    let _ = worker.choose_account(engine_of);
    state.conductors.push(worker);
    worker_id
}

fn step_up(state: &mut State) -> bool {
    let now = now_ms();
    let mut did = false;
    for at in 0..state.conductors.len() {
        let name = state.conductors[at].name().to_owned();
        let Some((work, report)) = state.conductors[at].finished_work() else {
            continue;
        };
        if let Some(giver) = state.find(&work.from) {
            giver.reported(&work.job, &name, &report, now);
        }
        did = true;
    }
    did
}

/// The work every job above still waits for.
fn wanted_work(all: &[Conductor]) -> std::collections::HashSet<(String, String)> {
    let wanted = all.iter().flat_map(Conductor::open_below);
    wanted.collect()
}

/// Whether `id` is a project: neither the head nor a worker.
pub(super) fn is_project(conductor: &Conductor) -> bool {
    !matches!(conductor.role(), Some(Role::Lead | Role::Worker))
}

/// The folders of the workers go with their project.
pub(super) fn crew_of(state: &State, id: &str) -> Vec<usize> {
    let all = state.conductors.iter().enumerate();
    let crew = all.filter(|(_, c)| c.is_worker() && c.parent() == Some(id));
    crew.map(|(at, _)| at).collect()
}
