//! One conductor as a pure state machine: commands, stream lines and time go in; the state and the
//! [`Effect`]s for the runner come out. No IO, no clock.
//!
//! Every process has a generation. An event of another generation than the live one is ignored, so
//! a process that was stopped can say what it wants.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub use crate::accounts::Chosen;
use crate::job::{self, Child, Entry, clip};
use crate::question::{self, Answered, Pending};
use crate::wire::{
    Account, App, ChatBody, ChatItem, Engine, Habit, Job, JobState, LogKind, LogLine, Orchestra,
    OrchestraState, Plan, Role, Talk,
};
use crate::{habit, lavish, omp, permission, plan, prompt, steps};

mod assign;
mod at_desk;
mod consent;
mod doubles;
mod memory;
pub(crate) use memory::filtered;
pub use memory::{ask_notes_at_end, notes_in};
pub(crate) use memory::{filtered as filtered_notes, kept as kept_notes};
mod fields;
pub use fields::from_folder;
mod places;
pub(crate) mod points;
mod watch;
pub use watch::{is_check, proof_of, tell_silent};

pub(crate) use crate::git::Worktree;
pub(crate) use assign::Terms;
pub(crate) use assign::folder_holder;
pub use assign::{
    Work, folder_owed, heavy_behind, heavy_waits, mark_begun, overtaken, share_steps, share_waits,
};
pub use places::hand_out;
mod screen;
mod seats;
mod traced;
pub(crate) use at_desk::place;
pub use seats::{NO_LIMIT, refuse_busy, seat, seat_held};
pub(crate) use seats::{place_wanted, places_held};
mod history;
mod knows;
mod mail;
mod news;
mod one_job;
mod remote;

pub use remote::{RemoteUpdate, TOOL_MARK};

const MAX_JOBS: usize = 40;
/// A program that rests this long has nothing left to take in.
const HEARD_MS: i64 = 5_000;
/// How long a program that ended its first turn without a word may take to start the next one.
const HOLLOW_MS: i64 = 10_000;
const MAX_MODEL_NAME: usize = 100;
/// Bytes of a part's task shown on its card.
const MAX_TASK: usize = 200;
/// Background commands remembered at once.
const MAX_COMMANDS: usize = 100;
const MAX_CHAT: usize = 200;
const MAX_CHAT_BYTES: usize = 16 * 1024;
const MAX_STEPS: usize = 40;
const MAX_STEP_BYTES: usize = 300;
/// Lines shown of what a tool gave back.
const STEP_LINES: usize = 3;
const MAX_ERROR_BYTES: usize = 500;
/// Messages that wait for the next process.
const MAX_QUEUED: usize = 20;
/// Questions open at once, and tool calls whose subagent is remembered.
const MAX_PENDING: usize = 100;
const MAX_OWNERS: usize = 1000;
/// What the conductor is told when it edits a file itself.
const DELEGATE: &str =
    "You are the conductor: do not edit files yourself. Give this change to a subagent.";
/// How long a process may take to leave once its stdin is closed.
const CLOSE_GRACE_MS: i64 = 15_000;

const SIGNED_OUT: &str = "Claude Code chưa đăng nhập";
const ENDED_EARLY: &str = "Claude Code dừng giữa chừng";
const TURN_FAILED: &str = "Lượt này gặp lỗi";
const AWAY: &str = "Còn phần đang chờ hoặc đang chạy ở nơi khác";
const FORGOTTEN: &str = "Không mở lại được phiên cũ: phiên mới này không còn nhớ những gì đã \
    nói. Kiểm lại trước khi tin vào trí nhớ của nó.";
const BUSY: &str = "Đang làm việc, đợi xong rồi đổi";
const EMPTY_MESSAGE: &str = "Chưa có nội dung";
/// A child nobody gave a title.
const NAMELESS: &str = "Việc phụ";
const NO_JOB: &str = "Không thấy việc này";
const TOO_MANY: &str = "Đang chờ quá nhiều tin, thử lại sau";
const ANSWERED: &str = "Câu hỏi này đã xong";
const BAD_ANSWER: &str = "Câu trả lời không hợp lệ";

/// What the machine asks its runner to do, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Start a process.
    Spawn {
        /// The process's number.
        generation: u64,
        /// The conversation to continue; `None` starts a new one.
        resume: Option<String>,
    },
    /// Start a process in a terminal of the app; what is written to it is typed there.
    Screen {
        /// The process's number.
        generation: u64,
        /// The conversation to continue; `None` starts a new one.
        resume: Option<String>,
    },
    /// Write one line to stdin.
    Write {
        /// The process.
        generation: u64,
        /// The line, without its newline.
        line: String,
    },
    /// Close stdin: Claude finishes and leaves.
    CloseStdin {
        /// The process.
        generation: u64,
    },
    /// Stop the process tree.
    Kill {
        /// The process.
        generation: u64,
    },
    /// Write the notes of the session, then say whether it worked.
    Notes {
        /// The filtered notes.
        text: String,
    },
    /// What the user decided: it goes into the project's notebook.
    Decided {
        /// Each question with its answer.
        points: Vec<String>,
    },
}

/// What the head conductor cannot do at all: it only splits, follows and sums up.
const DESTROYS: &str = "Refused by the app: this throws away work nobody can get back. Commit it \
on a branch of its own instead.";
const HEAD_DENIED: &str = "Bash,PowerShell,Monitor,Edit,Write,NotebookEdit,Agent,Task,ListAgents";
/// The head and a project only direct.
const PROJECT_DENIED: &str = "Edit,Write,NotebookEdit,Agent,Task";
/// Who checks reads and runs, and changes nothing.
const CHECKER_DENIED: &str = "Agent,Task,Edit,Write,NotebookEdit";
/// A worker's model unless the user picks another.
const WORKER_MODEL: &str = "sonnet";
/// What a worker takes for work across repositories or on the shape of an API.
const DEEP_MODEL: &str = "opus";
/// A worker of such a name checks the work of others.
const CHECKER_STARTS: [&str; 2] = ["kiểm thử", "soát"];
/// Whole words of a name that make a checker of it: "code-reviewer" is one, "preview" is not.
const CHECKER_WORDS: [&str; 2] = ["review", "reviewer"];
/// Only as the whole name: "test-writer" writes tests.
const CHECKER_WHOLE: [&str; 2] = ["test", "tester"];

/// The name without its number: "Web 2" does the same work as "Web".
pub(crate) fn family(name: &str) -> &str {
    let numbered = name
        .rsplit_once(' ')
        .filter(|(base, number)| !base.is_empty() && number.parse::<u32>().is_ok());
    numbered.map_or(name, |(base, _)| base)
}

/// Whether a worker of this name only checks.
pub(crate) fn names_checker(name: &str) -> bool {
    let name = name.to_lowercase();
    let name = family(&name);
    let mut words = name.split([' ', '-', '_']);
    CHECKER_STARTS.iter().any(|start| name.starts_with(start))
        || words.any(|word| CHECKER_WORDS.contains(&word))
        || CHECKER_WHOLE.contains(&name)
}
/// A conductor saved while it was on work from above: that work is over.
const INTERRUPTED: &str = "Bị dừng vì app đóng";
const GO_ON: &str = "(App) App đã đóng giữa chừng và vừa mở lại; subagent và lệnh nền lúc đó đã \
    dừng. Xem `git status` và phần đã làm, rồi làm tiếp việc đang dở tới khi xong và báo cáo như đã dặn.";
const UNREADABLE: &str = "(App) App không đọc được khối kế hoạch (sai JSON, bị cắt hoặc không có phần \
    nào). In lại cả khối ```plan với JSON đúng.";
/// How long a command left running may keep the place of a program that does nothing else.
const COMMANDS_MS: i64 = 10 * 60_000;
/// Work of a worker on another machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Elsewhere {
    pub(crate) machine: String,
    /// None named is unknown.
    pub(crate) files: Vec<String>,
}

/// What `orchestra.json` keeps of a conductor.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Saved {
    id: String,
    name: String,
    folder: String,
    look: u32,
    session: Option<String>,
    next: u64,
    jobs: Vec<Job>,
    chat: Vec<ChatItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    engine: Option<Engine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account: Option<Chosen>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    taken: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    history: Vec<Child>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    talk: Vec<Talk>,
    /// Where the children run, when not left to the app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mode: Option<String>,
    /// Sessions replaced by a new one after their notes were saved.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    old: Vec<String>,
    /// The plan that waits for the user's press.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    plan: Option<Plan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    habit: Option<Habit>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pages: Vec<at_desk::Shown>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    given: Vec<u64>,
    /// What ended elsewhere and the conductor has not been told.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    news: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<String>>,
    /// The head conductor.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    lead: bool,
    /// For a worker: the project's conductor it works for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    below: Option<String>,
    /// Work given to it from above that has not started, and the one it is on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    inbox: Vec<Work>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rules: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    files_below: BTreeMap<String, Vec<String>>,
    /// The worker of each job here that went to another machine.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    away: BTreeMap<String, String>,
    /// For a worker: the machine that has its work, and the files that work changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    elsewhere: Option<Elsewhere>,
    /// By job given below, when it counts as done and the command that proves it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    terms: BTreeMap<String, assign::Terms>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tree: Option<Worktree>,
    /// For a worker: what it did so far.
    #[serde(default, skip_serializing_if = "knows::Known::is_empty")]
    known: knows::Known,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    doing: Option<Work>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    waiting: Option<consent::Waiting>,
    /// Its repositories; without it, not looked for yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    apps: Option<Vec<App>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    held: Vec<crate::wire::Ask>,
    /// Parts given twice, with the open one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    doubles: Vec<(String, String)>,
    /// Parts that left, with the one that stands for them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    stood_in: Vec<(String, String)>,
}

#[derive(Debug)]
#[expect(clippy::struct_excessive_bools, reason = "each is a fact of its own")]
struct Process {
    /// Its instructions changed since its start.
    stale: bool,
    /// What is forbidden it now, until a message has carried it there.
    untold: Option<String>,
    generation: u64,
    /// A turn runs, or a message was just written.
    busy: bool,
    /// Since when nothing runs, or since when stdin is closed.
    since: i64,
    closing: bool,
    /// What was written before Claude showed the conversation is open.
    unconfirmed: Vec<String>,
    /// Background commands that still run; the end of the process would end them.
    commands: HashSet<String>,
    /// It said or did something.
    spoke: bool,
    /// Its first turn ended without a word: the end of the work is not believed yet, since then.
    hollow: Option<i64>,
    shown: screen::Shown,
    /// It asks the user something in its terminal.
    asks_there: bool,
}

/// One conductor.
#[derive(Debug)]
#[expect(clippy::struct_excessive_bools, reason = "each is a fact of its own")]
pub struct Conductor {
    id: String,
    name: String,
    folder: String,
    look: u32,
    /// Claude's id of the conversation, once Claude named it.
    session: Option<String>,
    /// Numbers the next chat item, job or question.
    next: u64,
    jobs: Vec<Entry>,
    chat: VecDeque<ChatItem>,
    /// The children's messages.
    talk: Vec<Talk>,
    asks: VecDeque<Pending>,
    /// The subagent (its tool use) a tool use belongs to.
    owners: HashMap<String, String>,
    /// Edits the conductor itself asked for, by tool use: its subagents' are not among them.
    own_edits: HashSet<String>,
    /// The tool calls that have not come back, and what goes into the trace.
    traced: traced::Traced,
    /// The newest of them and what came back.
    steps: VecDeque<LogLine>,
    /// Jobs that ended since the last start, and what the last start followed.
    ended: Vec<String>,
    follows: Vec<String>,
    error: Option<String>,
    signed_out: bool,
    process: Option<Process>,
    generation: u64,
    /// Messages for the next process.
    queued: Vec<String>,
    version: u64,
    saved_version: u64,
    /// The repository of the project and its branch, as [`Conductor::see_repository`] last told.
    repository: Option<String>,
    /// Calls that start a subagent in its own worktree.
    isolated: HashSet<String>,
    /// `None`: Claude Code.
    engine: Option<Engine>,
    account: Option<Chosen>,
    /// The session was started elsewhere and has not gone on here yet.
    taken: bool,
    history: Vec<Child>,
    /// The model the program is started with; without it, its own.
    model: Option<String>,
    mode: Option<String>,
    consent: consent::Consent,
    places: places::Places,
    news: news::News,
    /// A place is free for its program; only a worker needs one.
    may_spawn: bool,
    /// Another worker comes first, for the place or for the heavy turn: its next program waits.
    yields: bool,
    /// A worker's own worktree: the repository it is of, and its branch.
    tree: Option<Worktree>,
    /// Tokens the last answer read.
    context: Option<u64>,
    old: Vec<String>,
    noting: memory::Noting,
    /// `None`: the program starts every tool server the user has.
    tools: Option<Vec<String>>,
    role: Option<Role>,
    inbox: Vec<Work>,
    away: BTreeMap<String, String>,
    elsewhere: Option<Elsewhere>,
    /// The files each job given below named, by job.
    rules: Option<String>,
    files_below: BTreeMap<String, Vec<String>>,
    doing: Option<Work>,
    apps: Option<Vec<App>>,
    /// The head's id, set by the service.
    parent: Option<String>,
    terms: BTreeMap<String, assign::Terms>,
    known: knows::Known,
    /// Questions asked before the app last closed, still waiting.
    held: Vec<crate::wire::Ask>,
    /// The habit that waits for the user's yes.
    habit: Option<Habit>,
    /// Pages it made for the user to look at.
    pages: Vec<at_desk::Shown>,
    /// Where in the talk others gave it work: no words of the user.
    given: Vec<u64>,
    /// What is to be sent back to the program once its turn ends.
    send_back: Option<String>,
    /// Plans sent back in a row.
    sent_back: u8,
    /// The parts of its last plan that are open already, until it is told so.
    twice: Vec<doubles::Twice>,
    /// Parts given a second time, each with the open one it waits for.
    doubles: Vec<(String, String)>,
    /// Parts that were dropped or left, each with the one that stands for it now; oldest first.
    stood_in: Vec<(String, String)>,
    /// The parts of its last plan with those they take the place of, once it runs.
    instead: Vec<(String, Vec<String>)>,
    /// The open jobs it was told so of, with the new title, and whether the job had begun then.
    said_twice: HashMap<String, bool>,
    /// What is seen of the work under way.
    watch: watch::Watch,
    /// When the last answer ended.
    rested_at: Option<i64>,
    /// The user wants its program in a terminal.
    screen: bool,
}

impl Conductor {
    /// A child or a worker works on this computer now.
    #[must_use]
    pub fn working_at_home(&self) -> bool {
        let here = |job: &Entry| {
            job.wire.machine.is_none() && job.wire.to.is_none() && job.wire.state == JobState::Run
        };
        // A worker does its work itself.
        let works = self.is_worker() && self.mid_turn() && self.asks.is_empty();
        works || self.jobs.iter().any(here)
    }

    /// What is checked out where the project is, as the runner sees it just before a line that
    /// needs to know; `root` is the repository's top folder.
    pub fn see_repository(&mut self, root: &str) {
        self.repository = Some(root.to_owned());
    }

    /// A conductor that has said nothing yet.
    #[must_use]
    pub fn new(id: &str, name: &str, folder: &str, look: u32) -> Self {
        Self::restore(Saved {
            id: id.to_owned(),
            name: name.to_owned(),
            folder: folder.to_owned(),
            look,
            session: None,
            next: 1,
            jobs: Vec::new(),
            chat: Vec::new(),
            engine: None,
            account: None,
            taken: false,
            history: Vec::new(),
            model: None,
            talk: Vec::new(),
            habit: None,
            pages: Vec::new(),
            given: Vec::new(),
            mode: None,
            plan: None,
            news: Vec::new(),
            tools: Some(Vec::new()),
            lead: false,
            apps: None,
            below: None,
            inbox: Vec::new(),
            files_below: BTreeMap::new(),
            terms: BTreeMap::new(),
            held: Vec::new(),
            rules: None,
            known: knows::Known::default(),
            doubles: Vec::new(),
            stood_in: Vec::new(),
            tree: None,
            doing: None,
            away: BTreeMap::new(),
            elsewhere: None,
            waiting: None,
            old: Vec::new(),
        })
    }

    /// The head conductor: no tool server of the user, and no way to change anything.
    #[must_use]
    pub fn head(id: &str, name: &str, folder: &str, look: u32) -> Self {
        let mut head = Self::new(id, name, folder, look);
        head.role = Some(Role::Lead);
        head
    }

    /// Whether its repositories were never looked for.
    #[must_use]
    pub fn unlisted(&self) -> bool {
        self.apps.is_none()
    }

    /// Lists its repositories.
    pub fn set_apps(&mut self, apps: Vec<App>) {
        self.apps = Some(apps);
        self.changed();
    }

    /// Whether this is the head conductor.
    #[must_use]
    pub fn is_lead(&self) -> bool {
        self.role == Some(Role::Lead)
    }

    /// Where the head works; the app's own data folder may have moved.
    pub fn move_to(&mut self, folder: &str) {
        folder.clone_into(&mut self.folder);
    }

    /// The one it is below.
    #[must_use]
    pub fn parent(&self) -> Option<&str> {
        self.parent.as_deref()
    }

    /// Its place among the others; a project's conductor has none.
    #[must_use]
    pub fn role(&self) -> Option<Role> {
        self.role
    }

    #[must_use]
    pub(crate) fn is_worker(&self) -> bool {
        self.role == Some(Role::Worker)
    }

    /// Makes it a lasting worker of a project.
    pub fn make_worker(&mut self, project: &str) {
        self.role = Some(Role::Worker);
        self.model = Some(WORKER_MODEL.to_owned());
        self.apps = Some(Vec::new());
        self.set_parent(project);
    }

    /// A job here went to another machine with this worker.
    pub(crate) fn set_away(&mut self, job: &str, worker: &str, files: &[String], terms: Terms) {
        self.away.insert(job.to_owned(), worker.to_owned());
        self.files_below.insert(job.to_owned(), files.to_vec());
        // Kept for when it is brought home: it goes to its worker again, on the same terms.
        self.terms.insert(job.to_owned(), terms);
        self.changed();
    }

    /// By job, the worker that has it elsewhere.
    pub(crate) fn away(&self) -> &BTreeMap<String, String> {
        &self.away
    }

    /// The jobs `worker` has on another machine that are not over.
    pub(crate) fn away_jobs(&self, worker: &str) -> Vec<String> {
        let theirs = self.jobs.iter().filter(|job| {
            job.wire.machine.is_some()
                && !job.over()
                && self.away.get(&job.wire.id).is_some_and(|one| one == worker)
        });
        theirs.map(|job| job.wire.id.clone()).collect()
    }

    /// The workers whose parts `job` comes after.
    pub(crate) fn workers_before(&self, job: &str) -> Vec<String> {
        let find = |id: &str| self.jobs.iter().find(|one| one.wire.id == id);
        let after = find(job).into_iter().flat_map(|one| &one.wire.after);
        after.filter_map(|id| find(id)?.wire.to.clone()).collect()
    }

    pub(crate) fn busy_here(&self) -> bool {
        // Not what waits in the box: that is opened only once its part elsewhere is over.
        let works = self.doing.is_some() || self.is_active();
        self.is_worker() && works
    }

    pub(crate) fn elsewhere_machine(&self) -> Option<&str> {
        self.elsewhere.as_ref().map(|there| there.machine.as_str())
    }

    /// Whether any of its jobs still is on another machine.
    pub(crate) fn waits_elsewhere(&self) -> bool {
        let mut jobs = self.jobs.iter();
        jobs.any(|job| job.wire.machine.is_some() && !job.over())
    }

    /// The machine and files of what `worker` has elsewhere, among the jobs here.
    pub(crate) fn held_away(&self, worker: &str) -> Option<Elsewhere> {
        let theirs = self.jobs.iter().filter(|job| {
            !job.over() && self.away.get(&job.wire.id).is_some_and(|one| one == worker)
        });
        let mut found: Option<Elsewhere> = None;
        let mut unknown = false;
        for job in theirs {
            let Some(machine) = &job.wire.machine else {
                continue;
            };
            let files = self.files_below.get(&job.wire.id);
            unknown |= files.is_none_or(Vec::is_empty);
            let held = found.get_or_insert_with(|| Elsewhere {
                machine: machine.clone(),
                files: Vec::new(),
            });
            held.files.extend(files.into_iter().flatten().cloned());
        }
        if unknown && let Some(held) = &mut found {
            held.files.clear();
        }
        found
    }

    /// What a worker has on another machine now.
    pub(crate) fn set_elsewhere(&mut self, elsewhere: Option<Elsewhere>) -> bool {
        if self.elsewhere == elsewhere {
            return false;
        }
        self.elsewhere = elsewhere;
        self.changed();
        true
    }

    /// Gives a worker a worktree of its own, made before its program first starts.
    pub(crate) fn set_worktree(&mut self, tree: Worktree) {
        self.tree = Some(tree);
    }

    #[must_use]
    pub(crate) fn worktree(&self) -> Option<&Worktree> {
        self.tree.as_ref()
    }

    /// Whether another program may be started for it now.
    pub(crate) fn allow_spawn(&mut self, allowed: bool) {
        self.may_spawn = allowed;
    }

    /// Its repositories.
    #[must_use]
    pub fn apps(&self) -> &[App] {
        self.apps.as_deref().unwrap_or_default()
    }

    /// The account it was given.
    #[must_use]
    pub fn account(&self) -> Option<&Chosen> {
        self.account.as_ref()
    }

    /// The jobs given below that are not over: conductor and job.
    pub fn open_below(&self) -> impl Iterator<Item = (String, String)> {
        let open = self
            .jobs
            .iter()
            .filter(|j| j.wire.to.is_some() && !j.over());
        open.map(|job| (self.id.clone(), job.wire.id.clone()))
    }

    /// The plan the app presses by itself: with the question off any, else one made for work from
    /// above that only hands work further down.
    #[must_use]
    pub fn plan_to_press(&self) -> Option<Plan> {
        let plan = self.consent.pending()?;
        if !self.consent.asks() {
            return Some(plan.clone());
        }
        self.doing.as_ref()?;
        let all_below = plan.parts.iter().all(|part| !part.to.is_empty());
        all_below.then(|| plan.clone())
    }

    /// The system prompt of its program, and the tools it does not get.
    #[must_use]
    pub fn brief(&self) -> (String, Option<&'static str>) {
        let (mut words, denied) = self.brief_of_role();
        if !self.is_worker() && !self.consent.asks() {
            words += prompt::BY_ITSELF;
        }
        (words, denied)
    }

    fn brief_of_role(&self) -> (String, Option<&'static str>) {
        match self.role {
            Some(Role::Lead) => (prompt::HEAD.to_owned(), Some(HEAD_DENIED)),
            Some(Role::Worker) => {
                let who = format!("Your name in the app: {}.\n", self.name);
                let denied = self.is_checker().then_some(CHECKER_DENIED);
                (format!("{}{who}", prompt::WORKER), denied)
            }
            None if self.parent.is_some() => (
                format!("{}{}", prompt::CONDUCTOR, prompt::WITH_WORKERS),
                Some(PROJECT_DENIED),
            ),
            None => (prompt::CONDUCTOR.to_owned(), None),
        }
    }

    /// A check is made with fresh eyes: nothing of an earlier one, and no way to change code.
    pub(crate) fn is_checker(&self) -> bool {
        self.is_worker() && names_checker(&self.name)
    }

    /// What the user forbids here, as typed.
    #[must_use]
    pub fn rules(&self) -> Option<&str> {
        self.rules.as_deref()
    }

    /// Keeps the user's words; a program at rest leaves, so that its next start has them.
    /// `above` is what those over this one forbid.
    pub fn set_rules(&mut self, text: &str, above: Option<&str>) -> Vec<Effect> {
        let text = text.trim();
        self.rules = (!text.is_empty()).then(|| text.to_owned());
        self.changed();
        let held: Vec<&str> = above.into_iter().chain(self.rules.as_deref()).collect();
        self.renew(&held.join("\n"))
    }

    /// Its program's instructions changed: it leaves now if at rest, else before its next turn.
    /// `rules` is all that is forbidden it now.
    pub(crate) fn renew(&mut self, rules: &str) -> Vec<Effect> {
        if let Some(process) = &mut self.process {
            process.stale = true;
            process.untold = Some(rules.to_owned());
        }
        self.restart_at_rest()
    }

    /// The next message to a program that stays for now takes the new words with it.
    fn with_new_rules(&mut self, line: String) -> String {
        let held = self.process.as_mut().filter(|p| !p.closing);
        let Some(rules) = held.and_then(|p| p.untold.take()) else {
            return line;
        };
        let rules = if rules.is_empty() {
            "(không còn)"
        } else {
            &rules
        };
        let Ok(mut message) = serde_json::from_str::<Value>(&line) else {
            return line;
        };
        if let Some(said) = message["message"]["content"].as_str() {
            let said = format!("Người dùng vừa đổi điều cấm, nay là:\n{rules}\n\n{said}");
            message["message"]["content"] = said.into();
        }
        message.to_string()
    }

    /// What waited for a notes turn that is over goes to the program there is.
    fn send_held(&mut self) -> Vec<Effect> {
        if self.noting.asked {
            return Vec::new();
        }
        let held = std::mem::take(&mut self.queued);
        held.into_iter()
            .flat_map(|line| self.deliver(line))
            .collect()
    }

    /// The user corrects how it works: it writes that down as a habit, which waits for their yes.
    ///
    /// # Errors
    /// As for [`Conductor::send`].
    pub fn ask_habit(&mut self, words: &str, now: i64) -> Result<Vec<Effect>, &'static str> {
        let words = words.trim();
        if words.is_empty() {
            return Err(EMPTY_MESSAGE);
        }
        if self.queued.len() >= MAX_QUEUED {
            return Err(TOO_MANY);
        }
        Ok(self.tell(&habit::ask(words), &format!("Sửa nếp: {words}"), now))
    }

    /// The habit goes: kept in the project, or not wanted.
    pub fn drop_habit(&mut self) {
        if self.habit.take().is_some() {
            self.changed();
        }
    }

    /// Ends a program that has nothing running; the session goes on at its next start.
    pub(crate) fn restart_at_rest(&mut self) -> Vec<Effect> {
        let commands = self
            .process
            .as_ref()
            .is_some_and(|p| !p.commands.is_empty());
        if commands {
            return Vec::new();
        }
        self.off_duty()
    }

    /// Ends its program between two pieces of work, with the commands it left running.
    pub(crate) fn off_duty(&mut self) -> Vec<Effect> {
        if self.is_active() {
            return Vec::new();
        }
        let process = self.process.take();
        let kill = process.map(|p| Effect::Kill {
            generation: p.generation,
        });
        kill.into_iter().collect()
    }

    /// The project's conductor a worker works for.
    #[must_use]
    pub fn project(&self) -> Option<&str> {
        self.parent.as_deref().filter(|_| self.is_worker())
    }

    /// Puts it below the head.
    pub fn set_parent(&mut self, head: &str) {
        if self.parent.as_deref() != Some(head) {
            self.parent = Some(head.to_owned());
            self.changed();
        }
    }

    /// Goes on with a session that was started elsewhere, from the next message on.
    pub fn adopt(&mut self, session: &str) {
        self.session = Some(session.to_owned());
        self.taken = true;
    }

    /// Nothing was ever said to it.
    pub(crate) fn is_blank(&self) -> bool {
        let said = !self.chat.is_empty() || !self.queued.is_empty() || !self.jobs.is_empty();
        let claude = self.engine.is_none_or(|engine| engine == Engine::Claude);
        self.session.is_none() && claude && !said && !self.is_active()
    }

    /// Goes on with a session whose program elsewhere the app has ended, showing what was `said`.
    ///
    /// # Errors
    /// It has a talk of its own by now.
    pub(crate) fn move_in(
        &mut self,
        moved: crate::service::Moved,
    ) -> Result<Vec<Effect>, &'static str> {
        if !self.is_blank() {
            return Err(BUSY);
        }
        let mut effects = self.fresh()?;
        // First: another account forgets the session.
        effects.extend(self.choose_account(moved.account)?);
        self.session = Some(moved.session);
        for (at, body) in moved.said {
            self.say(body, at);
        }
        Ok(effects)
    }

    /// The session of another program that the next message would start on.
    #[must_use]
    pub fn session_to_check(&self) -> Option<&str> {
        let first = self.taken && self.process.is_none();
        self.session.as_deref().filter(|_| first)
    }

    /// A conductor as it was saved; what ran then reads as stopped.
    #[must_use]
    pub fn restore(saved: Saved) -> Self {
        let history = history::restored(saved.history);
        let plan = saved.plan;
        let waits = |id: &str| {
            let parts = plan.iter().flat_map(|plan| &plan.parts);
            parts.into_iter().any(|part| part.job_id == id)
        };
        let (mut queued, consent) = saved.waiting.unwrap_or_default().restore(plan.clone());
        let pressed = !queued.is_empty();
        let jobs = saved.jobs.into_iter().map(|mut job| {
            // What runs on another machine goes on without this app, and a part of the plan that
            // waits for the press still waits.
            if job.machine.is_none()
                && job.to.is_none()
                && !waits(&job.id)
                && !(pressed && job.state == JobState::Wait)
                && matches!(job.state, JobState::Wait | JobState::Run | JobState::Ask)
            {
                job.state = JobState::Stopped;
            }
            job.ask = None;
            let task = history.iter().rfind(|child| child.job == job.id);
            let task = task.and_then(|child| child.task.clone());
            let mut entry = Entry::new(job);
            entry.task = task;
            entry
        });
        let jobs: Vec<Entry> = jobs.collect();
        // Cut off in its work: it goes on by itself, unless what it waits for wakes it.
        let lost = saved.doing.is_some() && queued.is_empty() && saved.session.is_none();
        let idle = saved.session.is_some() && saved.news.is_empty() && jobs.iter().all(Entry::over);
        if idle && let Some(work) = &saved.doing {
            work.go_on(&mut queued);
        }
        Self {
            id: saved.id,
            name: saved.name,
            folder: saved.folder,
            look: saved.look,
            session: saved.session,
            next: saved.next,
            jobs,
            chat: saved.chat.into(),
            talk: saved.talk,
            habit: saved.habit,
            pages: saved.pages,
            given: saved.given,
            asks: VecDeque::new(),
            owners: HashMap::new(),
            own_edits: HashSet::new(),
            traced: traced::Traced::default(),
            steps: VecDeque::new(),
            ended: Vec::new(),
            follows: Vec::new(),
            error: lost.then(|| INTERRUPTED.to_owned()),
            signed_out: false,
            process: None,
            generation: 0,
            queued,
            version: 1,
            saved_version: 1,
            repository: None,
            isolated: HashSet::new(),
            engine: saved.engine,
            account: saved.account,
            taken: saved.taken,
            history,
            model: saved.model,
            mode: saved.mode,
            consent,
            places: places::Places::default(),
            news: news::News::kept(saved.news),
            may_spawn: true,
            yields: false,
            context: None,
            old: saved.old,
            noting: memory::Noting::default(),
            tools: saved.tools,
            role: match (saved.lead, &saved.below) {
                (true, _) => Some(Role::Lead),
                (false, Some(_)) => Some(Role::Worker),
                (false, None) => None,
            },
            inbox: saved.inbox,
            files_below: saved.files_below,
            terms: saved.terms,
            known: saved.known,
            held: saved.held,
            send_back: None,
            twice: Vec::new(),
            instead: Vec::new(),
            said_twice: HashMap::new(),
            doubles: saved.doubles,
            stood_in: saved.stood_in,
            sent_back: 0,
            watch: watch::Watch::default(),
            rested_at: None,
            screen: false,
            rules: saved.rules,
            tree: saved.tree,
            doing: saved.doing,
            away: saved.away,
            elsewhere: saved.elsewhere,
            apps: saved.apps,
            parent: saved.below,
        }
    }

    /// What to save.
    #[must_use]
    pub fn saved(&self) -> Saved {
        Saved {
            id: self.id.clone(),
            name: self.name.clone(),
            folder: self.folder.clone(),
            look: self.look,
            session: self.session.clone(),
            next: self.next,
            jobs: self.jobs.iter().map(|job| job.wire.clone()).collect(),
            chat: self.chat.iter().cloned().collect(),
            engine: self.engine,
            account: self.account.clone(),
            taken: self.taken,
            history: self.history.clone(),
            model: self.model.clone(),
            talk: self.talk.clone(),
            mode: self.mode.clone(),
            plan: self.consent.pending().cloned(),
            habit: self.habit.clone(),
            pages: self.pages.clone(),
            given: self.given.clone(),
            news: self.news.waiting.clone(),
            tools: self.tools.clone(),
            lead: self.is_lead(),
            apps: self.apps.clone(),
            below: self.parent.clone().filter(|_| self.is_worker()),
            inbox: self.inbox.clone(),
            files_below: self.files_below.clone(),
            terms: self.terms.clone(),
            known: self.known.clone(),
            doubles: self.doubles.clone(),
            stood_in: self.stood_in.clone(),
            held: self.waiting_questions(),
            tree: self.tree.clone(),
            rules: self.rules.clone(),
            doing: self.doing.clone(),
            away: self.away.clone(),
            elsewhere: self.elsewhere.clone(),
            waiting: self.consent.keeping(&self.undelivered()),
            old: self.old.clone(),
        }
    }

    /// The program that conducts.
    #[must_use]
    pub fn engine(&self) -> Engine {
        self.engine.unwrap_or(Engine::Claude)
    }

    /// Set once, before the first message.
    pub fn set_engine(&mut self, engine: Engine) {
        self.engine = (engine != Engine::Claude).then_some(engine);
        self.changed();
    }

    /// The model the program is started with.
    #[must_use]
    pub fn model(&self) -> Option<&str> {
        let model = self.model.as_deref();
        // Only the usual one is raised: what the user chose stays.
        let deep = self.doing.iter().any(assign::Work::is_deep);
        if deep && !self.is_checker() && model == Some(WORKER_MODEL) {
            return Some(DEEP_MODEL);
        }
        model
    }

    /// Set when the conductor is made, before its first process.
    /// Where the children run: "home", "cloud" or a machine's name.
    pub fn set_mode(&mut self, mode: Option<String>) {
        self.mode = mode;
        self.changed();
    }

    /// The model the program is started with.
    pub fn set_model(&mut self, model: Option<String>) {
        self.model = model;
        self.changed();
    }

    /// The config folder of the chosen account.
    #[must_use]
    pub fn account_dir(&self) -> Option<&str> {
        self.account.as_ref().map(|account| account.dir.as_str())
    }

    /// The conversation its next program continues.
    pub(crate) fn session(&self) -> Option<&str> {
        self.session.as_deref()
    }

    /// The account for the messages from now on. A conversation lives in its account's folder,
    /// so another account starts a new one.
    ///
    /// # Errors
    /// The conductor works, or a command it started still runs: a change would kill it.
    pub fn choose_account(&mut self, account: Option<Chosen>) -> Result<Vec<Effect>, &'static str> {
        let commands = self
            .process
            .as_ref()
            .is_some_and(|p| !p.commands.is_empty());
        if self.is_active() || commands {
            return Err(BUSY);
        }
        if self.account == account {
            return Ok(Vec::new());
        }
        self.account = account;
        self.session = None;
        // The plan was made in the conversation that is left behind.
        self.news.clear();
        self.drop_waiting_plan();
        self.drop_waiting_here();
        self.error = None;
        self.signed_out = false;
        self.changed();
        // An idle process still runs with the old one.
        let process = self.process.take();
        Ok(process
            .map(|p| Effect::Kill {
                generation: p.generation,
            })
            .into_iter()
            .collect())
    }

    /// The tool servers of its program from now on.
    #[must_use]
    pub fn tools(&self) -> Option<&[String]> {
        self.tools.as_deref()
    }

    /// Another tool set for the next program; the conversation stays.
    ///
    /// # Errors
    /// The conductor works, or a command it started still runs: a change would kill it.
    pub fn choose_tools(
        &mut self,
        tools: Option<Vec<String>>,
    ) -> Result<Vec<Effect>, &'static str> {
        let commands = self
            .process
            .as_ref()
            .is_some_and(|p| !p.commands.is_empty());
        if self.is_active() || commands {
            return Err(BUSY);
        }
        if self.tools == tools {
            return Ok(Vec::new());
        }
        self.tools = tools;
        self.changed();
        // An idle program still runs with the old one.
        let kill = self.process.take().map(|p| Effect::Kill {
            generation: p.generation,
        });
        Ok(kill.into_iter().collect())
    }

    /// The next message opens a new conversation; the name, folder and what was made stay.
    ///
    /// # Errors
    /// The conductor works, or a command it started still runs.
    pub fn fresh(&mut self) -> Result<Vec<Effect>, &'static str> {
        let commands = self
            .process
            .as_ref()
            .is_some_and(|p| !p.commands.is_empty());
        if self.is_active() || commands {
            return Err(BUSY);
        }
        if self.jobs.iter().any(Entry::is_away) {
            return Err(AWAY);
        }
        self.session = None;
        self.taken = false;
        self.error = None;
        self.signed_out = false;
        self.chat.clear();
        self.jobs.clear();
        self.ended.clear();
        self.follows.clear();
        self.forget_consent();
        self.news.clear();
        // Messages of the old talk must not reach a new child of the same name.
        self.talk.clear();
        self.changed();
        let process = self.process.take();
        let kill = process.map(|p| Effect::Kill {
            generation: p.generation,
        });
        Ok(kill.into_iter().collect())
    }

    /// The conductor's id.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Its name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Its project folder.
    #[must_use]
    pub fn folder(&self) -> &str {
        &self.folder
    }

    /// Its index into the page's palette.
    #[must_use]
    pub fn look(&self) -> u32 {
        self.look
    }

    /// Grows with every change a client sees.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Grows with every change worth saving.
    #[must_use]
    pub fn saved_version(&self) -> u64 {
        self.saved_version
    }

    /// Whether a process lives, so time matters.
    #[must_use]
    pub fn has_process(&self) -> bool {
        self.process.is_some()
    }

    /// Whether the job exists.
    #[must_use]
    pub fn has_job(&self, id: &str) -> bool {
        self.jobs.iter().any(|job| job.wire.id == id)
    }

    /// Gives it another name.
    pub fn rename(&mut self, name: &str) {
        name.clone_into(&mut self.name);
        self.changed();
    }

    /// What clients see.
    #[must_use]
    pub fn view(&self) -> Orchestra {
        Orchestra {
            id: self.id.clone(),
            name: self.name.clone(),
            folder: self.folder.clone(),
            look: self.look,
            apps: self.apps.clone().unwrap_or_default(),
            role: self.role,
            parent: self.parent.clone(),
            state: self.state(),
            error: self.error.clone(),
            engine: self.engine,
            account: self.account.as_ref().map(|one| Account {
                id: one.name.clone(),
                name: one.name.clone(),
            }),
            machine: self.elsewhere.as_ref().map(|one| one.machine.clone()),
            mode: self.mode.clone(),
            model: self.model.clone(),
            tools: self.tools.clone(),
            rules: self.rules.clone(),
            knows: self.knows(),
            asleep: self.asleep(),
            queued: self.is_worker() && self.process.is_none() && !self.queued.is_empty(),
            screen: self.is_shown(),
            context: self.context,
            ask: self.ask_of(None).or_else(|| self.held.first().cloned()),
            plan: self.consent.pending().cloned(),
            habit: self.habit.clone(),
            jobs: self.jobs.iter().map(|job| self.job_view(job)).collect(),
            chat: self.chat.iter().cloned().collect(),
            steps: self.steps.iter().cloned().collect(),
            talk: self.talk.clone(),
        }
    }

    fn job_view(&self, job: &Entry) -> Job {
        let ask = self.ask_of(Some(&job.wire.id));
        Job {
            ask,
            ..job.wire.clone()
        }
    }

    /// Adds to the open question of a request what the user should know before answering.
    pub(crate) fn note_ask(&mut self, request_id: &str, note: &str) {
        let asked = self.asks.iter_mut().find(|p| p.request_id == request_id);
        let Some(pending) = asked else {
            return;
        };
        let detail = pending.ask.detail.take().unwrap_or_default();
        pending.ask.detail = Some(format!("{detail}\n\n{note}"));
        let job = pending.job.clone();
        self.settle_ask(job.as_deref());
    }

    /// The first open question of a job, or of the conductor itself.
    fn ask_of(&self, job: Option<&str>) -> Option<crate::wire::Ask> {
        let first = self.asks.iter().find(|ask| ask.job.as_deref() == job)?;
        Some(first.ask.clone())
    }

    fn state(&self) -> OrchestraState {
        let busy = self.process.as_ref().is_some_and(|p| p.busy) || !self.queued.is_empty();
        let there = self.process.as_ref().is_some_and(|p| p.asks_there);
        let waits = there || !self.asks.is_empty() || !self.held.is_empty();
        if waits || (self.consent.pending().is_some() && !busy) {
            OrchestraState::Asking
        } else if self.is_active() || self.elsewhere.is_some() {
            OrchestraState::Running
        } else if self.signed_out {
            OrchestraState::SignedOut
        } else if self.error.is_some() {
            OrchestraState::Error
        } else {
            OrchestraState::Idle
        }
    }

    /// Whether the program here has something to do: parts elsewhere go on without it.
    fn keeps_process(&self) -> bool {
        let here = |job: &Entry| {
            job.wire.machine.is_none() && job.wire.to.is_none() && job.wire.state.is_active()
        };
        self.process.as_ref().is_some_and(|p| p.busy)
            || !self.queued.is_empty()
            || !self.asks.is_empty()
            || self.jobs.iter().any(here)
    }

    fn asleep(&self) -> bool {
        let quiet = self.error.is_none() && !self.signed_out && !self.keeps_process();
        self.process.is_none() && self.session.is_some() && quiet
    }

    fn is_active(&self) -> bool {
        self.process.as_ref().is_some_and(|p| p.busy)
            || !self.queued.is_empty()
            || !self.asks.is_empty()
            || self.jobs.iter().any(|job| job.wire.state.is_active())
    }

    /// The lines of a job's log after `after` (0: from the start), and whether they replace what the
    /// reader has. `None` when there is no such job.
    #[must_use]
    pub fn log_since(&self, job: &str, after: u64) -> Option<(bool, Vec<LogLine>)> {
        let job = self.jobs.iter().find(|entry| entry.wire.id == job)?;
        Some(job.log_since(after))
    }

    fn touch(&mut self) {
        self.version += 1;
    }

    fn changed(&mut self) {
        self.settle_doubles();
        self.touch();
        self.saved_version += 1;
    }

    fn new_id(&mut self, kind: char) -> String {
        let id = format!("{kind}{}", self.next);
        self.next += 1;
        id
    }

    fn say(&mut self, body: ChatBody, now: i64) {
        let id = self.new_id('c');
        self.chat.push_back(ChatItem { id, at: now, body });
        if self.chat.len() > MAX_CHAT {
            self.chat.pop_front();
        }
        self.changed();
    }

    // ---- commands ----

    /// The user says `text`, maybe about a job.
    ///
    /// # Errors
    /// Why the message was not taken, for the user.
    pub fn send(
        &mut self,
        text: &str,
        job: Option<&str>,
        now: i64,
    ) -> Result<Vec<Effect>, &'static str> {
        let text = text.trim();
        if text.is_empty() {
            return Err(EMPTY_MESSAGE);
        }
        if self.queued.len() >= MAX_QUEUED {
            return Err(TOO_MANY);
        }
        let mut words = text.to_owned();
        if let Some(id) = job {
            let entry = self.jobs.iter_mut().find(|entry| entry.wire.id == id);
            let entry = entry.ok_or(NO_JOB)?;
            entry.log(LogKind::User, text, now);
            words = format!("(Về việc \"{}\") {text}", entry.wire.title);
        }
        Ok(self.tell(&words, text, now))
    }

    /// Gives the program `words`; the conversation shows them as `shown`.
    fn tell(&mut self, words: &str, shown: &str, now: i64) -> Vec<Effect> {
        let mut effects = Vec::new();
        if !self.is_active() {
            if self.cold(now) {
                effects = self.tidy_if_big(now);
            }
            self.start_turn();
        }
        self.error = None;
        self.signed_out = false;
        // News a program left without goes out with the next word of the user.
        if self.process.is_none() {
            self.news.again();
        }
        effects.extend(self.tell_news());
        let text = clip(shown, MAX_CHAT_BYTES);
        self.say(ChatBody::User { text }, now);
        let line = json!({ "type": "user", "message": { "role": "user", "content": words } });
        effects.extend(self.deliver(line.to_string()));
        effects
    }

    /// Finished jobs belong to the turn before; planned ones may still come.
    fn start_turn(&mut self) {
        self.keep_jobs(|job| {
            let elsewhere = job.wire.machine.is_some() || job.wire.to.is_some();
            job.wire.state == JobState::Wait || (elsewhere && job.wire.state.is_active())
        });
        self.ended.clear();
        self.follows.clear();
    }

    /// Drops the other jobs, and the edges to them.
    fn keep_jobs(&mut self, keep: impl Fn(&Entry) -> bool) {
        self.jobs.retain(keep);
        let left: Vec<String> = self.jobs.iter().map(|job| job.wire.id.clone()).collect();
        for job in &mut self.jobs {
            job.wire.after.retain(|id| left.contains(id));
        }
    }

    fn deliver(&mut self, line: String) -> Vec<Effect> {
        // Told something new mid-work: the program with the old words leaves first.
        let quiet = !self.keeps_process();
        let kill = self
            .process
            .take_if(|p| p.stale && quiet && p.commands.is_empty());
        if let Some(process) = kill {
            let generation = process.generation;
            self.queued.push(line);
            let mut effects = vec![Effect::Kill { generation }];
            effects.extend(self.spawn());
            return effects;
        }
        if self.noting.asked {
            self.queued.push(line);
            return Vec::new();
        }
        let line = self.with_new_rules(line);
        match &mut self.process {
            Some(process) if !process.closing => {
                process.busy = true;
                process.unconfirmed.push(line.clone());
                vec![Effect::Write {
                    generation: process.generation,
                    line,
                }]
            }
            // Stdin is closed already: the next process gets it.
            Some(_) => {
                self.queued.push(line);
                Vec::new()
            }
            None => {
                self.queued.push(line);
                if self.may_start() {
                    self.spawn()
                } else {
                    self.touch();
                    Vec::new()
                }
            }
        }
    }

    /// Starts a process for the queued messages.
    fn spawn(&mut self) -> Vec<Effect> {
        self.generation += 1;
        let generation = self.generation;
        let lines = self.lines_to_start();
        let resume = self.session.clone();
        let mut effects = vec![if self.screen {
            Effect::Screen { generation, resume }
        } else {
            Effect::Spawn { generation, resume }
        }];
        effects.extend(lines.iter().map(|line| Effect::Write {
            generation,
            line: line.clone(),
        }));
        self.process = Some(Process {
            stale: false,
            untold: None,
            generation,
            // A screen may be opened with nothing to say to it.
            busy: !self.screen || !lines.is_empty(),
            since: 0,
            closing: false,
            unconfirmed: lines,
            commands: HashSet::new(),
            spoke: false,
            hollow: None,
            shown: if self.screen {
                screen::Shown::Opening
            } else {
                screen::Shown::Hidden
            },
            asks_there: false,
        });
        self.touch();
        effects
    }

    /// The questions that wait, those of this run and of the one before.
    fn waiting_questions(&self) -> Vec<crate::wire::Ask> {
        let live = self.asks.iter().map(|pending| &pending.ask);
        let live = live.filter(|ask| ask.kind == crate::wire::AskKind::Question);
        self.held.iter().chain(live).cloned().collect()
    }

    /// Keeps the open questions and what the program has not heard yet, before the app closes and
    /// their program goes.
    pub fn hold_questions(&mut self) {
        self.queued = self.undelivered();
        if let Some(process) = &mut self.process {
            process.unconfirmed.clear();
        }
        self.held = self.waiting_questions();
        self.asks.clear();
    }

    /// An answer to a question of an earlier run: its program is gone, so it goes as a message.
    /// It leaves the list first, so it is never sent twice.
    fn answer_held(
        &mut self,
        at: usize,
        values: &[String],
        now: i64,
    ) -> Result<Vec<Effect>, &'static str> {
        let asked = &self.held[at];
        if !question::answers(asked, values) {
            return Err(BAD_ANSWER);
        }
        let asked = self.held.remove(at);
        self.changed();
        let decided = format!("{} → {}", asked.text, values.join(", "));
        let words = format!(
            "(App) Trả lời câu đã hỏi trước khi app đóng — «{}»: {}",
            asked.text,
            values.join(", ")
        );
        let mut effects = self.send(&words, None, now)?;
        effects.push(Effect::Decided {
            points: vec![decided],
        });
        Ok(effects)
    }

    /// The same as [`Self::answer_at`], without a clock.
    ///
    /// # Errors
    /// As there.
    pub fn answer(&mut self, ask: &str, values: &[String]) -> Result<Vec<Effect>, &'static str> {
        self.answer_at(ask, values, self.rested_at.unwrap_or_default())
    }

    /// The user answers a question.
    ///
    /// # Errors
    /// The question is gone (answered, or withdrawn) or the values are not among its choices.
    pub fn answer_at(
        &mut self,
        ask: &str,
        values: &[String],
        now: i64,
    ) -> Result<Vec<Effect>, &'static str> {
        if let Some(at) = self.held.iter().position(|held| held.id == ask) {
            return self.answer_held(at, values, now);
        }
        let at = self.asks.iter().position(|pending| pending.ask.id == ask);
        let at = at.ok_or(ANSWERED)?;
        if !self.asks[at].accepts(values) {
            return Err(BAD_ANSWER);
        }
        let next_id = self.new_id('a');
        let Some(pending) = self.asks.remove(at) else {
            return Err(ANSWERED);
        };
        if pending.ask.kind == crate::wire::AskKind::Permission && values[0] == question::ALLOW {
            self.watch.go_on();
        }
        let job = pending.job.clone();
        let there = pending.request_id == screen::ON_SCREEN;
        let effects = match pending.answer(values, next_id) {
            Answered::Reply(line, decided) => {
                let mut effects = self.write(if there {
                    screen::answered(&decided)
                } else {
                    line
                });
                if !decided.is_empty() {
                    effects.push(Effect::Decided { points: decided });
                }
                effects
            }
            Answered::Next(pending) => {
                let pending = *pending;
                self.asks.insert(at, pending);
                Vec::new()
            }
        };
        self.settle_ask(job.as_deref());
        Ok(effects)
    }

    /// The job's state after one of its questions came or went.
    fn settle_ask(&mut self, job: Option<&str>) {
        let asking = job.is_some() && self.asks.iter().any(|ask| ask.job.as_deref() == job);
        for entry in &mut self.jobs {
            if Some(entry.wire.id.as_str()) == job && entry.wire.state.is_active() {
                entry.wire.state = if asking { JobState::Ask } else { JobState::Run };
            }
        }
        self.touch();
    }

    fn write(&self, line: String) -> Vec<Effect> {
        let open = self.process.as_ref().filter(|process| !process.closing);
        open.map(|process| Effect::Write {
            generation: process.generation,
            line,
        })
        .into_iter()
        .collect()
    }

    /// The user stops everything.
    pub fn stop(&mut self, now: i64) -> Vec<Effect> {
        // What the user stopped needs a new press.
        self.forget_consent();
        self.held.clear();
        self.work_stopped();
        self.news.clear();
        self.queued.clear();
        // What waits for a machine elsewhere must not start after this.
        for job in &mut self.jobs {
            let waits = job.wire.machine.is_some() && job.wire.state == JobState::Wait;
            // What was given below is taken back by the service.
            if waits || (job.wire.to.is_some() && !job.over()) {
                job.end(JobState::Stopped, now);
            }
        }
        self.halt(now)
    }

    /// Ends what runs on this computer, as closing the app does; parts waiting for another
    /// machine and the user's press stay.
    pub fn halt(&mut self, now: i64) -> Vec<Effect> {
        self.screen = false;
        if self.process.as_ref().is_some_and(|p| p.busy) {
            self.work_broken();
        }
        self.end_all(JobState::Stopped, now);
        let Some(process) = self.process.take() else {
            self.changed();
            return Vec::new();
        };
        self.changed();
        vec![Effect::Kill {
            generation: process.generation,
        }]
    }

    /// Nothing runs any more: active jobs end as `state`, planned ones stop, questions close.
    fn end_all(&mut self, state: JobState, now: i64) {
        self.asks.clear();
        self.owners.clear();
        self.own_edits.clear();
        self.trace_cut_off(now);
        self.places.release();
        let planned = self.consent.pending().is_some();
        for at in 0..self.jobs.len() {
            let job = &mut self.jobs[at];
            match job.wire.state {
                // Another machine has it, or the user has not answered the plan yet.
                _ if job.wire.machine.is_some() || job.wire.to.is_some() => continue,
                JobState::Wait if planned => continue,
                JobState::Wait if self.places.held.contains(&job.wire.title) => continue,
                JobState::Run | JobState::Ask => job.end(state, now),
                // What was asked or pressed still waits for the next process.
                JobState::Wait if !self.queued.is_empty() => continue,
                JobState::Wait => job.end(JobState::Stopped, now),
                _ => continue,
            }
            self.record(at);
        }
    }

    // ---- time and process ----

    /// Time passes: closes a process idle for `idle_ms`, and stops one that does not leave.
    pub fn tick(&mut self, now: i64, idle_ms: i64) -> Vec<Effect> {
        self.believe_heard(now);
        let empty = |p: &Process| p.hollow.is_some_and(|at| now - at >= HOLLOW_MS);
        if self.process.as_ref().is_some_and(empty) {
            let effects = self.on_result(&json!({ "type": "result", "result": "" }), now);
            if !effects.is_empty() {
                return effects;
            }
        }
        // Written into a turn under way, it is read only in the next one.
        if self.news.due(now) && !self.mid_turn() {
            return self.tell_news();
        }
        let active = self.keeps_process();
        let idle_ms = self.patience(idle_ms);
        let Some(process) = &mut self.process else {
            return Vec::new();
        };
        let generation = process.generation;
        if process.closing {
            if now - process.since < CLOSE_GRACE_MS {
                return Vec::new();
            }
            let mut effects = vec![Effect::Kill { generation }];
            effects.extend(self.exited(generation, "", now));
            return effects;
        }
        let opening = process.shown == screen::Shown::Opening;
        if active || opening || !process.commands.is_empty() {
            return Vec::new();
        }
        let rests = now - process.since >= idle_ms;
        let swapped = self.swap_hidden();
        if !swapped.is_empty() || !rests {
            return swapped;
        }
        // Nobody typed there for long: the next press opens it again.
        self.screen = false;
        self.close(now)
    }

    /// Not every program says that it took a message in. One that has rested since its turn has it,
    /// else it would be at work with it; told again by the next app it would be done twice. What is
    /// for a screen waits there for the prompt, and is followed one by one.
    fn believe_heard(&mut self, now: i64) {
        let Some(process) = &mut self.process else {
            return;
        };
        let rests = !process.busy && now - process.since >= HEARD_MS;
        if rests && process.shown == screen::Shown::Hidden && !process.unconfirmed.is_empty() {
            process.unconfirmed.clear();
            self.news.heard();
            self.changed();
        }
    }

    fn close(&mut self, now: i64) -> Vec<Effect> {
        let Some(process) = self.process.as_mut().filter(|process| !process.closing) else {
            return Vec::new();
        };
        process.closing = true;
        process.since = now;
        vec![Effect::CloseStdin {
            generation: process.generation,
        }]
    }

    /// The process is gone (or never started); `detail` is its last word on stderr.
    pub fn exited(&mut self, generation: u64, detail: &str, now: i64) -> Vec<Effect> {
        let Some(process) = self.process.take_if(|p| p.generation == generation) else {
            return Vec::new();
        };
        let here = |job: &Entry| {
            job.wire.machine.is_none() && job.wire.to.is_none() && job.wire.state.is_active()
        };
        let jobs_ran = self.jobs.iter().any(here);
        let unanswered = process.busy || !process.unconfirmed.is_empty();
        let unseen = process.shown == screen::Shown::Opening;
        let interrupted =
            ((unanswered || unseen) && !process.closing) || jobs_ran || !self.asks.is_empty();
        if process.shown != screen::Shown::Hidden && !process.closing {
            // Left by the user, or broken: it does not come back on its own.
            self.screen = false;
        }
        let detail = detail.trim();
        let gap = if detail.is_empty() { "" } else { ": " };
        let why = format!("{ENDED_EARLY}{gap}{detail}");
        for job in self.jobs.iter_mut().filter(|j| here(j)) {
            job.blame(Some(&why));
        }
        self.end_all(JobState::Failed, now);
        self.news.unheard(now);
        self.changed();
        // omp refuses to start on a session it has no file for.
        if self.engine() == Engine::Omp
            && detail.contains("Session \"")
            && detail.contains("not found")
        {
            self.session = None;
        }
        if interrupted {
            self.fail(&why, now);
        }
        if self.queued.is_empty() && !self.lacks_screen() {
            return Vec::new();
        }
        // One that waited longer may have the place it leaves.
        if !self.queued.is_empty() && self.yields {
            return Vec::new();
        }
        self.spawn()
    }

    fn fail(&mut self, reason: &str, now: i64) {
        let text = clip(reason, MAX_ERROR_BYTES);
        self.error = Some(text.clone());
        self.say(ChatBody::Error { text }, now);
    }

    // ---- the stream ----

    /// One line of the process's stdout.
    pub fn line(&mut self, generation: u64, raw: &[u8], now: i64) -> Vec<Effect> {
        if self.process.as_ref().map(|p| p.generation) != Some(generation) {
            return Vec::new();
        }
        self.watch.alive(now);
        let Ok(event) = serde_json::from_slice::<Value>(raw) else {
            return Vec::new();
        };
        if matches!(
            event["type"].as_str(),
            Some("assistant" | "control_request")
        ) && let Some(process) = &mut self.process
        {
            process.spoke = true;
        }
        match event["type"].as_str() {
            Some("system") => self.on_system(&event, now),
            Some("assistant") => self.on_assistant(&event, now),
            Some("user") => self.on_user(&event, now),
            Some("control_request") => return self.on_request(&event),
            Some("control_cancel_request") => {
                if let Some(id) = event["request_id"].as_str() {
                    self.withdraw(|ask| ask.request_id == id);
                }
            }
            Some("control_response") => self.on_response(&event, now),
            Some("result") => {
                let mut effects = self.on_result(&event, now);
                effects.extend(self.swap_hidden());
                return effects;
            }
            Some("screen") => self.on_screen(&event, now),
            _ => {}
        }
        Vec::new()
    }

    fn on_system(&mut self, event: &Value, now: i64) {
        match event["subtype"].as_str() {
            Some("init") => self.on_init(event),
            // Background commands are tasks too; only subagents are jobs.
            Some("task_started") if event["subagent_type"].is_string() => {
                self.on_started(event, now);
            }
            Some("task_started") if event["is_backgrounded"] == true => {
                if let (Some(process), Some(id)) = (&mut self.process, event["task_id"].as_str())
                    && process.commands.len() < MAX_COMMANDS
                {
                    process.commands.insert(id.to_owned());
                }
            }
            Some("task_notification") => {
                self.end_command(event["task_id"].as_str(), now);
                let Some(at) =
                    self.job_named(event["task_id"].as_str(), event["tool_use_id"].as_str())
                else {
                    return;
                };
                let state = match event["status"].as_str() {
                    Some("completed") => JobState::Done,
                    Some("killed" | "stopped") => JobState::Stopped,
                    _ => JobState::Failed,
                };
                if state == JobState::Failed {
                    self.jobs[at].blame(event["summary"].as_str());
                }
                self.end_job(at, state, now);
                // A turn follows in which it reads what came back: until then its work is not over.
                if let (Some(process), Some(_)) = (&mut self.process, &self.doing)
                    && !process.busy
                {
                    process.busy = true;
                    process.hollow = Some(now);
                }
            }
            _ => {}
        }
    }

    fn end_command(&mut self, task: Option<&str>, now: i64) {
        if let (Some(process), Some(id)) = (&mut self.process, task)
            && process.commands.remove(id)
        {
            process.since = now;
        }
    }

    /// The program has the first `count` messages written to it, or all when it does not count. A
    /// screen starts a turn also for what the user types there: it tells of each message itself.
    fn confirm(&mut self, count: Option<u64>) {
        let Some(process) = &mut self.process else {
            return;
        };
        let Some(count) = count else {
            if process.shown == screen::Shown::Hidden {
                process.unconfirmed.clear();
                self.news.heard();
                self.changed();
            }
            return;
        };
        let most = process.unconfirmed.len();
        let count = usize::try_from(count).map_or(most, |count| count.min(most));
        for line in process.unconfirmed.drain(..count) {
            self.news.heard_in(&line);
        }
        if count > 0 {
            self.changed();
        }
    }

    fn on_init(&mut self, event: &Value) {
        if let Some(process) = &mut self.process {
            process.busy = true;
            // The turn that was waited for.
            process.spoke |= process.hollow.take().is_some();
        }
        self.confirm(event["heard"].as_u64());
        if std::mem::take(&mut self.taken) {
            self.changed();
        }
        let session = event["session_id"].as_str();
        if session.is_some() && session != self.session.as_deref() {
            self.session = session.map(str::to_owned);
            self.changed();
        }
        self.touch();
    }

    fn job_named(&self, task: Option<&str>, tool_use: Option<&str>) -> Option<usize> {
        self.jobs.iter().position(|job| {
            (task.is_some() && job.task.as_deref() == task)
                || (tool_use.is_some() && job.tool_use.as_deref() == tool_use)
        })
    }

    fn on_started(&mut self, event: &Value, now: i64) {
        let title = job::title_of(event["description"].as_str().unwrap_or(""));
        let title = if title.is_empty() { NAMELESS } else { &title };
        let task = event["task_id"].as_str();
        let planned = |job: &Entry| job.wire.state == JobState::Wait && job.wire.title == title;
        if !self.ended.is_empty() {
            self.follows = std::mem::take(&mut self.ended);
        }
        // The same subagent again (Claude sent it more work), a planned job, or a new one.
        let at = self
            .job_named(task, None)
            .or_else(|| self.jobs.iter().position(planned));
        let at = at.unwrap_or_else(|| {
            let id = self.new_id('j');
            let follows = self.follows.clone();
            self.jobs.push(Entry::waiting(id, title, follows));
            self.jobs.len() - 1
        });
        let job = &mut self.jobs[at];
        job.task = task.map(str::to_owned);
        job.tool_use = event["tool_use_id"].as_str().map(str::to_owned);
        job.background = event["is_backgrounded"] != false;
        job.wire.reason = None;
        self.places.started(&job.wire.title);
        if job
            .tool_use
            .as_ref()
            .is_some_and(|id| self.isolated.contains(id))
        {
            let root = self.repository.as_ref().unwrap_or(&self.folder);
            if let Some((folder, branch)) = task.and_then(|task| worktree(root, task)) {
                job.wire.folder = Some(folder);
                job.wire.branch = Some(branch);
            }
        }
        job.start(now);
        let job_id = job.wire.id.clone();
        self.record(at);
        self.drop_old_jobs();
        self.say(ChatBody::Job { job_id }, now);
    }

    /// Keeps at most `MAX_JOBS`: the oldest ended ones go first, then planned ones; never one that runs.
    fn drop_old_jobs(&mut self) {
        while self.jobs.len() > MAX_JOBS {
            let ended =
                |job: &Entry| !job.wire.state.is_active() && job.wire.state != JobState::Wait;
            let at = self.jobs.iter().position(ended);
            let spare = |job: &Entry| !job.wire.state.is_active() && !job.is_away();
            let at = at.or_else(|| self.jobs.iter().position(spare));
            let Some(at) = at else { return };
            let gone = self.jobs.remove(at).wire.id;
            for job in &mut self.jobs {
                job.wire.after.retain(|id| *id != gone);
            }
        }
    }

    fn end_job(&mut self, at: usize, state: JobState, now: i64) {
        let job = &mut self.jobs[at];
        if !job.wire.state.is_active() {
            return;
        }
        job.end(state, now);
        let id = job.wire.id.clone();
        self.record(at);
        self.asks.retain(|ask| ask.job.as_ref() != Some(&id));
        self.ended.push(id);
        // The idle minute counts from the end of the work.
        if let Some(process) = &mut self.process {
            process.since = now;
        }
        self.changed();
    }

    /// The content blocks of a message.
    fn blocks(event: &Value) -> &[Value] {
        event["message"]["content"]
            .as_array()
            .map_or(&[], Vec::as_slice)
    }

    fn on_assistant(&mut self, event: &Value, now: i64) {
        let parent = event["parent_tool_use_id"].as_str();
        if let Some(parent) = parent {
            return self.on_subagent_words(parent, event, now);
        }
        // Claude Code's own error text; the `result` says it again.
        if event["error"].is_string() {
            return;
        }
        if let Some(tokens) = context_of(event).filter(|_| !self.noting.compacts) {
            self.context = Some(tokens);
        }
        if self.works() {
            let check = self.check();
            let full = self.consent.full_rights();
            for block in Self::blocks(event) {
                if block["type"] == "tool_use"
                    && let Some(words) = self.watch.call(block, &check)
                    && !full
                {
                    let text = words.to_owned();
                    self.say(ChatBody::Error { text }, now);
                }
            }
        }
        for block in Self::blocks(event) {
            if let Some(text) = block["text"].as_str().filter(|_| block["type"] == "text") {
                self.hear_notes(text);
                self.on_words(text, now);
            }
            if block["type"] == "tool_use" {
                self.on_own_call(block, now);
            }
            if self.engine() == Engine::Claude
                && !self.is_worker()
                && block["name"].as_str().is_some_and(permission::edits)
                && let Some(id) = block["id"].as_str()
                && self.own_edits.len() < MAX_OWNERS
            {
                self.own_edits.insert(id.to_owned());
            }
            if block["input"]["isolation"] == "worktree"
                && let Some(id) = block["id"].as_str()
                && self.isolated.len() < MAX_OWNERS
            {
                self.isolated.insert(id.to_owned());
            }
        }
    }

    /// A tool it calls itself; a child it starts is a job and has its own line in the talk.
    fn on_own_call(&mut self, block: &Value, now: i64) {
        let name = block["name"].as_str().unwrap_or("?");
        if matches!(name, "Agent" | "Task") {
            return;
        }
        if name == "AskUserQuestion" && self.has_screen() {
            self.ask_from_screen(block);
        }
        let trace = self.trace_call(block, None, now);
        let line = job::tool_line(name, &block["input"]);
        self.step(LogKind::Tool, &line, now, trace);
    }

    /// Keeps one step, its long output cut to the first lines.
    fn step(&mut self, kind: LogKind, text: &str, now: i64, trace: Option<String>) {
        let mut lines = text.trim().lines();
        let kept: Vec<&str> = lines.by_ref().take(STEP_LINES).collect();
        if kept.is_empty() {
            return;
        }
        let mut text = clip(&kept.join("\n"), MAX_STEP_BYTES);
        let more = lines.count();
        if more > 0 {
            text = format!("{text}\n… +{more} dòng");
        }
        let seq = self.next;
        self.next += 1;
        if self.steps.len() == MAX_STEPS {
            self.steps.pop_front();
        }
        self.steps.push_back(LogLine {
            seq,
            at: now,
            kind,
            text,
            trace,
        });
        self.touch();
    }

    fn on_words(&mut self, text: &str, now: i64) {
        let (text, steps) = steps::take(text);
        let text = text.as_str();
        if let (Some(steps), Some(work)) = (steps, &mut self.doing) {
            work.steps = steps;
            self.changed();
        }
        let (shown, planned) = plan::take(text);
        let (shown, habit) = habit::take(&shown);
        let (shown, pages) = lavish::take(&shown);
        let titles: Vec<String> = pages.iter().map(|page| page.title.clone()).collect();
        self.show_pages(pages, now);
        if habit.is_some() {
            self.habit = habit;
            self.changed();
        }
        if !planned.is_empty() {
            self.on_plan(&planned, plan::goal(text));
        } else if plan::has_block(text) && self.sent_back < fields::MAX_SENT_BACK {
            self.sent_back += 1;
            self.send_back = Some(UNREADABLE.to_owned());
        }
        // A turn of nothing but a page has said something too.
        let shown = match shown.trim() {
            "" => titles.join(", "),
            shown => shown.to_owned(),
        };
        if !shown.is_empty() {
            let text = clip(&shown, MAX_CHAT_BYTES);
            self.say(ChatBody::Text { text }, now);
        }
    }

    /// A new plan replaces what is left of the one before.
    fn on_plan(&mut self, planned: &[plan::Entry], goal: String) {
        // One that gives to workers says when each part is done and how that is proven.
        if self.role.is_none()
            && self.parent.is_some()
            && self.sent_back < fields::MAX_SENT_BACK
            && let Some(words) = fields::lacking(planned)
        {
            self.sent_back += 1;
            self.send_back = Some(words);
            return;
        }
        self.sent_back = 0;
        self.keep_jobs(|job| job.wire.state != JobState::Wait || job.resuming || job.is_away());
        let twice = self.planned_twice(planned);
        let instead: Vec<Vec<String>> = planned.iter().map(|p| self.stood_in_for(p)).collect();
        let mut ids: HashMap<String, String> = HashMap::new();
        let mut jobs = Vec::new();
        for entry in planned {
            let id = self.new_id('j');
            let after = entry
                .after
                .iter()
                .filter_map(|a| ids.get(a).cloned())
                .collect();
            let mut job = Entry::waiting(id.clone(), &entry.title, after);
            job.wire.task = (!entry.task.is_empty()).then(|| clip(&entry.task, MAX_TASK));
            self.jobs.push(job);
            jobs.push(id.clone());
            ids.insert(entry.id.clone(), id);
        }
        let named = twice.into_iter();
        let named =
            named.filter_map(|(part, open, title)| Some((ids.get(&part)?.clone(), open, title)));
        // Said to stand in for it: that is no mistake.
        let named: Vec<_> = named
            .filter(|(_, open, _)| !instead.iter().flatten().any(|old| old == open))
            .collect();
        self.keep_twice(named.into_iter());
        self.instead = jobs.iter().cloned().zip(instead).collect();
        self.offer_plan(planned, &jobs, goal);
        self.drop_old_jobs();
        self.changed();
    }

    fn on_subagent_words(&mut self, parent: &str, event: &Value, now: i64) {
        let at = self.job_named(None, Some(parent));
        for block in Self::blocks(event) {
            if let Some(id) = block["id"].as_str()
                && self.owners.len() < MAX_OWNERS
            {
                self.owners.insert(id.to_owned(), parent.to_owned());
            }
            let trace = (block["type"] == "tool_use")
                .then(|| self.trace_call(block, Some((event, at)), now))
                .flatten();
            let Some(at) = at else { continue };
            if let Some(model) = event["message"]["model"].as_str() {
                self.jobs[at]
                    .wire
                    .model
                    .get_or_insert_with(|| clip(model, MAX_MODEL_NAME));
            }
            match block["type"].as_str() {
                Some("text") => {
                    self.jobs[at].log(LogKind::Text, block["text"].as_str().unwrap_or(""), now);
                }
                Some("tool_use") => {
                    let name = block["name"].as_str().unwrap_or("?");
                    let line = job::tool_line(name, &block["input"]);
                    self.jobs[at].log_traced(LogKind::Tool, &line, now, trace);
                }
                _ => {}
            }
        }
        self.touch();
    }

    fn on_user(&mut self, event: &Value, now: i64) {
        let owner = self.job_named(None, event["parent_tool_use_id"].as_str());
        for block in Self::blocks(event) {
            let Some(id) = block["tool_use_id"].as_str() else {
                continue;
            };
            self.owners.remove(id);
            self.own_edits.remove(id);
            let call = self.traced.take(id);
            let own = call.as_ref().is_some_and(|call| call.own);
            let trace = call.map(|call| self.trace_result(call, event, block, now));
            if own {
                let text = job::result_text(&block["content"]);
                self.step(LogKind::Result, &text, now, trace.clone());
            }
            if block["is_error"] == true {
                self.places.failed(id);
            }
            // The tool ran or was refused: nobody waits for an answer.
            self.withdraw(|ask| ask.tool_use == id);
            if owner.is_none() && self.works() {
                let text = job::result_text(&block["content"]);
                let check = self.check();
                if let Some(words) = self.watch.result(block, &text, &check, now)
                    && !self.consent.full_rights()
                {
                    let text = words.to_owned();
                    self.say(ChatBody::Error { text }, now);
                }
            }
            if let Some(at) = owner {
                let text = job::result_text(&block["content"]);
                self.jobs[at].log_traced(LogKind::Result, &text, now, trace);
                self.touch();
            }
            if let Some(at) = self.job_named(None, Some(id))
                && !self.jobs[at].background
            {
                let failed = block["is_error"] == true;
                let state = if failed {
                    self.jobs[at].blame(Some(&job::result_text(&block["content"])));
                    JobState::Failed
                } else {
                    JobState::Done
                };
                self.end_job(at, state, now);
            }
        }
    }

    fn withdraw(&mut self, gone: impl Fn(&Pending) -> bool) {
        let Some(at) = self.asks.iter().position(gone) else {
            return;
        };
        if let Some(ask) = self.asks.remove(at) {
            self.settle_ask(ask.job.as_deref());
        }
    }

    fn on_request(&mut self, event: &Value) -> Vec<Effect> {
        let Some(request_id) = event["request_id"].as_str() else {
            return Vec::new();
        };
        let mut request = event["request"].clone();
        if request["subtype"] != "can_use_tool" {
            return self.write(question::unsupported(request_id));
        }
        if let Some(answer) = self.gate_child(request_id, &mut request) {
            return answer;
        }
        // Only a call seen in the conductor's own message is refused: nothing else says whose it is.
        let own = request["agent_id"].is_null()
            && request["tool_use_id"]
                .as_str()
                .is_some_and(|id| self.own_edits.contains(id));
        if own {
            return self.write(question::deny(request_id, DELEGATE));
        }
        let request = &request;
        if permission::destroys(request) {
            return self.write(question::deny(request_id, DESTROYS));
        }
        // With full rights no count of steps or failures makes it ask for each command.
        let needs_user = if self.consent.full_rights() {
            permission::needs_user_even_so(request)
        } else {
            self.watch.stuck || permission::needs_user(request)
        };
        if !needs_user {
            return self.write(question::allow(request_id, &request["input"]));
        }
        let job = self.asking_job(request);
        let id = self.new_id('a');
        let pending = Pending::new(request_id, request, job.clone(), id);
        let Some(pending) = pending.filter(|_| self.asks.len() < MAX_PENDING) else {
            return self.write(question::deny(
                request_id,
                "This cannot be shown to the user.",
            ));
        };
        // Asked again: the one kept from before is answered by this one.
        self.held.retain(|held| held.text != pending.ask.text);
        self.asks.push_back(pending);
        self.settle_ask(job.as_deref());
        Vec::new()
    }

    /// The job of the subagent that asks: by its agent id, else by the tool use seen before.
    fn asking_job(&self, request: &Value) -> Option<String> {
        let parent = request["tool_use_id"]
            .as_str()
            .and_then(|id| self.owners.get(id));
        let at = self.job_named(request["agent_id"].as_str(), parent.map(String::as_str))?;
        Some(self.jobs[at].wire.id.clone())
    }

    fn on_result(&mut self, event: &Value, now: i64) -> Vec<Effect> {
        let claude = self.engine() == Engine::Claude;
        let Some(process) = &mut self.process else {
            return Vec::new();
        };
        // A session gone on with first takes in what its old commands left, in a turn without a
        // word: what it was given comes in the next one.
        let empty = event["is_error"] != true && event["result"] == "";
        if empty && claude && !process.spoke && process.hollow.is_none() {
            process.hollow = Some(now);
            return Vec::new();
        }
        process.hollow = None;
        process.spoke = true;
        process.busy = false;
        process.since = now;
        self.rested_at = Some(now);
        self.places.release();
        if event["startup_failure_reason"] == "resume_target_not_found" {
            // Claude forgot the conversation: the same messages open a new one.
            let mut again = std::mem::take(&mut process.unconfirmed);
            again.append(&mut self.queued);
            self.queued = self.told_again(&again);
            self.queued.append(&mut again);
            self.forget_notes();
            self.session = None;
            let text = FORGOTTEN.to_owned();
            self.say(ChatBody::Error { text }, now);
            return self.close(now);
        }
        self.touch();
        let ok = event["is_error"] != true;
        let mut notes = self.after_turn(ok, now);
        if ok && notes.is_empty() {
            notes = self.ask_for_missing();
        }
        if ok {
            self.error = None;
            self.signed_out = false;
            let mut effects = notes;
            effects.extend(self.send_held());
            return effects;
        }
        let reason = event["result"].as_str().filter(|text| !text.is_empty());
        let reason = reason
            .or_else(|| event["errors"][0].as_str())
            .unwrap_or(TURN_FAILED);
        if event["api_error"] == "no_credential" || reason.starts_with("Not logged in") {
            self.signed_out = true;
            self.error = Some(SIGNED_OUT.to_owned());
            // Signing in reaches only a process started after it.
            return self.close(now);
        }
        self.fail(reason, now);
        // omp without the gate takes no message: the next one gets a new process.
        if event["startup_failure_reason"] == omp::NO_GATE {
            return self.close(now);
        }
        self.send_held()
    }
}

/// Where Claude Code puts the worktree of a subagent, and the branch it makes for it.
fn worktree(root: &str, task: &str) -> Option<(String, String)> {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    task.chars().all(plain).then(|| {
        (
            format!("{root}/.claude/worktrees/agent-{task}"),
            format!("worktree-agent-{task}"),
        )
    })
}

/// What an answer read and was given to read: the size of the conversation now.
fn context_of(event: &serde_json::Value) -> Option<u64> {
    let usage = &event["message"]["usage"];
    let read = [
        "input_tokens",
        "cache_read_input_tokens",
        "cache_creation_input_tokens",
    ];
    let counts: Vec<u64> = read.iter().filter_map(|k| usage[k].as_u64()).collect();
    (!counts.is_empty()).then(|| counts.iter().sum())
}

#[cfg(test)]
mod checker_names {
    use super::Conductor;

    #[test]
    fn a_role_that_writes_tests_is_no_checker_and_a_reviewer_of_any_name_is() {
        let checks = |name: &str| {
            let mut worker = Conductor::new("w", name, "/w", 0);
            worker.make_worker("o1");
            worker.is_checker()
        };
        for name in [
            "Kiểm thử",
            "Soát",
            "review",
            "Test",
            "code-reviewer",
            "Review giao diện",
            "tester 2",
        ] {
            assert!(checks(name), "{name}");
        }
        for name in ["test-writer", "test-automator", "Web", "preview"] {
            assert!(!checks(name), "{name}");
        }
    }
}

#[cfg(test)]
mod busy_tests {
    use super::Conductor;

    /// A part given to a worker is not said to run on another machine: the project repeated that to
    /// the user though all ran here.
    #[test]
    fn a_press_says_which_parts_workers_do_and_which_run_elsewhere() {
        let mut project = Conductor::new("o1", "Dự án", "/tmp/x", 0);
        project.set_parent("o0");
        let effects = project.send("Làm", None, 1).unwrap();
        let generation = effects.iter().find_map(|effect| match effect {
            super::Effect::Spawn { generation, .. } => Some(*generation),
            _ => None,
        });
        let generation = generation.unwrap();
        let part = |id: &str| {
            serde_json::json!({ "id": id, "title": format!("Phần {id}"), "after": [], "to": "Web",
                "task": "Sửa", "done": "chạy được", "check": "không" })
        };
        let plan = serde_json::json!([part("một"), part("hai")]);
        let said = serde_json::json!({ "type": "assistant", "parent_tool_use_id": null, "message": {
            "content": [{ "type": "text", "text": format!("```plan\n{plan}\n```") }] } });
        let over = serde_json::json!({ "type": "result", "subtype": "success", "is_error": false, "result": "ok" });
        for event in [said, over] {
            project.line(generation, event.to_string().as_bytes(), 2);
        }
        let plan = project.view().plan.unwrap();
        let (below, away) = (&plan.parts[0].job_id, &plan.parts[1].job_id);
        project.set_below(below, "w1", &[], super::assign::Terms::default());
        let there = [(away.clone(), "danh3".to_owned(), "Build lâu".to_owned())];
        let effects = project.approve(&plan.plan_id, &there, 3).unwrap();
        let line = effects.iter().find_map(|effect| match effect {
            super::Effect::Write { line, .. } => Some(line.clone()),
            _ => None,
        });
        let line: serde_json::Value = serde_json::from_str(&line.unwrap()).unwrap();
        let told = line["message"]["content"].as_str().unwrap();
        assert!(told.contains("\"Phần một\" thợ của bạn làm"), "{told}");
        assert!(told.contains("\"Phần hai\" chạy ở máy khác"), "{told}");
    }

    /// What only waits in its box must not hold its part on a machine: that part would in turn
    /// keep the box from being opened.
    #[test]
    fn work_that_only_waits_is_not_work_under_way() {
        let mut worker = Conductor::new("w1", "Backend", "/tmp/x", 0);
        worker.make_worker("o1");
        let work = serde_json::json!({ "from": "o1", "job": "j1", "text": "Sửa" });
        worker.queue_work(serde_json::from_value(work).unwrap());
        assert!(!worker.busy_here());
    }
}
