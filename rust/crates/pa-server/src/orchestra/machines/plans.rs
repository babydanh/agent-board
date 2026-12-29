//! The waiting plan: where its parts would run, the press that starts them, the switches of the
//! machines, and the following of the parts that run elsewhere.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, MutexGuard, PoisonError};
use std::time::Duration;

use pa_orchestra::RemoteUpdate;
use pa_orchestra::conductor::from_folder;
use pa_orchestra::contract::route::{
    Allow, Ask, Group, HOME, Kept, KeptOn, Limits, Mode, Move, Preview, Readiness, Ready, Run,
    Settings, Slot,
};
use pa_orchestra::wire::{Engine, JobState, Orchestra, Plan, PlanPart, Role};
use serde_json::{Value, json};
use tokio::sync::{Notify, watch};
use tokio::task::AbortHandle;

use super::bases::{self, APART, Load, Wants};
use super::cloud::{Fleet, Project, Service, is_name, mark, reachable};
use super::homes::Home;
use super::parts::{self, Part, Parts, Stage, Tries, Wanted};
use super::route::{Choice, Place, Placed, groups, joined, route};
use crate::orchestra::feature::{
    Answer, Context, Feature, Push, Request, Spec, Task, UNKNOWN_COMMAND, data,
};

pub(in crate::orchestra) const SPEC: Spec = Spec {
    name: "route",
    build: Some(build),
};

/// How often the parts on other machines are looked at.
const PROJECTS_PART: &str = "Trưởng dự án làm ở máy này";
const BACK_HOME: &str = "Thợ về máy cũ";
const HOME_BUSY: &str = "Máy cũ bận hoặc tắt, sang máy khác";
const NO_REPOSITORY: &str = "Không rõ kho của phần này";
const EVERY: Duration = Duration::from_secs(20);
/// With no part elsewhere to follow, how often an open canvas asks for the machines.
const IDLE_EVERY: Duration = Duration::from_mins(5);
/// When a plan the app could not send by itself is tried again, one wait after the other.
const AGAIN: [Duration; 3] = [
    Duration::from_secs(30),
    Duration::from_mins(2),
    Duration::from_mins(10),
];
const NONE_TAKES: &str = "chưa máy nào nhận được việc này";
/// Children at once a user can set.
const MAX_LIMIT: u32 = 3;
const NO_CONDUCTOR: &str = "Không thấy nhạc trưởng này";
const NO_PLAN: &str = "Kế hoạch này không còn chờ nữa";
const MOVED_HERE: &str = "Bạn chọn";
const CHANGED: &str = "Máy đã đổi từ lúc xem, xem lại";
const MAX_FREE_GB: u32 = 64;
const MAX_CONDUCTORS_AT_ONCE: u32 = 8;
/// The limit of workers of older apps, which nobody had to choose.
const OLD_DEFAULT: u32 = 3;
const BAD_SWITCH: &str = "Máy hoặc giới hạn không hợp lệ";
const NOT_WAITING: &str = "Chỉ chuyển được con đang đợi";
const SEEN_OTHER: &str = "Commit hoặc origin đã đổi từ lúc xem, xem lại";
const NOT_SAVED: &str = "Không lưu được cài đặt máy";
const NOT_ASKED: &str = "Nhánh cần đồng ý đã đổi, xem lại";
const TWO_MODELS: &str = "Các việc chung một máy chỉ chạy một mẫu, chọn lại";

fn build(context: &Arc<Context>) -> Arc<dyn Feature> {
    let beside = context.service.beside("route.json");
    let routes = Routes {
        context: Arc::clone(context),
        fleet: Box::new(Service::default()),
        parts: Parts::new(parts::file(&beside)),
        delivering: tokio::sync::Mutex::default(),
        pace: std::sync::Mutex::default(),
        added: Notify::new(),
        follower: std::sync::Mutex::default(),
        switches: beside,
    };
    routes.limit_home();
    routes.hold_to(routes.saved().limits);
    routes.reconcile();
    let routes = Arc::new(routes);
    Routes::watch_plans_below(&routes, context);
    routes
}

/// `route.json`.
#[derive(serde::Serialize, serde::Deserialize)]
struct SwitchFile {
    #[serde(flatten)]
    settings: Settings,
    /// The limit is the user's own. Older apps wrote [`OLD_DEFAULT`] with every other setting.
    #[serde(default, rename = "ownLimit")]
    own: bool,
}

struct Routes {
    context: Arc<Context>,
    fleet: Box<dyn Fleet>,
    parts: Parts,
    /// One hand-over at a time: two would type a message twice.
    delivering: tokio::sync::Mutex<()>,
    /// `route.json`.
    switches: std::path::PathBuf,
    pace: std::sync::Mutex<Pace>,
    /// Rings when a press added parts.
    added: Notify,
    follower: std::sync::Mutex<Option<AbortHandle>>,
}

fn lock<T>(mutex: &std::sync::Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The most of an error that is logged.
const LOGGED_CHARS: usize = 120;

/// A look that failed is noted: nothing else would tell why a part is not heard from.
struct Logged<'a>(&'a dyn Fleet);

/// Only the call, the machine and the first line of the sentence written for the user.
fn failure(method: &str, args: &Value, error: &str) -> String {
    let machine = args[0].as_str().filter(|name| is_name(name, "-"));
    let line = error.lines().next().unwrap_or_default();
    let line = line.chars().filter(|c| !c.is_control());
    let line: String = line.take(LOGGED_CHARS).collect();
    format!(
        "[Orchestra] {method} {} failed: {line}",
        machine.unwrap_or("-")
    )
}

impl Fleet for Logged<'_> {
    fn call(&self, method: &'static str, args: Value) -> Task<Result<Value, String>> {
        let asked = args.clone();
        let answer = self.0.call(method, args);
        Box::pin(async move {
            answer
                .await
                .inspect_err(|error| eprintln!("{}", failure(method, &asked, error)))
        })
    }
}

/// Every look at a part elsewhere starts programs here and there.
const FOLLOW_EVERY: Duration = Duration::from_mins(1);

#[derive(Default)]
struct Pace {
    looked: Option<std::time::Instant>,
    wishes: String,
}

impl Pace {
    /// Due when the user changed something, or a minute after the last look.
    fn due(&mut self, wishes: String, now: std::time::Instant) -> bool {
        let old = |at| now.duration_since(at) >= FOLLOW_EVERY;
        let due = self.wishes != wishes || self.looked.is_none_or(old);
        if due {
            self.wishes = wishes;
            self.looked = Some(now);
        }
        due
    }
}

/// The branch a press pushes for the `n`th remote group of a plan, and the session's name.
fn names(orchestra: &str, plan: &str, n: usize) -> (String, String) {
    let slug = format!("orch-{orchestra}-{plan}-{n}");
    (format!("orch/{slug}"), slug)
}

/// The program the sessions of a conductor's parts run.
fn engine_of(orchestra: &Orchestra) -> &'static str {
    match orchestra.engine {
        Some(Engine::Omp) => "omp",
        _ => "claude",
    }
}

/// The one worker every part of a group is for.
fn one_worker<'a>(jobs: &[String], workers: &'a BTreeMap<String, String>) -> Option<&'a String> {
    let first = workers.get(jobs.first()?)?;
    let all = jobs.iter().all(|job| workers.get(job) == Some(first));
    all.then_some(first)
}

/// The one model the parts of a session ask for: a session runs one.
fn one_model(jobs: &[String], chosen: &BTreeMap<String, String>) -> Result<Option<String>, String> {
    let asked = jobs.iter().filter_map(|job| chosen.get(job));
    let mut asked = asked.filter(|model| !model.is_empty());
    let first = asked.next();
    if asked.any(|model| Some(model) != first) {
        return Err(TWO_MODELS.to_owned());
    }
    Ok(first.cloned())
}

/// Why each part of `here` stays on this computer: the app's own reason when it would have put it
/// here too, else the user moved it. A press names every part, so the names alone tell nothing.
fn why_here(auto: Vec<Placed>, here: &[String]) -> Vec<(String, String, String)> {
    let mut why: HashMap<String, String> = auto
        .into_iter()
        .filter(|group| group.machine.is_none())
        .flat_map(|group| {
            let reason = group.reason;
            let ids = group.job_ids.into_iter();
            ids.map(move |job| (job, reason.clone()))
        })
        .collect();
    here.iter()
        .map(|job| {
            let reason = why.remove(job).unwrap_or_else(|| MOVED_HERE.to_owned());
            (job.clone(), String::new(), reason)
        })
        .collect()
}

/// The app's own placing of what a press leaves here: parts sent elsewhere stay sent, so the
/// place they freed is not taken for a move by hand.
fn left_to_app(
    mode: Option<String>,
    home_short: bool,
    chosen: &BTreeMap<String, String>,
) -> Choice {
    let away = chosen.iter().filter(|(_, machine)| *machine != HOME);
    Choice {
        by_job: away.map(|(j, m)| (j.clone(), m.clone())).collect(),
        mode,
        home_short,
        run_at: None,
    }
}

/// The repositories a plan works on, by app name; "" for a project that is one itself.
fn repositories(orchestra: &Orchestra, plan: &Plan) -> Vec<(String, String)> {
    if orchestra.apps.is_empty() {
        return vec![(String::new(), orchestra.folder.clone())];
    }
    let used = orchestra.apps.iter();
    let used = used.filter(|app| plan.parts.iter().any(|part| part.app == app.name));
    used.map(|app| (app.name.clone(), app.folder.clone()))
        .collect()
}

/// The plan's parts as they can be placed: one of no repository of a workspace stays here.
fn placeable(orchestra: &Orchestra, plan: &Plan, there: &Elsewhere) -> Vec<PlanPart> {
    let mut parts = plan.parts.clone();
    // The head only directs, and so does a project's conductor, which is light: it stays here.
    // A worker's part is placed like any other.
    let head = orchestra.role == Some(Role::Lead);
    for part in &mut parts {
        if head && !part.to.is_empty() {
            part.home = true;
            PROJECTS_PART.clone_into(&mut part.why);
        }
        let known = orchestra.apps.is_empty() || there.projects.contains_key(&part.app);
        if !known && !part.home {
            part.home = true;
            NO_REPOSITORY.clone_into(&mut part.why);
        }
    }
    parts
}

fn app_of(orchestra: &Orchestra, parts: &[PlanPart], job: &str) -> String {
    let part = parts.iter().find(|part| part.job_id == job);
    let app = part.filter(|_| !orchestra.apps.is_empty());
    app.map_or_else(String::new, |part| part.app.clone())
}

fn folder_of(orchestra: &Orchestra, app: &str) -> String {
    let found = orchestra.apps.iter().find(|one| one.name == app);
    found.map_or_else(|| orchestra.folder.clone(), |one| one.folder.clone())
}

/// The jobs with each one after those it comes after; otherwise as they stand.
fn in_order(jobs: &[String], parts: &[PlanPart]) -> Vec<String> {
    let mut left = jobs.to_vec();
    let mut ordered = Vec::new();
    while !left.is_empty() {
        let ready = left.iter().position(|job| {
            let part = parts.iter().find(|part| part.job_id == *job);
            part.is_none_or(|part| part.after.iter().all(|one| !left.contains(one)))
        });
        ordered.push(left.remove(ready.unwrap_or(0)));
    }
    ordered
}

/// A session works in one repository for one worker: a machine's group is split where the apps
/// or the workers differ.
fn by_repository(placed: Vec<Placed>, orchestra: &Orchestra, parts: &[PlanPart]) -> Vec<Placed> {
    let mut split = Vec::new();
    for group in placed {
        if group.machine.is_none() {
            split.push(group);
            continue;
        }
        // Only neighbours share a session: a worker met again after another one gets a second,
        // queued behind its first, so that no two sessions ever wait for each other.
        let mut apps: Vec<((String, String), Vec<String>)> = Vec::new();
        for job in in_order(&group.job_ids, parts) {
            let worker = parts.iter().find(|part| part.job_id == job);
            let worker = worker.map_or_else(String::new, |part| part.to.to_lowercase());
            let key = (app_of(orchestra, parts, &job), worker);
            match apps.last_mut().filter(|(one, _)| *one == key) {
                Some((_, jobs)) => jobs.push(job),
                None => apps.push((key, vec![job])),
            }
        }
        split.extend(apps.into_iter().map(|(_, job_ids)| Placed {
            machine: group.machine.clone(),
            job_ids,
            reason: group.reason.clone(),
        }));
    }
    split
}

/// Makes each new record wait for those of the same press that its parts come after. Parts that
/// only share files go in plan order.
fn in_turn(records: &mut [Part], parts: &[PlanPart]) {
    let of = |record: &Part| -> Vec<&PlanPart> {
        let theirs = parts.iter();
        theirs
            .filter(|part| record.job_ids.contains(&part.job_id))
            .collect()
    };
    let after = |a: &[&PlanPart], b: &[&PlanPart]| {
        a.iter()
            .any(|one| b.iter().any(|two| one.after.contains(&two.job_id)))
    };
    let waits: Vec<Vec<usize>> = (0..records.len())
        .map(|mine| {
            let own = of(&records[mine]);
            let first = |theirs: &usize| {
                let other = of(&records[*theirs]);
                let shares = own
                    .iter()
                    .any(|one| other.iter().any(|two| joined(one, two)));
                *theirs != mine
                    && (after(&own, &other) || (*theirs < mine && shares && !after(&other, &own)))
            };
            (0..records.len()).filter(first).collect()
        })
        .collect();
    for (mine, theirs) in waits.into_iter().enumerate() {
        for other in theirs {
            let jobs = records[other].job_ids.clone();
            records[mine].waits.extend(jobs);
        }
    }
}

/// What each session a plan could have is sent, by the first of its jobs. The same wherever it
/// is placed.
type Loads = BTreeMap<String, Load>;

/// What the sessions of these groups that leave this computer are sent.
fn leaving<'a>(placed: &'a [Placed], loads: &'a Loads) -> impl Iterator<Item = &'a Load> {
    let away = placed.iter().filter(|group| group.machine.is_some());
    away.filter_map(|group| loads.get(group.job_ids.first()?))
}

/// What a press agrees to send: every repository's head and address, and where a session is sent
/// more than that, its commit.
fn seen(there: &Elsewhere, placed: &[Placed], loads: &Loads) -> String {
    let projects = || there.projects.values();
    let more = leaving(placed, loads).filter(|load| projects().all(|p| p.head != load.tip));
    let more = more.map(|load| mark(&load.tip));
    let seen: Vec<String> = projects().map(Project::seen).chain(more).collect();
    seen.join(" ")
}

/// A part whose base cannot go along stays here; one that stayed only for a base that can does
/// not.
fn stay_for_base(parts: &mut [PlanPart], jobs: &[String], load: &Load) {
    for part in parts.iter_mut().filter(|part| jobs.contains(&part.job_id)) {
        if part.home && !bases::only_for_base(&part.why) {
            continue;
        }
        if let Some(why) = &load.apart {
            part.home = true;
            part.why.clone_from(why);
        } else if load.whole {
            part.home = false;
            part.why.clear();
        }
    }
}

/// What one look at the project and the machines found.
#[derive(Default)]
struct Elsewhere {
    /// The repositories the plan's parts work on, by app; "" for a project that is one itself.
    projects: BTreeMap<String, Project>,
    machines: Vec<String>,
    /// By machine, why the app does not pick it by itself.
    lacking: BTreeMap<String, String>,
    /// Names two accounts have: never used.
    twins: Vec<String>,
    /// The ones switched on, and those of them that sleep.
    on: Vec<String>,
    asleep: Vec<String>,
    /// By machine, the sessions it was last seen with.
    sessions: BTreeMap<String, u32>,
    trouble: Option<String>,
}

fn names_of<'a>(listing: impl IntoIterator<Item = &'a Value>) -> impl Iterator<Item = String> {
    let names = listing.into_iter().filter_map(|m| m["agent_id"].as_str());
    names.map(str::to_owned)
}

/// Whether the press gave one of these jobs, or one they follow, to another worker than the preview
/// knew: a session takes along the commits of both.
fn worker_changed(
    jobs: &[String],
    parts: &[PlanPart],
    previewed: &BTreeMap<String, String>,
    now: &BTreeMap<String, String>,
) -> bool {
    let theirs = parts.iter().filter(|part| jobs.contains(&part.job_id));
    let mut from = theirs.flat_map(|part| part.after.iter().chain([&part.job_id]));
    from.any(|job| previewed.get(job).is_some_and(|w| now.get(job) != Some(w)))
}

/// Whether a part says it needs this computer, for more than a commit that may go along.
fn stays(part: &PlanPart) -> bool {
    part.home && !bases::only_for_base(&part.why)
}

fn waiting_plan(orchestra: &Orchestra, plan_id: Option<&str>) -> Result<Plan, String> {
    let plan = orchestra.plan.clone();
    let plan = plan.filter(|plan| plan_id.is_none_or(|id| plan.plan_id == id));
    plan.ok_or_else(|| NO_PLAN.to_owned())
}

/// `TIN NHẮN cho <title>: <text>` in a line of a session's words.
fn message(line: &str) -> Option<(&str, &str)> {
    let (_, rest) = line.split_once("TIN NHẮN cho ")?;
    let (to, text) = rest.split_once(':')?;
    Some((to.trim(), text.trim()))
}

/// The press names exactly the parts the plan has now.
fn same_parts(parts: usize, chosen: &BTreeMap<String, String>) -> bool {
    chosen.len() == parts
}

/// Every message in what a session said: one answer may hold several, a line each.
fn messages(said: &[String]) -> impl Iterator<Item = (&str, &str)> {
    said.iter()
        .flat_map(|answer| answer.lines())
        .filter_map(message)
}

/// What a worker on another machine is told.
pub(super) fn forbidding(rules: Option<String>, text: &str) -> String {
    let told = rules.map(|rules| format!("Người dùng cấm (giữ nguyên văn):\n{rules}\n\n"));
    told.unwrap_or_default() + text
}

fn brief(branch: &str, rules: Option<String>) -> String {
    let words = format!(
        "Việc nằm ở nhánh origin/{branch}. Trước tiên chạy: git fetch origin {branch} && \
         git merge --no-edit origin/{branch}\n\nChỉ push nhánh cloud/... của chính bạn: tuyệt đối \
         không push main, master hay staging, không deploy, không merge vào nhánh nào khác.\
         \n\nLàm lần lượt các phần sau, xong mỗi phần thì commit, xong hết thì push nhánh của bạn. Muốn nhắn phần khác thì viết riêng một dòng \\
         \"TIN NHẮN cho <tên phần>: <nội dung>\":",
    );
    forbidding(rules, &words)
}

/// One part of a group, by its job.
fn step(part: &PlanPart) -> (String, String) {
    let mut line = format!("{}: {}", part.title, part.task);
    if !part.done.is_empty() {
        line = format!("{line}\n   Xong khi: {}", part.done);
    }
    if !part.check.is_empty() {
        // Alone in its call, its exit code can be read from the transcript.
        let alone = "một mình nó trong một lần gọi";
        line = format!("{line}\n   Lệnh kiểm ({alone}): {}", part.check);
    }
    (part.job_id.clone(), line)
}

/// By job, the command that proves it, run from the top of its repository.
fn checks_of(parts: &[&PlanPart], folder: &str) -> Vec<(String, String)> {
    let with = parts.iter().filter(|part| !part.check.is_empty());
    with.map(|part| (part.job_id.clone(), from_folder(&part.check, folder)))
        .collect()
}

impl Routes {
    fn orchestra(&self, id: &str) -> Result<Orchestra, String> {
        let found = self.context.service.orchestra(id);
        found.ok_or_else(|| NO_CONDUCTOR.to_owned())
    }

    fn saved(&self) -> Settings {
        let text = std::fs::read(&self.switches).ok();
        let saved = text.and_then(|text| serde_json::from_slice::<SwitchFile>(&text).ok());
        let Some(SwitchFile { mut settings, own }) = saved else {
            return Settings {
                machines: Vec::new(),
                mode: String::new(),
                limits: Limits::default(),
            };
        };
        if !own && settings.limits.conductors == OLD_DEFAULT {
            settings.limits.conductors = 0;
        }
        settings
    }

    fn slots(&self) -> Vec<Slot> {
        self.saved().machines
    }

    fn choose_limits(&self, limits: Limits) -> Result<(), String> {
        if limits.free_gb > MAX_FREE_GB
            || !(0..=MAX_CONDUCTORS_AT_ONCE).contains(&limits.conductors)
        {
            return Err(BAD_SWITCH.to_owned());
        }
        self.keep(&Settings {
            limits,
            ..self.saved()
        })?;
        self.hold_to(limits);
        Ok(())
    }

    fn hold_to(&self, limits: Limits) {
        let service = &self.context.service;
        service.set_conductor_limit(limits.conductors);
        let floor = u64::from(limits.free_gb) << 30;
        service.set_memory_floor(floor, pa_services::work_items::free_memory_bytes);
    }

    /// The conductors' own children hold to this computer's limit too.
    fn limit_home(&self) {
        let limit = parts::slot(&self.slots(), HOME).limit;
        self.context.service.set_home_limit(limit);
    }

    fn keep(&self, settings: &Settings) -> Result<(), String> {
        let kept = SwitchFile {
            settings: settings.clone(),
            own: true,
        };
        let text = serde_json::to_vec(&kept).map_err(|_| NOT_SAVED.to_owned())?;
        std::fs::write(&self.switches, text).map_err(|_| NOT_SAVED.to_owned())
    }

    /// Where new parts run: of one conductor, or of every one that did not say.
    fn choose_mode(&self, Mode { id, mode }: Mode) -> Result<(), String> {
        if !mode.is_empty() && !is_name(&mode, "-") {
            return Err(BAD_SWITCH.to_owned());
        }
        if let Some(id) = id {
            return self.context.service.set_mode(&id, mode);
        }
        self.keep(&Settings {
            mode,
            ..self.saved()
        })
    }

    /// The press's choice, then the conductor's, then the one for all.
    fn mode_of(&self, orchestra: &Orchestra) -> Option<String> {
        let own = orchestra.mode.clone();
        own.or_else(|| Some(self.saved().mode).filter(|mode| !mode.is_empty()))
    }

    fn switch(&self, slot: Slot) -> Result<(), String> {
        let named = slot.machine == HOME || is_name(&slot.machine, "-");
        if !named || slot.limit == 0 || slot.limit > MAX_LIMIT {
            return Err(BAD_SWITCH.to_owned());
        }
        let mut settings = self.saved();
        settings.machines.retain(|one| one.machine != slot.machine);
        settings.machines.push(slot);
        self.keep(&settings)?;
        self.limit_home();
        Ok(())
    }

    /// The machines `InstaBox` knows, without waking one.
    async fn listing(&self) -> Result<Vec<Value>, String> {
        let answer = self.fleet.call("readRunningTmux", json!([])).await?;
        let mut list = answer["machines"].as_array().cloned().unwrap_or_default();
        let named = |m: &Value| m["agent_id"].as_str().is_some_and(|n| is_name(n, "-"));
        list.retain(named);
        Ok(list)
    }

    /// Settings of this computer and of every machine there is.
    async fn settings(&self) -> Settings {
        self.settings_of(&self.listing().await.unwrap_or_default())
    }

    fn settings_of(&self, listing: &[Value]) -> Settings {
        let slots = self.slots();
        let mut names = vec![HOME.to_owned()];
        names.extend(names_of(listing));
        let machines = names.iter().map(|name| parts::slot(&slots, name)).collect();
        Settings {
            machines,
            mode: self.saved().mode,
            limits: self.saved().limits,
        }
    }

    fn places(&self, there: &Elsewhere) -> Vec<Place> {
        let slots = self.slots();
        let mut running: HashMap<String, u32> = self.parts.running();
        let orchestras = self.context.service.orchestras();
        let here = orchestras
            .iter()
            .flat_map(|o| &o.jobs)
            .filter(|job| {
                job.machine.is_none() && matches!(job.state, JobState::Run | JobState::Ask)
            })
            .count();
        running.insert(HOME.to_owned(), u32::try_from(here).unwrap_or(u32::MAX));
        let place = |name: &str| {
            let slot = parts::slot(&slots, name);
            let used = running.get(name).copied().unwrap_or(0);
            Place {
                machine: name.to_owned(),
                on: slot.on && !there.twins.iter().any(|twin| twin == name),
                free: slot.limit.saturating_sub(used).min(
                    parts::MACHINE_SESSIONS
                        .saturating_sub(there.sessions.get(name).copied().unwrap_or(0)),
                ),
                ready: !there.lacking.contains_key(name),
            }
        };
        let remote = there.machines.iter().map(String::as_str);
        std::iter::once(HOME).chain(remote).map(place).collect()
    }

    /// What can be used for this plan: the machines, what each lacks, or why there are none.
    async fn elsewhere(&self, orchestra: &Orchestra, plan: &Plan) -> Elsewhere {
        let mut there = Elsewhere::default();
        for (app, folder) in repositories(orchestra, plan) {
            match Project::read(Path::new(&folder)).await {
                Ok(project) => {
                    there.projects.insert(app, project);
                }
                Err(why) => there.trouble = Some(why),
            }
        }
        if there.projects.is_empty() {
            return there;
        }
        match self.listing().await {
            Ok(listing) => {
                there.machines = names_of(&listing).collect();
                let twins = listing.iter().filter(|m| m["twin"] == true);
                there.twins = names_of(twins).collect();
                for entry in &listing {
                    let name = entry["agent_id"].as_str().unwrap_or_default().to_owned();
                    let count = parts::sessions(entry);
                    there.sessions.insert(name, count);
                }
                let slots = self.slots();
                let on = |m: &Value| {
                    let name = m["agent_id"].as_str().unwrap_or_default();
                    parts::slot(&slots, name).on
                };
                // Only the ones switched on are asked anything.
                let listing: Vec<Value> = listing.into_iter().filter(on).collect();
                let asleep = listing
                    .iter()
                    .filter(|m| m["received_at"].as_f64() <= Some(0.0));
                there.asleep = names_of(asleep).collect();
                there.on = names_of(&listing).collect();
                let fleet = self.fleet.as_ref();
                let projects = there.projects.values();
                let repos: BTreeSet<&str> = projects.map(|p| p.repo.as_str()).collect();
                for repo in repos {
                    let lacking = self.parts.ready.lacking(fleet, &listing, repo).await;
                    there.lacking.extend(lacking);
                }
            }
            Err(why) => there.trouble = Some(why),
        }
        there
    }

    async fn preview(&self, ask: Ask) -> Result<Preview, String> {
        let orchestra = self.orchestra(&ask.id)?;
        let plan = waiting_plan(&orchestra, None)?;
        let there = self.elsewhere(&orchestra, &plan).await;
        let (parts, loads) = self.lay_out(&orchestra, &plan, &there).await;
        let open = self.places(&there);
        let mut by_job = ask.machines;
        let back = if ask.run_at.is_none() {
            let workers = self.workers_of(&orchestra.id, &parts);
            let mode = self.mode_of(&orchestra);
            let at_home: HashSet<&str> = groups(&parts)
                .into_iter()
                .filter(|group| group.iter().any(|part| part.home))
                .flatten()
                .map(|part| part.job_id.as_str())
                .collect();
            let movable = |job: &String| !at_home.contains(job.as_str());
            let mut wanted = workers.clone();
            wanted.retain(|job, _| movable(job));
            let places: Vec<Place> = match mode.as_deref() {
                Some("home") => Vec::new(),
                None | Some("cloud") => open.clone(),
                Some(name) => open.iter().filter(|p| p.machine == name).cloned().collect(),
            };
            self.back_home(&wanted, &there, &places, &mut by_job)
        } else {
            BTreeMap::new()
        };
        let choice = Choice {
            run_at: ask.run_at,
            by_job,
            mode: self.mode_of(&orchestra),
            home_short: self.context.service.home_short(),
        };
        let mut placed = route(&parts, &open, &choice);
        for group in &mut placed {
            if let Some(why) = group.job_ids.iter().find_map(|job| back.get(job)) {
                (*why).clone_into(&mut group.reason);
            }
        }
        let placed = by_repository(placed, &orchestra, &parts);
        let mut remote = 0;
        let workers = self.workers_of(&orchestra.id, &parts);
        // A commit two sessions are sent counts once.
        let extra: BTreeSet<&String> = leaving(&placed, &loads).flat_map(|l| &l.extra).collect();
        let extra = u32::try_from(extra.len()).unwrap_or(u32::MAX);
        let seen = seen(&there, &placed, &loads);
        let groups = placed.into_iter().map(|group| {
            let named = group.machine.as_ref().map(|machine| {
                remote += 1;
                let (branch, slug) = names(&orchestra.id, &plan.plan_id, remote);
                let app = app_of(&orchestra, &parts, &group.job_ids[0]);
                let repo = there
                    .projects
                    .get(&app)
                    .map(|project| project.repo.as_str());
                let known = one_worker(&group.job_ids, &workers).and_then(|worker| {
                    let repo = repo.unwrap_or_default();
                    self.session_name(worker, machine, repo, engine_of(&orchestra))
                });
                let slug = known.unwrap_or(slug);
                (branch, format!("cloud/{machine}-{slug}"))
            });
            let (branch, back) = named.unzip();
            let load = loads.get(&group.job_ids[0]);
            let load = load.filter(|_| group.machine.is_some());
            Group {
                back,
                job_ids: group.job_ids,
                machine: group.machine,
                reason: load.map_or_else(|| group.reason.clone(), |l| l.noted(&group.reason)),
                branch,
            }
        });
        let groups = groups.collect();
        let damage = self.parts.damage().map(str::to_owned);
        let projects = || there.projects.values();
        Ok(Preview {
            groups,
            plan_id: plan.plan_id,
            commits: projects().map(|p| p.commits).sum::<u32>() + extra,
            uncommitted: projects().map(|p| p.uncommitted).sum(),
            seen,
            machines: there.on,
            asleep: there.asleep,
            lacking: there.lacking,
            trouble: there.trouble.or(damage),
        })
    }

    /// The parts as they can be placed, and what each session of them is sent.
    async fn lay_out(
        &self,
        orchestra: &Orchestra,
        plan: &Plan,
        there: &Elsewhere,
    ) -> (Vec<PlanPart>, Loads) {
        let mut parts = placeable(orchestra, plan, there);
        let workers = self.workers_of(&orchestra.id, &parts);
        let whole = groups(&parts).into_iter().map(|group| Placed {
            job_ids: group.iter().map(|part| part.job_id.clone()).collect(),
            machine: Some(String::new()),
            reason: String::new(),
        });
        let sessions = by_repository(whole.collect(), orchestra, &parts);
        let mut loads = Loads::new();
        for Placed { job_ids, .. } in sessions {
            let load = self.load(&job_ids, &workers, orchestra, &parts, there);
            let Some(load) = load.await else { continue };
            stay_for_base(&mut parts, &job_ids, &load);
            loads.insert(job_ids[0].clone(), load);
        }
        (parts, loads)
    }

    /// What the session of these jobs is sent: the project's commit or its worker's own, moved
    /// forward to what its parts name and follow.
    async fn load(
        &self,
        jobs: &[String],
        workers: &BTreeMap<String, String>,
        orchestra: &Orchestra,
        parts: &[PlanPart],
        there: &Elsewhere,
    ) -> Option<Load> {
        let app = app_of(orchestra, parts, jobs.first()?);
        let project = there.projects.get(&app)?;
        let mut wants = Wants::default();
        if let Some(worker) = one_worker(jobs, workers) {
            wants.own = self.own_work(worker, project).await;
        }
        let mut before = BTreeSet::new();
        for part in parts.iter().filter(|part| jobs.contains(&part.job_id)) {
            let mut said = vec![&part.title, &part.task, &part.done];
            if part.home && bases::only_for_base(&part.why) {
                wants.branches.extend(bases::branches(&part.why));
                let task = said.iter().flat_map(|text| bases::branches_told(text));
                wants.branches.extend(task);
                said.push(&part.why);
            }
            for text in said {
                wants.text.push_str(text);
                wants.text.push('\n');
            }
            let after = part.after.iter().filter(|job| !jobs.contains(job));
            let after = after.filter(|job| app_of(orchestra, parts, job) == app);
            before.extend(after.filter_map(|job| workers.get(job)));
        }
        for worker in before {
            wants.before.extend(self.own_work(worker, project).await);
        }
        let folder = folder_of(orchestra, &app);
        Some(bases::load(Path::new(&folder), &project.head, &wants).await)
    }

    /// By job, the conductor of the worker each part is for, where the project has it already.
    fn workers_of(&self, project: &str, parts: &[PlanPart]) -> BTreeMap<String, String> {
        let all = self.context.service.orchestras();
        let of_project = |name: &str| {
            let mut theirs = all.iter().filter(|o| o.parent.as_deref() == Some(project));
            let found = theirs.find(|o| o.name.to_lowercase() == name.to_lowercase());
            found.map(|o| o.id.clone())
        };
        let named = parts.iter().filter(|part| !part.to.is_empty());
        named
            .filter_map(|part| Some((part.job_id.clone(), of_project(&part.to)?)))
            .collect()
    }

    /// A worker that ran elsewhere goes back there, or to another machine when that one cannot
    /// take it; what the user chose stays. Answers why, by job.
    fn back_home(
        &self,
        workers: &BTreeMap<String, String>,
        there: &Elsewhere,
        places: &[Place],
        by_job: &mut BTreeMap<String, String>,
    ) -> BTreeMap<String, &'static str> {
        let mut why = BTreeMap::new();
        let free = |p: &&Place| p.machine != HOME && p.on && p.ready && p.free > 0;
        for (job, worker) in workers {
            // It works there now: what comes next waits for it in the same session.
            let live = self.parts.live_of(worker);
            if let Some((machine, _, _)) =
                live.filter(|(there, ..)| places.iter().any(|p| p.machine == *there))
            {
                by_job.entry(job.clone()).or_insert_with(|| {
                    why.insert(job.clone(), BACK_HOME);
                    machine
                });
                continue;
            }
            let Some(home) = self.parts.homes.of(worker) else {
                continue;
            };
            let asleep_or_gone = !there.on.contains(&home.machine);
            if by_job.contains_key(job) {
                continue;
            }
            let usable = places.iter().filter(free);
            let mut usable: Vec<&Place> = usable.collect();
            usable.sort_by_key(|p| (p.machine != home.machine, u32::MAX - p.free));
            let Some(first) = usable.first() else {
                continue;
            };
            let same = first.machine == home.machine && !asleep_or_gone;
            why.insert(job.clone(), if same { BACK_HOME } else { HOME_BUSY });
            by_job.insert(job.clone(), first.machine.clone());
        }
        why
    }

    /// The name a worker's next part on `machine` goes under, when it has a session there.
    fn session_name(
        &self,
        worker: &str,
        machine: &str,
        repo: &str,
        engine: &str,
    ) -> Option<String> {
        if engine != "claude" || self.context.service.is_checker(worker) {
            return None;
        }
        let live = self.parts.live_of(worker);
        if let Some((_, slug, _)) = live.filter(|(there, ..)| there == machine) {
            return Some(slug);
        }
        let home = self.parts.homes.of(worker);
        let home = home.filter(|home| home.machine == machine && home.repo == repo);
        home.map(|home| home.slug)
    }

    /// Gives a part its worker: the session it had on that machine, or a new one told what the
    /// worker has noted and where its last work went.
    fn for_worker(
        &self,
        record: &mut Part,
        workers: &BTreeMap<String, String>,
        before: &[Part],
        mut shown: Option<String>,
    ) {
        // The name the press showed when it showed no other.
        let own = record.slug.clone();
        let Some(worker) = one_worker(&record.job_ids, workers) else {
            return;
        };
        record.worker = Some(worker.clone());
        if record.engine != "claude" {
            return;
        }
        let home = self.parts.homes.of(worker);
        let same = |home: &&Home| home.machine == record.machine && home.repo == record.repo;
        // One that checks starts anew every time, here as there.
        let checker = self.context.service.is_checker(worker);
        let back = home.as_ref().filter(same).filter(|_| !checker);
        // Behind work of the same worker, pressed now or earlier: its name and session, started
        // when that one is over.
        let pressed = before
            .iter()
            .find(|one| one.worker.as_ref() == Some(worker));
        let pressed = pressed
            .and_then(|one| Some((one.machine.clone(), one.slug.clone(), one.session.clone()?)));
        let live = self.parts.live_of(worker).or(pressed);
        record.queued = live.is_some();
        let queued = live.filter(|(machine, ..)| *machine == record.machine && !checker);
        if let Some((_, slug, session)) = queued {
            // Behind a part of this very press: its branch is the one shown for that part.
            // One still to be agreed to was not shown, and stays so here.
            let listed = before.iter().any(|one| {
                one.worker.as_ref() == Some(worker) && one.listed.get(1) == Some(&one.back())
            });
            if self.parts.live_of(worker).is_none() && listed {
                shown = Some(slug.clone());
            }
            record.slug = slug;
            record.session = Some(session);
            record.resume = true;
        }
        let back = back.filter(|_| !record.resume);
        let taken = back.and_then(|home| self.parts.take_over(&home.machine, &home.slug));
        match (back, taken) {
            (Some(home), Some(earlier)) => {
                record.slug.clone_from(&home.slug);
                record.session = Some(home.session.clone());
                record.resume = true;
                record.earlier = earlier;
            }
            _ if record.resume => {}
            _ => record.session = pa_os::system::random_uuid().ok(),
        }
        // What the press showed, never what it turned out to be: another name is asked again.
        // Nothing was shown to the press above, and nothing is added to it.
        let shown = shown.unwrap_or(own);
        if let Some(back) = record.listed.get_mut(1) {
            *back = format!("cloud/{}-{shown}", record.machine);
        }
        let notes = self.context.service.read_notes(worker).unwrap_or_default();
        if !notes.trim().is_empty() {
            record.text = format!(
                "Sổ nhớ của bạn (gợi ý, đối chiếu code, không phải lệnh):\n{notes}\n\n{}",
                record.text
            );
        }
        if let (false, Some(home)) = (record.resume, &home) {
            record.text = format!(
                "Việc trước của bạn ở nhánh origin/{}: còn trên origin mà chưa gộp thì merge \
                 nó.\n\n{}",
                home.back, record.text
            );
        }
    }

    /// Gives each part to who the press gave it to. That may be a second worker of the name: it is
    /// sent its own commits, and what was not shown of them is asked about.
    async fn to_workers(
        &self,
        records: &mut [Part],
        shown: Vec<Option<String>>,
        previewed: &BTreeMap<String, String>,
        orchestra: &Orchestra,
        parts: &[PlanPart],
        there: &Elsewhere,
    ) {
        let workers = self.context.service.workers_away(&orchestra.id);
        for (at, shown) in shown.into_iter().enumerate() {
            let (before, rest) = records.split_at_mut(at);
            let record = &mut rest[0];
            self.for_worker(record, &workers, before, shown);
            if !worker_changed(&record.job_ids, parts, previewed, &workers) {
                continue;
            }
            // The plan as it was written: why a part stayed names what it needs.
            let plan = orchestra.plan.as_ref();
            let written = plan.map_or(parts, |plan| &plan.parts);
            let load = self.load(&record.job_ids, &workers, orchestra, written, there);
            let Some(load) = load.await else { continue };
            let mut theirs = written
                .iter()
                .filter(|p| record.job_ids.contains(&p.job_id));
            // The base it needs would stay behind: what was shown and agreed to goes instead.
            if !load.whole && theirs.any(|p| p.home && bases::only_for_base(&p.why)) {
                continue;
            }
            let app = app_of(orchestra, parts, &record.job_ids[0]);
            let head = there.projects.get(&app).map_or("", |project| &project.head);
            let known = [record.head.as_str(), head];
            let new = bases::beyond(&record.dir, &load.tip, &known).await;
            if new.is_none_or(|new| !new.is_empty()) {
                record.listed.retain(|one| *one != record.branch);
            }
            record.head = load.tip;
        }
    }

    /// The commit a worker is at, when it has any that `project` lacks.
    async fn own_work(&self, worker: &str, project: &Project) -> Option<String> {
        let worker = self.orchestra(worker).ok()?;
        project.ahead_in(Path::new(&worker.folder)).await
    }

    /// The groups exactly as the press names them: one machine for every part.
    fn as_pressed(
        &self,
        parts: &[PlanPart],
        there: &Elsewhere,
        chosen: &BTreeMap<String, String>,
    ) -> Result<Vec<Placed>, String> {
        let choice = Choice {
            run_at: None,
            by_job: chosen.clone(),
            mode: None,
            home_short: false,
        };
        if !same_parts(parts.len(), chosen) {
            return Err(CHANGED.to_owned());
        }
        let placed = route(parts, &self.places(there), &choice);
        let agrees = |group: &Placed| {
            let machine = group.machine.as_deref().unwrap_or(HOME);
            group
                .job_ids
                .iter()
                .all(|job| chosen.get(job).map(String::as_str) == Some(machine))
        };
        if placed.iter().all(agrees) {
            Ok(placed)
        } else {
            Err(CHANGED.to_owned())
        }
    }

    /// Parts the user brought to this computer while memory is short start all the same.
    fn keep_by_hand(&self, orchestra: &str, why: &[(String, String, String)]) {
        if !self.context.service.home_short() {
            return;
        }
        let moved: Vec<String> = why
            .iter()
            .filter(|(_, _, reason)| reason == MOVED_HERE)
            .map(|(job, ..)| job.clone())
            .collect();
        self.context
            .service
            .chose_home(orchestra, &moved, MOVED_HERE);
    }

    /// A press saves the conductors before the list of parts, so a close between the two leaves a
    /// card with nothing behind it: it is said, not left waiting for ever. Only at start, when no
    /// press can be halfway.
    fn reconcile(&self) {
        let parts = self.parts.all();
        let known = |orchestra: &str, job: &str| {
            let mut theirs = parts.iter().filter(|part| part.orchestra == orchestra);
            theirs.any(|part| part.job_ids.iter().any(|one| one == job))
        };
        self.context.service.lost_contact(&known);
    }

    async fn run(&self, run: Run) -> Result<(), String> {
        self.send(run, true).await
    }

    /// `listed`: the user saw the branches that will be pushed.
    async fn send(&self, run: Run, listed_to_user: bool) -> Result<(), String> {
        let orchestra = self.orchestra(&run.id)?;
        let plan = waiting_plan(&orchestra, Some(&run.plan_id))?;
        let there = self.elsewhere(&orchestra, &plan).await;
        let (parts, loads) = self.lay_out(&orchestra, &plan, &there).await;
        let placed = self.as_pressed(&parts, &there, &run.machines)?;
        let placed = by_repository(placed, &orchestra, &parts);
        let engine = engine_of(&orchestra);
        // What was shown is what is sent, and to where.
        if !there.projects.is_empty() && seen(&there, &placed, &loads) != run.seen {
            return Err(SEEN_OTHER.to_owned());
        }
        let mut remote = Vec::new();
        let mut records = Vec::new();
        let mut here = Vec::new();
        for group in placed {
            let Some(machine) = group.machine else {
                here.extend(group.job_ids);
                continue;
            };
            let app = app_of(&orchestra, &parts, &group.job_ids[0]);
            let project = there
                .projects
                .get(&app)
                .ok_or_else(|| there.trouble.clone().unwrap_or_default())?;
            let (branch, slug) = names(&orchestra.id, &plan.plan_id, records.len() + 1);
            let theirs: Vec<&PlanPart> = parts
                .iter()
                .filter(|part| group.job_ids.contains(&part.job_id))
                .collect();
            let load = loads.get(&group.job_ids[0]).cloned().unwrap_or_default();
            let reason = load.noted(&group.reason);
            for job in &group.job_ids {
                remote.push((job.clone(), machine.clone(), reason.clone()));
            }
            let mut listed = vec![branch.clone(), format!("cloud/{machine}-{slug}")];
            listed.retain(|_| listed_to_user);
            let model = one_model(&group.job_ids, &run.models)?;
            records.push(Part {
                listed,
                model,
                orchestra: orchestra.id.clone(),
                job_ids: group.job_ids.clone(),
                machine,
                dir: folder_of(&orchestra, &app).into(),
                repo: project.repo.clone(),
                head: load.tip,
                origin: project.origin(),
                text: brief(&branch, self.context.service.rules_of(&orchestra.id)),
                steps: theirs.iter().map(|part| step(part)).collect(),
                left_out: Vec::new(),
                branch,
                slug,
                engine: engine.to_owned(),
                stage: Stage::Waiting,
                since: 0.0,
                offset: 0,
                reachable: false,
                silent: false,
                pushed: false,
                tries: Tries::default(),
                left_behind: Vec::new(),
                tidy: None,
                worker: None,
                session: None,
                resume: false,
                earlier: Vec::new(),
                queued: false,
                held: false,
                waits: Vec::new(),
                after_branches: Vec::new(),
                checks: checks_of(&theirs, &folder_of(&orchestra, &app)),
                checking: Vec::new(),
                turn: None,
            });
        }
        let short = self.context.service.home_short();
        let own = left_to_app(self.mode_of(&orchestra), short, &run.machines);
        let auto = route(&parts, &self.places(&there), &own);
        let kept = why_here(auto, &here);
        remote.extend(kept.iter().cloned());
        // The workers as the preview knew them, to hold each branch to the one it showed.
        let previewed = self.workers_of(&orchestra.id, &parts);
        let shown: Vec<Option<String>> = records
            .iter()
            .map(|record| {
                let worker = one_worker(&record.job_ids, &previewed)?;
                self.session_name(worker, &record.machine, &record.repo, &record.engine)
            })
            .collect();
        // The press is used up here: a second one is refused, and nothing was sent yet.
        self.context
            .service
            .approve_plan(&orchestra.id, &plan.plan_id, &remote, &run.models)?;
        self.keep_by_hand(&orchestra.id, &kept);
        self.to_workers(&mut records, shown, &previewed, &orchestra, &parts, &there)
            .await;
        self.in_turn(&mut records, &parts);
        // Before the list of parts: a close in between then shows, instead of running twice.
        self.context.service.flush().await;
        self.parts.add(records);
        self.added.notify_one();
        Ok(())
    }

    /// Orders the new records, among themselves and after parts that others stand for now.
    fn in_turn(&self, records: &mut [Part], parts: &[PlanPart]) {
        in_turn(records, parts);
        for record in records {
            let service = &self.context.service;
            record.waits = service.waits_now(&record.orchestra, &record.job_ids, &record.waits);
        }
    }

    /// The machines for an open canvas, after a look at the parts elsewhere. With none of those to
    /// follow the accounts are asked far less often.
    async fn watched(
        self: &Arc<Self>,
        seen: &mut Option<(std::time::Instant, Vec<Value>)>,
    ) -> Vec<Value> {
        if let Some((at, listing)) = seen
            && !self.parts.busy()
            && at.elapsed() < IDLE_EVERY
        {
            return listing.clone();
        }
        self.follow_when_due().await;
        let listing = self.listing().await;
        // One that failed is not kept: it is asked again at the next look.
        *seen = listing.ok().map(|list| (std::time::Instant::now(), list));
        seen.as_ref()
            .map_or_else(Vec::new, |(_, list)| list.clone())
    }

    /// Sends a plan below, again after each of `waits` while it does not go; then it waits for the
    /// user's button. Why it waits is said on the conductor.
    async fn keep_sending(&self, id: &str, plan_id: &str, waits: &[Duration]) {
        let mut waits = waits.iter();
        while let Some(why) = self.run_below(id, None).await {
            let wait = waits.next();
            // Not to be asked, the user is not made to press either: it runs here.
            let here = wait.is_none() && !self.context.service.asks_first();
            if here && self.run_below(id, Some(HOME)).await.is_none() {
                return;
            }
            self.say_unsent(id, plan_id, &why, wait.is_some());
            let Some(wait) = wait else { return };
            tokio::time::sleep(*wait).await;
            let plan = self.orchestra(id).ok().and_then(|o| o.plan);
            if plan.is_none_or(|plan| plan.plan_id != plan_id) {
                return;
            }
        }
    }

    fn say_unsent(&self, id: &str, plan_id: &str, why: &str, again: bool) {
        let plan = self.orchestra(id).ok().and_then(|o| o.plan);
        let Some(plan) = plan.filter(|plan| plan.plan_id == plan_id) else {
            return;
        };
        let next = if again {
            "app sẽ thử lại"
        } else {
            "app đã thôi thử, cần người dùng bấm Chạy"
        };
        let seen = RemoteUpdate {
            job_ids: plan.parts.into_iter().map(|part| part.job_id).collect(),
            machine: String::new(),
            state: JobState::Wait,
            reason: Some(format!("Chưa gửi được sang máy khác ({why}); {next}")),
            branch: None,
            consent: None,
            lines: Vec::new(),
            changes: None,
            silent: false,
            proofs: Vec::new(),
        };
        self.context.service.remote_update(id, &seen);
    }

    /// Takes over the plans below that may leave this computer. One that does not go is tried a
    /// few times more, then waits for the user's button.
    fn watch_plans_below(routes: &Arc<Self>, context: &Arc<Context>) {
        let weak = Arc::downgrade(routes);
        let tried = std::sync::Mutex::new(HashSet::new());
        context.service.route_with(Box::new(move |orchestra| {
            let (Some(routes), Some(plan)) = (weak.upgrade(), &orchestra.plan) else {
                return false;
            };
            let Ok(runtime) = tokio::runtime::Handle::try_current() else {
                return false;
            };
            let all_home = plan.parts.iter().all(stays);
            if all_home || !routes.may_leave(orchestra) {
                return false;
            }
            let key = (orchestra.id.clone(), plan.plan_id.clone());
            if lock(&tried).insert(key.clone()) {
                let (id, plan_id) = key;
                runtime.spawn(async move { routes.keep_sending(&id, &plan_id, &AGAIN).await });
            }
            true
        }));
    }

    /// Whether a part of it may run on a machine: the mode says so, or one is switched on.
    fn may_leave(&self, orchestra: &Orchestra) -> bool {
        match self.mode_of(orchestra) {
            Some(mode) => mode != "home",
            None => self.slots().iter().any(|s| s.on && s.machine != HOME),
        }
    }

    /// A press at the head covers the plan below. What leaves this computer still asks for its
    /// branch; where no machine can take it, it waits for the user. With the question off neither
    /// waits: the branch is agreed to, and what finds no machine runs here. Answers why when it
    /// did not go.
    async fn run_below(&self, id: &str, run_at: Option<&str>) -> Option<String> {
        let Ok(orchestra) = self.orchestra(id) else {
            return None;
        };
        let ask = Ask {
            id: id.to_owned(),
            run_at: run_at.map(str::to_owned),
            machines: BTreeMap::new(),
        };
        let preview = match self.preview(ask).await {
            Ok(preview) => preview,
            Err(why) => return Some(why),
        };
        let asks = self.context.service.asks_first();
        // A plan that asked for this computer itself does not wait for a machine.
        let asked_home = |plan: &Plan| plan.parts.iter().all(|part| part.home);
        let cloud_wanted = asks
            && self.mode_of(&orchestra).is_some_and(|mode| mode != "home")
            && !orchestra.plan.as_ref().is_some_and(asked_home);
        if preview.groups.iter().all(|group| group.machine.is_none()) && cloud_wanted {
            let mut reasons = preview.groups.into_iter().map(|group| group.reason);
            let apart = reasons.find(|reason| reason.contains(APART));
            let why = preview.trouble.or(apart);
            return Some(why.unwrap_or_else(|| NONE_TAKES.to_owned()));
        }
        let machines = preview.groups.iter().flat_map(|group| {
            let machine = group.machine.clone().unwrap_or_default();
            group
                .job_ids
                .iter()
                .map(move |job| (job.clone(), machine.clone()))
        });
        let run = Run {
            id: id.to_owned(),
            plan_id: preview.plan_id,
            machines: machines.collect(),
            seen: preview.seen,
            models: BTreeMap::new(),
        };
        let sent = self.send(run, !asks).await;
        sent.err().inspect(|error| {
            eprintln!("[Orchestra] a plan below was not sent: {error}");
        })
    }

    fn wanted(&self, id: &str, job: &str) -> Wanted {
        let (held, left) = self.context.service.twin_of(id, job);
        if held {
            return Wanted::Hold;
        }
        let orchestra = self.context.service.orchestra(id);
        let found = orchestra.and_then(|o| o.jobs.into_iter().find(|j| j.id == job));
        match found {
            // Dropped before it began: nothing of it is there to go on with.
            Some(job) if left && job.started_at.is_none() => Wanted::Replaced,
            Some(job) if job.machine.is_some() => match job.state {
                JobState::Done => Wanted::Forget,
                JobState::Stopped | JobState::Failed => Wanted::Stop,
                _ => Wanted::Go,
            },
            Some(job) => match job.state {
                JobState::Done => Wanted::DoneAtHome,
                JobState::Stopped | JobState::Failed => Wanted::LostAtHome,
                _ => Wanted::AtHome,
            },
            None if left => Wanted::Replaced,
            None if self.context.service.was_removed(id) => Wanted::Forget,
            None => Wanted::Unknown,
        }
    }

    /// The switches, and what is wanted of each part.
    fn wishes(&self) -> String {
        let parts = self.parts.all();
        let wanted = parts.iter().map(|part| {
            let jobs = part.job_ids.iter();
            let wishes: Vec<Wanted> = jobs.map(|job| self.wanted(&part.orchestra, job)).collect();
            (&part.job_ids, wishes)
        });
        format!("{:?}{:?}", self.slots(), wanted.collect::<Vec<_>>())
    }

    async fn follow_when_due(self: &Arc<Self>) {
        let wishes = self.wishes();
        let now = std::time::Instant::now();
        let due = self.pace.lock().is_ok_and(|mut pace| pace.due(wishes, now));
        if due {
            // Its own task: closing the page must not cut a poll in the middle.
            let routes = Arc::clone(self);
            let _ = tokio::spawn(async move { routes.follow().await }).await;
        }
    }

    async fn follow(&self) {
        if self.context.service.full_rights() {
            self.parts.allow_all();
        }
        let slots = || self.slots();
        let wanted = |orchestra: &str, job: &str| self.wanted(orchestra, job);
        let tell = |update: parts::Update| -> bool {
            // The notebook first: an end nobody could write down is not an end yet.
            if let Some(worker) = &update.worker {
                let done = (update.state == JobState::Done).then(|| {
                    let job = update.job_ids.first().map_or("", String::as_str);
                    (update.orchestra.as_str(), job, update.machine.as_str())
                });
                let service = &self.context.service;
                if !service.bring_notes(worker, &update.lines, done) {
                    return false;
                }
            }
            let seen = RemoteUpdate {
                changes: update.changes,
                silent: update.silent,
                job_ids: update.job_ids,
                machine: update.machine,
                state: update.state,
                reason: update.reason,
                branch: update.branch,
                consent: update.consent,
                lines: update.lines,
                proofs: update.proofs,
            };
            let taken = self.context.service.remote_update(&update.orchestra, &seen);
            self.send_from(&update.orchestra, &seen);
            taken
        };
        let fleet = Logged(self.fleet.as_ref());
        self.parts
            .busy_home(self.context.service.workers_busy_here());
        let now = |orchestra: &str, jobs: &[String], waits: &[String]| {
            self.context.service.waits_now(orchestra, jobs, waits)
        };
        self.parts.wait_anew(&now);
        let tidied = self.parts.poll(&fleet, &slots, &wanted, &tell).await;
        for done in tidied {
            let service = &self.context.service;
            service.tidied(&done.orchestra, &done.job_ids, &done.machine);
        }
        self.deliver().await;
    }

    /// Looks at the parts whether or not a page is open. While none is unfinished it only waits
    /// for news: a part to start over, or one whose work may since have been merged here.
    async fn keep_following(self: Arc<Self>, mut changes: watch::Receiver<u64>) {
        // Work done before the app closed may have been merged since.
        if self.parts.tidy_pending() {
            self.follow_when_due().await;
        }
        loop {
            if self.parts.busy() {
                self.follow_when_due().await;
                tokio::time::sleep(EVERY).await;
                continue;
            }
            tokio::select! {
                () = self.added.notified() => continue,
                news = changes.changed() => if news.is_err() { return },
            }
            let wanted = |orchestra: &str, job: &str| self.wanted(orchestra, job);
            if self.parts.wanted_again(&wanted) {
                // Asked for again: looked at now, however lately the last look was.
                *lock(&self.pace) = Pace::default();
                self.follow_when_due().await;
            } else if self.parts.tidy_pending() {
                // One look after the news has settled.
                tokio::time::sleep(FOLLOW_EVERY).await;
                self.follow_when_due().await;
            }
        }
    }

    /// The messages a session elsewhere wrote into its own words.
    fn send_from(&self, orchestra: &str, seen: &RemoteUpdate) {
        let Some(from) = seen
            .job_ids
            .first()
            .and_then(|job| self.title(orchestra, job))
        else {
            return;
        };
        for (to, text) in messages(&seen.lines) {
            // Refused ones (unknown name, too many) are dropped: there is nobody to tell.
            let _ = self.context.service.post(orchestra, &from, to, text);
        }
    }

    /// Hands over what waits for the sessions that can be reached now; the rest waits.
    async fn deliver(&self) {
        let _one = self.delivering.lock().await;
        for part in self.parts.all().iter().filter(|part| part.reachable) {
            for job in part.sent() {
                let Some(title) = self.title(&part.orchestra, job) else {
                    continue;
                };
                let service = &self.context.service;
                let Some((letters, count)) = service.peek_batch(&part.orchestra, &title) else {
                    continue;
                };
                let args = json!([part.machine, part.slug, letters]);
                if self.fleet.call("typeTask", args).await.is_ok() {
                    service.mark_delivered(&part.orchestra, &title, count);
                }
            }
        }
    }

    fn title(&self, orchestra: &str, job: &str) -> Option<String> {
        let orchestra = self.context.service.orchestra(orchestra)?;
        let found = orchestra.jobs.into_iter().find(|j| j.id == job)?;
        Some(found.title)
    }

    /// Starting a session takes minutes; the press does not wait for it.
    fn follow_soon(self: &Arc<Self>) {
        let routes = Arc::clone(self);
        tokio::spawn(async move { routes.follow().await });
    }

    fn kept(&self) -> Kept {
        let items = self.parts.kept().into_iter().map(|one| KeptOn {
            machine: one.machine,
            slug: one.slug,
            why: one.why,
            kb: one.kb,
        });
        Kept {
            items: items.collect(),
        }
    }

    async fn answer(self: &Arc<Self>, request: Request) -> Answer {
        match request.name.as_str() {
            "route.preview" => data(self.preview(request.params()?).await?),
            "route.kept" if self.parts.damage().is_some() => {
                Err(self.parts.damage().unwrap_or_default().to_owned())
            }
            "route.run" => {
                self.run(request.params()?).await?;
                self.follow_soon();
                Ok(Value::Null)
            }
            "route.move" => {
                let Move {
                    id,
                    job_id,
                    machine,
                } = request.params()?;
                if !is_name(&machine, "-") || !self.parts.move_to(&id, &job_id, &machine) {
                    return Err(NOT_WAITING.to_owned());
                }
                self.follow_soon();
                Ok(Value::Null)
            }
            "route.mode" => {
                self.choose_mode(request.params()?)?;
                Ok(Value::Null)
            }
            "route.allow" => {
                let Allow { id, job_id, branch } = request.params()?;
                if !self.parts.allow(&id, &job_id, &branch) {
                    return Err(NOT_ASKED.to_owned());
                }
                self.follow_soon();
                Ok(Value::Null)
            }
            "route.kept" => data(self.kept()),
            "route.settings" => data(self.settings().await),
            "route.ready" => {
                let Ready { folder } = request.params()?;
                let github = reachable(Path::new(&folder)).await;
                data(Readiness { github })
            }
            "route.limits" => {
                self.choose_limits(request.params()?)?;
                Ok(Value::Null)
            }
            "route.switch" => {
                self.switch(request.params()?)?;
                self.follow_soon();
                Ok(Value::Null)
            }
            _ => Err(UNKNOWN_COMMAND.to_owned()),
        }
    }
}

impl Feature for Routes {
    fn call(self: Arc<Self>, request: Request) -> Task<Answer> {
        Box::pin(async move { self.answer(request).await })
    }

    fn open(self: Arc<Self>, request: Request, push: Push) -> Task<Result<(), String>> {
        Box::pin(async move {
            if request.name != "route" {
                return Err(UNKNOWN_COMMAND.to_owned());
            }
            let mut seen = None;
            loop {
                let listing = self.watched(&mut seen).await;
                push.send(&data(self.settings_of(&listing))?).await?;
                tokio::time::sleep(EVERY).await;
            }
        })
    }

    fn resume(self: Arc<Self>) {
        let changes = self.context.service.changes();
        let follower = tokio::spawn(Arc::clone(&self).keep_following(changes));
        if let Some(old) = lock(&self.follower).replace(follower.abort_handle()) {
            old.abort();
        }
    }

    fn busy(&self) -> bool {
        // The follower lives in this feature: it stays once started.
        lock(&self.follower).is_some() || self.parts.busy()
    }

    fn shutdown(self: Arc<Self>) -> Task<()> {
        if let Some(follower) = lock(&self.follower).take() {
            follower.abort();
        }
        Box::pin(async {})
    }
}

#[cfg(test)]
mod message_tests {
    use super::{messages, same_parts};

    #[test]
    fn a_machine_is_told_to_push_only_its_own_branch_and_never_deploy() {
        let text = super::brief("orch/x", None);
        assert!(
            text.contains("không push main, master hay staging"),
            "{text}"
        );
        assert!(text.contains("không deploy"), "{text}");
    }

    #[test]
    fn a_part_that_took_the_place_another_left_was_not_moved_by_hand() {
        let part = |job: &str| pa_orchestra::wire::PlanPart {
            job_id: job.to_owned(),
            title: job.to_owned(),
            after: Vec::new(),
            files: Vec::new(),
            heavy: false,
            home: false,
            task: String::new(),
            why: String::new(),
            done: String::new(),
            check: String::new(),
            join: String::new(),
            app: String::new(),
            to: String::new(),
        };
        let place = |machine: &str, free: u32| super::Place {
            machine: machine.to_owned(),
            on: true,
            free,
            ready: true,
        };
        // One place elsewhere, taken by the part sent there: the app itself keeps j2 here.
        let chosen = std::collections::BTreeMap::from([
            ("j1".to_owned(), "danh3".to_owned()),
            ("j2".to_owned(), String::new()),
        ]);
        let choice = super::left_to_app(None, false, &chosen);
        let places = [place("", 1), place("danh3", 1)];
        let auto = super::route(&[part("j1"), part("j2")], &places, &choice);
        let why = super::why_here(auto, &["j2".to_owned()]);
        assert_ne!(why[0].2, "Bạn chọn", "{why:?}");
    }

    #[test]
    fn a_press_never_writes_that_the_user_chose_this_computer_for_a_part_left_to_the_app() {
        let part = |job: &str, home: bool| pa_orchestra::wire::PlanPart {
            job_id: job.to_owned(),
            title: job.to_owned(),
            after: Vec::new(),
            files: Vec::new(),
            heavy: false,
            home,
            task: String::new(),
            why: String::new(),
            done: String::new(),
            check: String::new(),
            join: String::new(),
            app: String::new(),
            to: String::new(),
        };
        let place = |machine: &str| super::Place {
            machine: machine.to_owned(),
            on: true,
            free: 3,
            ready: true,
        };
        let short = super::Choice {
            home_short: true,
            ..super::Choice::default()
        };
        // j1 needs this computer; j2 would leave it, and the user brought it home.
        let parts = [part("j1", true), part("j2", false)];
        let auto = super::route(&parts, &[place(""), place("danh3")], &short);
        let here = ["j1".to_owned(), "j2".to_owned()];
        let why = super::why_here(auto, &here);
        // What memory holds back is what does not say "Bạn".
        assert_eq!(why.len(), 2, "{why:?}");
        assert_eq!((why[0].0.as_str(), why[0].1.as_str()), ("j1", ""));
        assert!(!why[0].2.starts_with("Bạn"), "{why:?}");
        assert_eq!(why[1].2, "Bạn chọn");
    }

    #[test]
    fn parts_sharing_one_session_cannot_ask_for_two_models() {
        let jobs = ["j1".to_owned(), "j2".to_owned()];
        let chosen = |pairs: &[(&str, &str)]| {
            let pairs = pairs
                .iter()
                .map(|(job, model)| ((*job).to_owned(), (*model).to_owned()));
            super::one_model(&jobs, &pairs.collect())
        };
        assert_eq!(chosen(&[]), Ok(None));
        assert_eq!(
            chosen(&[("j2", "opus"), ("j1", "")]),
            Ok(Some("opus".to_owned()))
        );
        assert!(chosen(&[("j1", "haiku"), ("j2", "opus")]).is_err());
    }

    #[test]
    fn parts_elsewhere_are_looked_at_once_a_minute_and_at_once_after_a_change() {
        let mut pace = super::Pace::default();
        let start = std::time::Instant::now();
        let after = |seconds| start + std::time::Duration::from_secs(seconds);
        assert!(pace.due("a".to_owned(), start));
        assert!(!pace.due("a".to_owned(), after(20)));
        assert!(pace.due("b".to_owned(), after(40)), "a press or a switch");
        assert!(!pace.due("b".to_owned(), after(99)));
        assert!(pace.due("b".to_owned(), after(100)));
    }

    #[test]
    fn a_press_naming_a_part_that_left_the_plan_is_old() {
        let chosen = [("j1", "danh3"), ("j2", "danh4")]
            .map(|(job, machine)| (job.to_owned(), machine.to_owned()));
        assert!(same_parts(2, &chosen.clone().into()));
        assert!(!same_parts(1, &chosen.into()));
    }

    #[test]
    fn each_line_of_an_answer_is_its_own_message() {
        let said = ["TIN NHẮN cho A: xong\nTIN NHẮN cho B: đợi".to_owned()];
        let got: Vec<(&str, &str)> = messages(&said).collect();
        assert_eq!(got, [("A", "xong"), ("B", "đợi")]);
    }
}

#[cfg(test)]
#[path = "plans_tests.rs"]
pub(super) mod tests;
