//! What the feature knows: the plans the user has not answered yet and the work already given.

use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pa_orchestra::contract::machines::{Machine, MachineState, Machines, Plan, Work, WorkState};
use pa_orchestra::wire::{Engine, Orchestra};
use pa_os::tree::{self, Spawned};
use pa_rpc::Registry;
use serde_json::{Value, json};
use tokio::process::Command;
use tokio::sync::OnceCell;

use crate::company::services::Services;
use crate::orchestra::changes::git::run;
use crate::orchestra::feature::Task;

/// Longer than the service's own limit on one call to a machine.
const CALL_TIMEOUT: Duration = Duration::from_secs(360);
const PUSH_TIMEOUT: Duration = Duration::from_mins(2);
const ASK_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a plan the user reads stays good.
const PLAN_LIFE: Duration = Duration::from_mins(5);
const MAX_PLANS: usize = 20;
/// UTF-16 units, as the fleet counts. Under its limit with the lines this app puts before it.
const MAX_TEXT_CHARS: usize = 18_000;
const MAX_NAME_CHARS: usize = 100;

const UNREACHABLE: &str = "Không hỏi được InstaBox";
const NO_MACHINES: &str = "Không thấy máy nào. Cần cài và đăng nhập InstaBox";
const BAD_MACHINE: &str = "Tên máy không hợp lệ";
const BAD_TEXT: &str = "Lời giao việc trống hoặc quá dài";
const NOT_A_REPOSITORY: &str = "Dự án cần là kho git có nhánh và có origin";
const MANY_ADDRESSES: &str = "Origin đẩy tới nhiều nơi, chỉ giao được khi có một nơi";
const ON_MAIN: &str = "Đang ở nhánh chính và có commit chưa đẩy: tạo nhánh riêng trước";
const PLAN_GONE: &str = "Kế hoạch đã hết hạn, xem lại";
const MOVED: &str = "Dự án đã đổi từ lúc xem, xem lại";
const PUSH_FAILED: &str = "Không đẩy được nhánh lên origin";
const ASLEEP: &str = "Máy đang ngủ";

/// The fleet service of the Board, or a stand-in in tests.
pub(in crate::orchestra) trait Fleet: Send + Sync {
    fn call(&self, method: &'static str, args: Value) -> Task<Result<Value, String>>;
}

/// The real one, started at the first question.
pub(in crate::orchestra) struct Service(Arc<OnceCell<Services>>);

/// One for the app: each has its own memory of what the machines said, and would ask them again.
impl Default for Service {
    fn default() -> Self {
        static ONE: LazyLock<Arc<OnceCell<Services>>> = LazyLock::new(Arc::default);
        Self(Arc::clone(&ONE))
    }
}

impl Fleet for Service {
    fn call(&self, method: &'static str, args: Value) -> Task<Result<Value, String>> {
        let services = Arc::clone(&self.0);
        Box::pin(async move {
            let settings = pa_services::Settings::default();
            let start = || Services::start("fleet", &settings, Registry::new());
            let services = services.get_or_try_init(start).await;
            let services = services.map_err(|_| UNREACHABLE.to_owned())?;
            let params = json!({ "method": method, "args": args });
            let answer = services.call("fleet.cloud", params, CALL_TIMEOUT).await;
            // The service's sentences are written for the user.
            answer.map_err(|error| error.to_string())
        })
    }
}

/// What a yes would send.
struct Planned {
    orchestra: String,
    wire: Plan,
    /// The repository's name, and where a push would go.
    repo: String,
    address: String,
    head: String,
    text: String,
    /// The name of the work and of its session.
    slug: String,
    at: Instant,
}

struct Given {
    slug: String,
    /// When the work was last noted: an older listing cannot say its session is gone.
    at: f64,
    work: Work,
}

pub(super) struct Cloud {
    fleet: Box<dyn Fleet>,
    plans: Mutex<HashMap<String, Planned>>,
    /// By conductor.
    given: Mutex<HashMap<String, Given>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Cloud {
    pub(super) fn new(fleet: Box<dyn Fleet>) -> Self {
        Self {
            fleet,
            plans: Mutex::default(),
            given: Mutex::default(),
        }
    }

    pub(super) async fn machines(&self) -> Machines {
        let (machines, trouble) = match self.listing().await {
            Ok(list) if list.is_empty() => (Vec::new(), Some(NO_MACHINES.to_owned())),
            Ok(list) => (list.iter().map(machine).collect(), None),
            Err(trouble) => (Vec::new(), Some(trouble)),
        };
        Machines { machines, trouble }
    }

    /// `readRunningTmux`: the one question that never wakes a machine.
    async fn listing(&self) -> Result<Vec<Value>, String> {
        let answer = self.fleet.call("readRunningTmux", json!([])).await?;
        Ok(answer["machines"].as_array().cloned().unwrap_or_default())
    }

    /// Reads the project; sends nothing.
    pub(super) async fn plan(
        &self,
        orchestra: &Orchestra,
        machine: &str,
        text: &str,
    ) -> Result<Plan, String> {
        if !is_name(machine, "-") {
            return Err(BAD_MACHINE.to_owned());
        }
        let text = text.trim();
        if text.is_empty() || text.encode_utf16().count() > MAX_TEXT_CHARS {
            return Err(BAD_TEXT.to_owned());
        }
        let project = Path::new(&orchestra.folder);
        let state = Project::read(project).await?;
        if state.is_main() && state.commits > 0 {
            return Err(ON_MAIN.to_owned());
        }
        let plan_id = pa_os::system::random_uuid().map_err(|error| error.to_string())?;
        let slug = slug(&orchestra.id);
        let wire = Plan {
            plan_id: plan_id.clone(),
            machine: machine.to_owned(),
            repo: shown(&state.address),
            back: format!("cloud/{machine}-{slug}"),
            branch: state.branch,
            commits: state.commits,
            uncommitted: state.uncommitted,
        };
        let mut plans = lock(&self.plans);
        plans.retain(|_, plan| plan.at.elapsed() < PLAN_LIFE);
        if plans.len() >= MAX_PLANS {
            plans.clear();
        }
        let planned = Planned {
            orchestra: orchestra.id.clone(),
            wire: wire.clone(),
            repo: state.repo,
            address: state.address,
            head: state.head,
            text: text.to_owned(),
            slug,
            at: Instant::now(),
        };
        plans.insert(plan_id, planned);
        Ok(wire)
    }

    /// The conductor a plan is for.
    pub(super) fn owner(&self, plan_id: &str) -> Result<String, String> {
        let plans = lock(&self.plans);
        let plan = plans.get(plan_id).ok_or(PLAN_GONE)?;
        Ok(plan.orchestra.clone())
    }

    /// The user said yes: pushes the branch and gives the work, once.
    pub(super) async fn give(&self, orchestra: &Orchestra, plan_id: &str) -> Result<(), String> {
        let planned = lock(&self.plans).remove(plan_id);
        let planned = planned.filter(|p| p.at.elapsed() < PLAN_LIFE && p.orchestra == orchestra.id);
        let planned = planned.ok_or(PLAN_GONE)?;
        let project = Path::new(&orchestra.folder);
        let now = Project::read(project).await?;
        if now.head != planned.head
            || now.branch != planned.wire.branch
            || now.address != planned.address
        {
            return Err(MOVED.to_owned());
        }
        let slug = planned.slug.clone();
        self.note(&planned, &slug, WorkState::Sending, None);
        let sent = self.send(orchestra, &planned, &slug, now.is_main()).await;
        let (state, message) = match &sent {
            Ok(()) => (WorkState::Running, None),
            Err(why) => (WorkState::Failed, Some(why.clone())),
        };
        self.note(&planned, &slug, state, message);
        sent
    }

    async fn send(
        &self,
        orchestra: &Orchestra,
        planned: &Planned,
        slug: &str,
        main: bool,
    ) -> Result<(), String> {
        let Plan {
            machine, branch, ..
        } = &planned.wire;
        let mut text = planned.text.clone();
        // A machine starts from the remote's main: any other branch has to be there, and named.
        if !main {
            let project = Path::new(&orchestra.folder);
            push(project, &planned.head, branch, PUSH_TIMEOUT).await?;
            text = format!(
                "Việc nằm ở nhánh origin/{branch}. Trước tiên chạy: \
                 git fetch origin {branch} && git merge --no-edit origin/{branch}\n\n{text}"
            );
        }
        let engine = match orchestra.engine {
            Some(Engine::Omp) => "omp",
            _ => "claude",
        };
        let task = json!([machine, planned.repo, slug, text, engine]);
        self.fleet.call("createTask", task).await.map(drop)
    }

    fn note(&self, planned: &Planned, slug: &str, state: WorkState, message: Option<String>) {
        let work = Work {
            machine: planned.wire.machine.clone(),
            branch: planned.wire.branch.clone(),
            state,
            tail: Vec::new(),
            question: None,
            message,
        };
        let given = Given {
            slug: slug.to_owned(),
            at: now_ms(),
            work,
        };
        lock(&self.given).insert(planned.orchestra.clone(), given);
    }

    /// Whether given work may still run: only this app knows which conductor it belongs to.
    pub(super) fn busy(&self) -> bool {
        lock(&self.given)
            .values()
            .any(|given| !matches!(given.work.state, WorkState::Ended | WorkState::Failed))
    }

    /// Where the work of a conductor stands, asked without waking its machine.
    pub(super) async fn work(&self, orchestra: &str) -> Option<Work> {
        let (slug, at, mut work) = {
            let given = lock(&self.given);
            let given = given.get(orchestra)?;
            (given.slug.clone(), given.at, given.work.clone())
        };
        if matches!(
            work.state,
            WorkState::Sending | WorkState::Failed | WorkState::Ended
        ) {
            return Some(work);
        }
        self.look(&slug, at, &mut work).await;
        if let Some(given) = lock(&self.given).get_mut(orchestra)
            && given.slug == slug
        {
            given.work = work.clone();
        }
        Some(work)
    }

    async fn look(&self, slug: &str, at: f64, work: &mut Work) {
        let asked_before = work.question.take();
        work.question = None;
        work.message = None;
        let found = self.listing().await.map(|list| {
            list.into_iter()
                .find(|entry| entry["agent_id"] == work.machine.as_str())
        });
        let awake = match found {
            Ok(Some(entry)) if entry["received_at"].as_f64() > Some(0.0) => entry,
            other => {
                work.state = WorkState::Unknown;
                work.message = Some(other.err().unwrap_or_else(|| ASLEEP.to_owned()));
                return;
            }
        };
        let there = awake["tmux"].as_array().into_iter().flatten();
        if !there.into_iter().any(|session| session["name"] == slug) {
            // The fleet keeps a listing for a while: one taken before the session knows nothing.
            if awake["received_at"].as_f64() > Some(at) {
                work.state = WorkState::Ended;
            } else {
                work.question = asked_before;
            }
            return;
        }
        let asking = json!([work.machine, [slug]]);
        let asked = self.fleet.call("peekAsking", asking).await;
        work.question = asked
            .ok()
            .and_then(|all| all[slug].as_str().map(str::to_owned));
        work.state = if work.question.is_some() {
            WorkState::Asking
        } else {
            WorkState::Running
        };
    }
}

/// One entry of the listing; a machine that is off has never reported.
fn machine(entry: &Value) -> Machine {
    let seen = entry["received_at"].as_f64().filter(|at| *at > 0.0);
    let sessions = entry["tmux"].as_array().map_or(0, Vec::len);
    Machine {
        machine: entry["agent_id"].as_str().unwrap_or_default().to_owned(),
        state: if seen.is_some() {
            MachineState::Awake
        } else {
            MachineState::Asleep
        },
        #[expect(clippy::cast_possible_truncation, reason = "a time in milliseconds")]
        seen_at: seen.map(|at| at as i64),
        sessions: u32::try_from(sessions).unwrap_or(u32::MAX),
    }
}

/// Letters, digits and `extra`, not starting with a dash: safe as an argument and in a command.
pub(super) fn is_name(text: &str, extra: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_NAME_CHARS
        && !text.starts_with('-')
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
}

/// The name of the work and of its session: unique enough for one conductor after the other.
fn slug(orchestra: &str) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let seconds = now.map_or(0, |since| since.as_secs());
    format!("orch-{orchestra}-{seconds}")
}

pub(super) fn now_ms() -> f64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0.0, |since| since.as_secs_f64() * 1000.0)
}

/// A remote's address as the user may read it: host and path, never a login or a query.
pub(super) fn shown(address: &str) -> String {
    let address = address.split(['?', '#']).next().unwrap_or_default();
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let host_end = rest.find('/').unwrap_or(rest.len());
    let rest = rest[..host_end]
        .rfind('@')
        .map_or(rest, |at| &rest[at + 1..]);
    rest.trim_end_matches('/')
        .trim_end_matches(".git")
        .to_owned()
}

/// What a plan says about the project.
pub(super) struct Project {
    pub(super) repo: String,
    /// The one address a push to origin goes to.
    address: String,
    branch: String,
    pub(super) head: String,
    pub(super) commits: u32,
    pub(super) uncommitted: u32,
}

impl Project {
    pub(super) fn origin(&self) -> String {
        mark(&self.address)
    }

    /// The commit a worker's own folder is at and how many more it has than what is sent, when it
    /// has any: they are on a branch of its own, which the project's folder does not show.
    pub(super) async fn ahead_in(&self, folder: &Path) -> Option<(String, u32)> {
        let range = format!("{}..HEAD", self.head);
        let count = run(folder, &["rev-list", "--count", &range]).await.ok()?;
        let count = count.text.trim().parse().ok().filter(|count| *count > 0)?;
        let head = run(folder, &["rev-parse", "HEAD"]).await.ok()?;
        Some((head.text.trim().to_owned(), count))
    }

    /// What a press agrees to send, and where.
    pub(super) fn seen(&self) -> String {
        mark(&format!("{} {}", self.head, self.address))
    }
}

impl Project {
    fn is_main(&self) -> bool {
        // Where file names ignore case, `Main` is `main`.
        ["main", "master"]
            .iter()
            .any(|name| self.branch.eq_ignore_ascii_case(name))
    }

    pub(super) async fn read(dir: &Path) -> Result<Self, String> {
        let line = async |args: &[&str]| {
            let out = run(dir, args).await;
            let out = out.map_err(|_| NOT_A_REPOSITORY.to_owned())?;
            Ok::<_, String>(out.text.trim().to_owned())
        };
        let branch = line(&["symbolic-ref", "--quiet", "--short", "HEAD"]).await?;
        let address = push_address(dir).await?;
        // Only the last part: an address may carry a token before it.
        let last = address
            .trim_end_matches('/')
            .rsplit(['/', '\\', ':'])
            .next();
        let repo = last.unwrap_or_default().trim_end_matches(".git").to_owned();
        if !is_name(&repo, "._-") || !is_name(&branch, "._-/") {
            return Err(NOT_A_REPOSITORY.to_owned());
        }
        let head = line(&["rev-parse", "HEAD"]).await?;
        let ahead = line(&["rev-list", "--count", "HEAD", "--not", "--remotes=origin"]).await?;
        let dirty = run(dir, &["status", "--porcelain"]).await?;
        Ok(Self {
            repo,
            address,
            branch,
            head,
            commits: ahead.parse().unwrap_or(0),
            uncommitted: u32::try_from(dirty.text.lines().count()).unwrap_or(u32::MAX),
        })
    }
}

/// Where a push to origin goes; one address, as the user is shown one.
pub(super) async fn push_address(dir: &Path) -> Result<String, String> {
    let args = ["remote", "get-url", "--push", "--all", "origin"];
    let out = run(dir, &args).await;
    let address = out
        .map_err(|_| NOT_A_REPOSITORY.to_owned())?
        .text
        .trim()
        .to_owned();
    if address.lines().count() > 1 {
        return Err(MANY_ADDRESSES.to_owned());
    }
    Ok(address)
}

/// A short mark of a text that may hold a token, to tell later whether it changed (FNV-1a).
pub(super) fn mark(text: &str) -> String {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}")
}

/// Pushes one commit to one branch of origin. Past the limit it is stopped with all it started
/// (a hook, a credential helper).
pub(super) async fn push(
    dir: &Path,
    head: &str,
    branch: &str,
    limit: Duration,
) -> Result<(), String> {
    let spawned = tree::spawn_command(push_command(dir, head, branch));
    let Spawned { mut child, tree } = spawned.map_err(|_| PUSH_FAILED.to_owned())?;
    drop(child.stdin.take());
    // Read away: a hook that writes to a full or closed pipe would never end, or fail the push.
    if let (Some(mut out), Some(mut err)) = (child.stdout.take(), child.stderr.take()) {
        tokio::spawn(async move { tokio::io::copy(&mut out, &mut tokio::io::sink()).await });
        tokio::spawn(async move { tokio::io::copy(&mut err, &mut tokio::io::sink()).await });
    }
    let done = tokio::time::timeout(limit, child.wait()).await;
    if done.is_ok() {
        // What git leaves on purpose, a credential cache, stays.
        tree.release();
    } else {
        tree.kill();
    }
    match done {
        Ok(Ok(status)) if status.success() => Ok(()),
        _ => Err(PUSH_FAILED.to_owned()),
    }
}

/// Whether the project's origin answers. Nothing is sent, nothing asks at a terminal, and what git
/// said stays here: it may hold the address.
pub(super) async fn reachable(dir: &Path) -> bool {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(dir)
        .args(["ls-remote", "--quiet", "--heads", "origin"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let done = tokio::time::timeout(ASK_TIMEOUT, command.status()).await;
    matches!(done, Ok(Ok(status)) if status.success())
}

/// `git push origin <commit>:refs/heads/<branch>`, never forced, never asking at a terminal, and
/// nothing beside it whatever the user's settings add.
pub(super) fn push_command(dir: &Path, head: &str, branch: &str) -> Command {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(dir)
        .args(["push", "--quiet", "--no-follow-tags"])
        .args(["--recurse-submodules=no", "origin"])
        .arg(format!("{head}:refs/heads/{branch}"))
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE");
    command
}
