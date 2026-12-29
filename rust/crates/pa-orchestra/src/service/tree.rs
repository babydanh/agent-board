//! The tree of conductors: the head, the projects below it, and each project's workers. Work goes
//! down one step at a time and reports come back up.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use super::{Service, State, free_look, next_id, now_ms};
use crate::conductor::{
    Conductor, Terms, folder_holder, folder_owed, heavy_behind, heavy_waits, mark_begun,
    names_checker, overtaken, place_wanted, places_held, tell_silent,
};
use crate::wire::{JobState, PlanPart, Role};
use crate::{Child, Made};

/// Workers of one project that may have work at once.
const MAX_WORKERS: usize = 12;
/// Workers one project may have, those at rest included.
const MAX_CREW: usize = 40;

/// Whether project `id` may get one more worker: those at rest do not count against the work.
fn has_room(state: &State, id: &str) -> bool {
    let crew = crew_of(state, id);
    let at_work = crew.iter().filter(|&&at| {
        let one = &state.conductors[at];
        one.work_files().is_some() || super::beside::awaited(state, one.id())
    });
    crew.len() < MAX_CREW && at_work.count() < MAX_WORKERS
}

/// Before a press is taken: each part for someone below gets the conductor it names, a worker
/// being made when the project has none of that name.
/// A part in `away` runs on another machine: its worker is made too, for its notebook, but
/// nothing is given to it here.
pub(super) fn assign(state: &mut State, id: &str, parts: &[PlanPart], away: &[String]) {
    // The files this press has given each one so far; empty once a part names none.
    let mut given: HashMap<String, Vec<String>> = HashMap::new();
    for part in parts.iter().filter(|part| !part.to.is_empty()) {
        let here = !away.contains(&part.job_id);
        let Some(below) = below(state, id, part, parts, &given, here) else {
            if let Some(giver) = state
                .find(id)
                .filter(|one| here && !one.is_lead() && !one.is_worker())
            {
                let terms = terms_of(giver, part);
                giver.set_unplaced(part, terms);
            }
            continue;
        };
        if !here {
            // A worker goes there; a project is never placed on a machine.
            if state.find(&below).is_some_and(|one| one.is_worker())
                && let Some(giver) = state.find(id)
            {
                let terms = terms_of(giver, part);
                giver.set_away(&part.job_id, &below, &part.files, terms);
            }
            continue;
        }
        let before = given.get(&below);
        let files = if part.files.is_empty() || before.is_some_and(Vec::is_empty) {
            Vec::new()
        } else {
            [before.map_or(&[][..], Vec::as_slice), &part.files].concat()
        };
        given.insert(below.clone(), files);
        if let Some(conductor) = state.find(id) {
            let terms = terms_of(conductor, part);
            conductor.set_below(&part.job_id, &below, &part.files, terms);
        }
    }
}

fn terms_of(giver: &Conductor, part: &PlanPart) -> Terms {
    let apps: Vec<String> = giver.apps().iter().map(|a| a.name.clone()).collect();
    Terms {
        task: part.task.clone(),
        deep: deep(&apps, &part.files),
        done: part.done.clone(),
        check: part.check.clone(),
        heavy: part.heavy,
        join: part.join.clone(),
        head: None,
        end: None,
        refused: None,
    }
}

/// Where the work of the workers before `job` is, told to `to`, which checks it or goes on from it:
/// the branches that are not merged into the project's folder.
fn done_beside(state: &State, giver: &str, job: &str, to: &str) -> String {
    let find = |id: &str| state.conductors.iter().find(|one| one.id() == id);
    let checks = find(to).is_some_and(Conductor::is_checker);
    let mut before = find(giver).map_or_else(Vec::new, |one| one.workers_before(job));
    before.sort();
    before.dedup();
    let lines = before.iter().filter(|id| *id != to).filter_map(|worker| {
        let worker = find(worker)?;
        let tree = worker.worktree()?;
        if !crate::git::unmerged(tree) {
            return None;
        }
        let commit = crate::git::head(std::path::Path::new(worker.folder()))?;
        let branch = &tree.branch;
        Some(if checks {
            format!("Bản cần soát ở nhánh {branch} (chưa gộp), commit {commit}.")
        } else {
            format!(
                "(App) Phần trước ở nhánh {branch} (chưa gộp), commit {commit}: trước khi làm, \
                 đưa nó vào nhánh của bạn bằng `git merge --no-edit {branch}`."
            )
        })
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// Whether work is across repositories, or on the shape of an API: the files say so.
fn deep(apps: &[String], files: &[String]) -> bool {
    let plain: Vec<String> = files
        .iter()
        .map(|file| file.replace('\\', "/").to_lowercase())
        .collect();
    let touched = apps.iter().filter(|app| {
        let below = format!("{}/", app.to_lowercase());
        plain.iter().any(|file| file.starts_with(&below))
    });
    touched.count() > 1 || plain.iter().any(|file| shapes_api(file))
}

fn shapes_api(file: &str) -> bool {
    let name = file.rsplit('/').next().unwrap_or(file);
    let words = ["openapi", "asyncapi", "swagger", ".dto.", "contract"];
    let endings = [".proto", ".graphql", ".gql"];
    words.iter().any(|word| name.contains(word)) || endings.iter().any(|end| name.ends_with(end))
}

/// Who is named by a part of `id`; `None` leaves the part with `id` itself.
fn below(
    state: &mut State,
    id: &str,
    part: &PlanPart,
    parts: &[PlanPart],
    given: &HashMap<String, Vec<String>>,
    here: bool,
) -> Option<String> {
    let above = state.find(id)?;
    let (lead, has_head) = (above.is_lead(), above.parent().is_some());
    let named = |c: &&Conductor| c.name().to_lowercase() == part.to.to_lowercase();
    if lead {
        let projects = || state.conductors.iter().filter(|c| c.parent() == Some(id));
        // The head may say the folder instead of the name.
        let to = part.to.replace('\\', "/").to_lowercase();
        let in_folder = |c: &&Conductor| {
            let folder = c.folder().to_lowercase();
            folder == to || folder.rsplit('/').next() == Some(to.as_str())
        };
        let found = projects()
            .find(named)
            .or_else(|| projects().find(in_folder));
        return found.map(|c| c.id().to_owned());
    }
    // Three steps: a worker gives nothing further down, and without a head there are none.
    if !has_head || above.is_worker() {
        return None;
    }
    let workers = || state.conductors.iter().filter(|c| c.parent() == Some(id));
    if let Some(worker) = workers().find(named) {
        let worker = worker.id().to_owned();
        // Elsewhere it takes no folder of this computer, so no second one is needed; one that
        // is at work already, there or here, is treated as busy.
        let busy = state
            .find(&worker)
            .is_some_and(|one| one.work_files().is_some());
        if !here && !busy {
            return Some(worker);
        }
        // Said to belong to what it is doing: no second worker is asked about.
        if part.join == "add" {
            return Some(worker);
        }
        let taken = given.get(&worker).map(Vec::as_slice);
        let second = super::beside::beside(state, id, &worker, part, taken);
        return Some(second.unwrap_or(worker));
    }
    if !has_room(state, id) {
        return None;
    }
    Some(hire(state, id, part, parts))
}

/// Before a part nobody could take is gone on with: it is given again, now that there may be room.
pub(super) fn place_again(state: &mut State, id: &str, job_id: &str) -> Result<(), String> {
    let Some(part) = state.find(id).and_then(|c| c.refused_part(job_id)) else {
        return Ok(());
    };
    assign(state, id, std::slice::from_ref(&part), &[]);
    let still = state.find(id).and_then(|c| c.refused_part(job_id));
    if still.is_some() {
        return Err(format!(
            "Dự án vẫn đủ {MAX_WORKERS} thợ đang có việc: đợi một thợ xong hoặc bỏ bớt một thợ, \
             rồi bấm Làm tiếp"
        ));
    }
    Ok(())
}

/// The press above counts for a plan made below it that only hands work further down.
pub(super) fn press_below(state: &mut State, id: &str) -> Option<Vec<crate::conductor::Effect>> {
    let conductor = state.find(id)?;
    let plan = conductor.plan_to_press()?;
    assign(state, id, &plan.parts, &[]);
    let conductor = state.find(id)?;
    conductor.approve(&plan.plan_id, &[], now_ms()).ok()
}

impl Service {
    /// Takes back what is no longer wanted, takes reports up and starts what is due, until nothing
    /// more follows. `true` when anything did.
    pub(super) fn settle(self: &Arc<Self>, state: &mut State) -> bool {
        let mut any = mark_elsewhere(state)
            | refuse_unplaced(state)
            | crate::conductor::share_steps(&mut state.conductors);
        while self.step_down(state) || self.step_up(state) {
            any = true;
            mark_elsewhere(state);
        }
        any |= mark_begun(&mut state.conductors, now_ms());
        any |= tell_silent(&mut state.conductors, now_ms());
        if any {
            self.unsaved.notify_one();
        }
        any
    }

    fn step_up(self: &Arc<Self>, state: &mut State) -> bool {
        let now = now_ms();
        let mut did = false;
        let mut off = Vec::new();
        for at in 0..state.conductors.len() {
            let name = state.conductors[at].name().to_owned();
            let Some((work, report)) = state.conductors[at].finished_work() else {
                continue;
            };
            let said = report.as_deref().unwrap_or_else(|why| why);
            self.record(state.conductors[at].id(), "báo cáo", said);
            let end = crate::git::head(state.conductors[at].folder().as_ref());
            for one in work.jobs() {
                if let Some(giver) = state.find(&one.from) {
                    giver.ended_below(&one.job, end.clone());
                    giver.proved(&one.job, &work.proofs);
                    giver.reported(&one.job, &name, &report, now);
                }
            }
            // A full session writes its notes now; else a worker is off as soon as it has
            // reported, and its session is kept. A terminal the user looks at stays.
            let conductor = &mut state.conductors[at];
            let mut effects = match &report {
                Ok(_) => conductor.tidy_if_full(now),
                Err(_) => Vec::new(),
            };
            if effects.is_empty() && conductor.is_worker() && !conductor.wants_screen() {
                effects = conductor.off_duty();
            }
            off.push((conductor.id().to_owned(), effects));
            did = true;
        }
        for (id, effects) in off {
            for effect in effects {
                self.carry_out(state, &id, effect);
            }
        }
        did
    }

    fn step_down(self: &Arc<Self>, state: &mut State) -> bool {
        let now = now_ms();
        let above: Vec<_> = state
            .conductors
            .iter()
            .flat_map(Conductor::due_below)
            .collect();
        let mut did = false;
        for conductor in &mut state.conductors {
            did |= conductor.give_up_after(now);
        }
        for mut due in above {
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
            if below.holds(&due.work.from, &due.work.job) {
                continue;
            }
            did = true;
            // Runs git: only for work that is really given now.
            due.work.look = done_beside(state, &due.work.from, &due.work.job, &due.to);
            let Some(below) = state.find(&due.to) else {
                continue;
            };
            let id = due.to;
            due.work.since = now;
            match below.join_work(due.work, now) {
                Ok(effects) => {
                    for effect in effects {
                        self.carry_out(state, &id, effect);
                    }
                }
                Err(work) => below.queue_work(*work),
            }
        }
        did |= self.take_back(state, now);
        // Who waited longest goes first, whoever stands first in the list.
        let mut next: Vec<usize> = (0..state.conductors.len()).collect();
        next.sort_by_key(|at| state.conductors[*at].next_since());
        for at in next {
            did |= self.start_next(state, at, now);
        }
        did
    }

    /// Drops or stops what those above no longer want.
    fn take_back(self: &Arc<Self>, state: &mut State, now: i64) -> bool {
        let mut did = false;
        for at in 0..state.conductors.len() {
            let wanted = wanted_work(&state.conductors);
            let one = &mut state.conductors[at];
            let (id, before) = (one.id().to_owned(), one.saved_version());
            let effects = one.take_back(
                |work| wanted.contains(&(work.from.clone(), work.job.clone())),
                now,
            );
            // Even without a program to stop, others may have waited for it.
            did |= one.saved_version() != before;
            for effect in effects {
                self.carry_out(state, &id, effect);
            }
        }
        did
    }

    /// Starts the next work in the box of one, when its turn has come.
    fn start_next(self: &Arc<Self>, state: &mut State, at: usize, now: i64) -> bool {
        let all = &state.conductors;
        if !all[at].may_begin() || folder_taken(all, at) || folder_owed(all, at).is_some() {
            return false;
        }
        let held = heavy_waits(all, at) || heavy_behind(all, at, |one| !folder_taken(all, one));
        if held && (overtaken(all, at) || !state.conductors[at].light_first()) {
            return false;
        }
        let most = self.conductor_limit.load(Ordering::Relaxed) as usize;
        // Without a place it queues; `share_places` gives it one later.
        let all = &state.conductors;
        let used = places_held(all);
        let full = used > 0 && self.full.load(Ordering::Relaxed);
        let free = used < most && !full && !place_wanted(all);
        let one = &mut state.conductors[at];
        one.allow_spawn(free);
        let id = one.id().to_owned();
        let Some((work, effects)) = one.next_work(now) else {
            return false;
        };
        self.record(&id, "giao", work.text());
        for effect in effects {
            self.carry_out(state, &id, effect);
        }
        true
    }
}

/// A part given to someone there is not can never start: it fails now, and who gave it hears why.
fn refuse_unplaced(state: &mut State) -> bool {
    let mut any = false;
    for at in 0..state.conductors.len() {
        let giver = &state.conductors[at];
        let lost = giver.unplaced();
        if lost.is_empty() {
            continue;
        }
        let crew = state.conductors.iter();
        let crew = crew.filter(|c| c.parent() == Some(giver.id()));
        let names: Vec<&str> = crew.map(Conductor::name).collect();
        let names = names.join(", ");
        let why = if giver.is_lead() {
            format!(
                "Không có dự án nào mang tên ghi ở \"to\", nên phần này chưa được giao. Các dự \
                 án: {names}. Ghi lại kế hoạch với đúng tên."
            )
        } else {
            format!(
                "Dự án đã đủ {MAX_WORKERS} thợ đang có việc nên không thêm được thợ mới, phần \
                 này chưa được giao. Giao lại cho một thợ đang có: {names}."
            )
        };
        for job in &lost {
            state.conductors[at].reported(job, "App", &Err(why.clone()), now_ms());
        }
        any = true;
    }
    any
}

/// Writes on each worker what it has on another machine.
fn mark_elsewhere(state: &mut State) -> bool {
    let workers = state.conductors.iter().filter(|one| one.is_worker());
    let held: Vec<_> = workers
        .map(|worker| {
            let mut givers = state.conductors.iter();
            let held = givers.find_map(|giver| giver.held_away(worker.id()));
            (worker.id().to_owned(), held)
        })
        .collect();
    let mut changed = false;
    for (id, held) in held {
        changed |= state.find(&id).is_some_and(|one| one.set_elsewhere(held));
    }
    changed
}

const REMOVED: &str = "Người làm phần này đã bị xoá";

/// Tells those above that the work given to `going` will not come.
pub(super) fn end_jobs_of(state: &mut State, going: &[String]) {
    let now = now_ms();
    let names: Vec<(String, String)> = going
        .iter()
        .filter_map(|id| state.find(id).map(|c| (id.clone(), c.name().to_owned())))
        .collect();
    for conductor in &mut state.conductors {
        for (id, name) in &names {
            for job in conductor.open_jobs_to(id) {
                conductor.reported(&job, name, &Err(REMOVED.to_owned()), now);
            }
        }
    }
}

/// The worktree made for this worker, for the app's clean-up once it is gone.
pub(super) fn worktree_of(worker: &Conductor) -> Option<Made> {
    let tree = worker.worktree()?;
    Some(Made {
        project: worker.name().to_owned(),
        root: tree.repository.clone(),
        child: Child {
            job: worker.id().to_owned(),
            title: worker.name().to_owned(),
            state: JobState::Done,
            task: None,
            folder: Some(worker.folder().to_owned()),
            branch: Some(tree.branch.clone()),
            ended_at: Some(now_ms()),
        },
    })
}

/// Whether another worker writes in the folder this one would work in.
fn folder_taken(all: &[Conductor], at: usize) -> bool {
    folder_holder(all, at).is_some()
}

/// Whether a worker that changes files has this repository as its folder already.
fn shared_folder(state: &State, folder: &str) -> bool {
    let mut others = state.conductors.iter();
    others.any(|c| {
        let copy_of = c.worktree().is_some_and(|tree| tree.repository == folder);
        c.is_worker() && !c.is_checker() && (c.folder() == folder || copy_of)
    })
}

/// The repository of the part's app, else the project's folder.
fn folder_of(project: &Conductor, part: &PlanPart) -> String {
    let apps = project.apps();
    let named = |name: &str| {
        let app = apps.iter().find(|a| a.name.eq_ignore_ascii_case(name));
        app.map(|a| a.folder.clone())
    };
    let folder = named(&part.app).or_else(|| named(&part.to));
    folder.unwrap_or_else(|| project.folder().to_owned())
}

/// Makes a worker of project `id`, in the repository of the part's app. One that is alone there works
/// in its folder. Of several, by the workers there are or by the plan's `parts`, each new one gets a
/// worktree of its own: none waits for another or commits on the branch the user has open.
fn hire(state: &mut State, id: &str, part: &PlanPart, parts: &[PlanPart]) -> String {
    let found = state.find(id).map(|project| {
        let folder = folder_of(project, part);
        let several = parts.iter().any(|other| {
            let changes = !other.to.is_empty() && !names_checker(&other.to);
            changes
                && other.to.to_lowercase() != part.to.to_lowercase()
                && folder_of(project, other) == folder
        });
        (folder, several, project.account().cloned())
    });
    let (folder, several, engine_of) = found.unwrap_or_default();
    let several =
        (several || shared_folder(state, &folder)) && crate::git::head(folder.as_ref()).is_some();
    let worker_id = next_id(state);
    let look = free_look(state);
    let mut worker = Conductor::new(&worker_id, &part.to, &folder, look);
    worker.make_worker(id);
    if several && !worker.is_checker() {
        let (own, tree) = super::beside::own_tree(&worker_id, &folder);
        worker = Conductor::new(&worker_id, &part.to, &own, look);
        worker.make_worker(id);
        worker.set_worktree(tree);
    }
    // Cannot be refused: it has not started.
    let _ = worker.choose_account(engine_of);
    state.conductors.push(worker);
    worker_id
}

/// The work every job above still waits for.
fn wanted_work(all: &[Conductor]) -> std::collections::HashSet<(String, String)> {
    let wanted = all.iter().flat_map(Conductor::open_below);
    wanted.collect()
}

/// Longest text of bans one conductor keeps.
const MAX_RULES: usize = 4096;
const TOO_LONG: &str = "Điều cấm dài quá (tối đa 4000 ký tự)";

/// What holds for `id`: the bans of those above it first, word for word.
pub(super) fn rules_over(state: &State, id: &str) -> Option<String> {
    let mut held = Vec::new();
    let mut at = Some(id.to_owned());
    // Three tiers: head, project, worker.
    for _ in 0..3 {
        let Some(one) = at.and_then(|id| state.conductors.iter().find(|c| c.id() == id)) else {
            break;
        };
        held.extend(one.rules().map(str::to_owned));
        at = one.parent().map(str::to_owned);
    }
    held.reverse();
    (!held.is_empty()).then(|| held.join("\n"))
}

const NOT_A_PROJECT: &str = "Chỉ dự án mới thêm thợ được";
const BAD_NAME: &str = "Tên thợ trống, quá dài hoặc đã có";
const FULL: &str = "Dự án đã đủ thợ";
/// Longest name a worker is given by hand, as for a rename.
const MAX_NAME: usize = 16;

impl Service {
    pub(super) fn add_worker(self: &Arc<Self>, id: &str, name: &str) -> Result<(), String> {
        let name = name.trim();
        let mut state = super::lock(&self.state);
        let project = state.conductors.iter().find(|c| c.id() == id);
        let project = project.filter(|c| is_project(c) && c.parent().is_some());
        project.ok_or(NOT_A_PROJECT)?;
        let crew = crew_of(&state, id);
        let taken = crew
            .iter()
            .any(|&at| state.conductors[at].name().to_lowercase() == name.to_lowercase());
        if name.is_empty() || name.chars().count() > MAX_NAME || taken {
            return Err(BAD_NAME.to_owned());
        }
        if !has_room(&state, id) {
            return Err(FULL.to_owned());
        }
        let part = PlanPart {
            to: name.to_owned(),
            app: String::new(),
            job_id: String::new(),
            title: String::new(),
            after: Vec::new(),
            files: Vec::new(),
            heavy: false,
            home: false,
            task: String::new(),
            why: String::new(),
            done: String::new(),
            check: String::new(),
            join: String::new(),
        };
        hire(&mut state, id, &part, &[]);
        self.unsaved.notify_one();
        drop(state);
        self.ring();
        Ok(())
    }

    /// What the user forbids `id`, its own bans after those from above.
    #[must_use]
    pub fn rules_of(&self, id: &str) -> Option<String> {
        rules_over(&super::lock(&self.state), id)
    }

    /// Where the children of `id` run from now on: "home", "cloud", a machine, or "" for what holds
    /// for all. The caller checked it.
    ///
    /// # Errors
    /// When nobody has that id, or the app is closing.
    pub fn set_mode(self: &Arc<Self>, id: &str, mode: String) -> Result<(), String> {
        self.with(id, |conductor, _| {
            conductor.set_mode(Some(mode).filter(|mode| !mode.is_empty()));
            Ok(Vec::new())
        })
    }

    pub(super) fn set_rules(self: &Arc<Self>, id: &str, text: &str) -> Result<(), String> {
        if text.len() > MAX_RULES {
            return Err(TOO_LONG.to_owned());
        }
        let above = {
            let state = super::lock(&self.state);
            let one = state.conductors.iter().find(|c| c.id() == id);
            let parent = one.and_then(|c| c.parent());
            parent.and_then(|parent| rules_over(&state, parent))
        };
        self.with(id, |conductor, _| {
            Ok(conductor.set_rules(text, above.as_deref()))
        })?;
        // Those below start again too, so that none goes on without it.
        let below: Vec<(String, String)> = {
            let state = super::lock(&self.state);
            let all = state.conductors.iter().map(|c| c.id().to_owned());
            all.filter(|other| other != id && under(&state, other, id))
                .map(|other| {
                    let rules = rules_over(&state, &other).unwrap_or_default();
                    (other, rules)
                })
                .collect()
        };
        for (other, rules) in below {
            self.with(&other, |conductor, _| Ok(conductor.renew(&rules)))?;
        }
        Ok(())
    }
}

/// Whether `above` is over `id`, one or two steps up.
pub(super) fn under(state: &State, id: &str, above: &str) -> bool {
    let parent = |id: &str| {
        let one = state.conductors.iter().find(|c| c.id() == id);
        one.and_then(|c| c.parent().map(str::to_owned))
    };
    let mut up = parent(id);
    for _ in 0..2 {
        if up.as_deref() == Some(above) {
            return true;
        }
        up = up.and_then(|id| parent(&id));
    }
    false
}

/// Whether `id` is a project: neither the head nor a worker.
pub(super) fn is_project(conductor: &Conductor) -> bool {
    !matches!(conductor.role(), Some(Role::Lead | Role::Worker))
}

/// The projects the head `id` can give work to; nothing for any other conductor.
pub(super) fn projects_told(state: &State, id: &str) -> String {
    let all = state.conductors.iter();
    if !all.clone().any(|c| c.is_lead() && c.id() == id) {
        return String::new();
    }
    let lines: Vec<String> = all
        .filter(|c| c.parent() == Some(id))
        .map(|c| format!("- {}: {}", c.name(), c.folder()))
        .collect();
    format!("\n\n# {}\n{}", crate::prompt::PROJECTS, lines.join("\n"))
}

/// The folders of the workers go with their project.
pub(super) fn crew_of(state: &State, id: &str) -> Vec<usize> {
    let all = state.conductors.iter().enumerate();
    let crew = all.filter(|(_, c)| c.is_worker() && c.parent() == Some(id));
    crew.map(|(at, _)| at).collect()
}

#[cfg(test)]
mod deep_tests {
    use super::deep;

    #[test]
    fn across_repositories_or_the_shape_of_an_api_is_deep() {
        let apps = ["web".to_owned(), "backend".to_owned()];
        let is = |files: &[&str]| {
            let files: Vec<String> = files.iter().map(|f| (*f).to_owned()).collect();
            deep(&apps, &files)
        };
        assert!(is(&["web/src/a.ts", "backend/src/b.ts"]));
        assert!(is(&["core/asyncapi.yaml"]));
        assert!(is(&["src/users/create-user.dto.ts"]));
        assert!(is(&["proto/match.proto"]));
        assert!(!is(&["web/src/a.ts", "web/src/b.ts"]));
        assert!(!is(&["src/rapid.ts", "docs/apis.md"]));
        assert!(!is(&[]));
    }
}
