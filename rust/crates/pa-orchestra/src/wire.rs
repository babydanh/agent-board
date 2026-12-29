//! The wire types of `/ws/orchestra`, a mirror of `core/src/orchestra.ts`; samples in
//! `contract/orchestra`. Jobs and chat items are also what `orchestra.json` keeps.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What a conductor is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrchestraState {
    /// Nothing runs.
    Idle,
    /// A turn or a subagent runs.
    Running,
    /// Something waits for the user.
    Asking,
    /// The last turn failed.
    Error,
    /// Claude Code is not signed in.
    SignedOut,
}

/// The program that conducts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    /// Claude Code.
    Claude,
    /// omp.
    Omp,
}

/// The account a conductor uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// Its id in `accounts.list`.
    pub id: String,
    /// What the user reads.
    pub name: String,
}

/// Where a job stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    /// Planned, not started.
    Wait,
    /// Its subagent works.
    Run,
    /// Its subagent waits for the user.
    Ask,
    /// Finished.
    Done,
    /// Ended with an error.
    Failed,
    /// Ended by a stop.
    Stopped,
}

impl JobState {
    /// Whether a subagent is alive for the job.
    #[must_use]
    pub fn is_active(self) -> bool {
        matches!(self, Self::Run | Self::Ask)
    }
}

/// What a question is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskKind {
    /// A question Claude asks.
    Question,
    /// A command or file that needs a yes.
    Permission,
}

/// One choice of a question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskOption {
    /// What an answer names.
    pub value: String,
    /// What the user reads.
    pub label: String,
    /// A short explanation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

/// A question shown to the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    /// The question's id.
    pub id: String,
    /// What it is about.
    pub kind: AskKind,
    /// The question.
    pub text: String,
    /// What a permission request would run or touch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The choices.
    pub options: Vec<AskOption>,
    /// Whether several choices may be taken.
    pub multi: bool,
    /// The conductor marked it as a plain choice: the suggested one may be taken with others.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plain: bool,
}

/// Lines and files a job changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changed {
    /// Lines added.
    pub added: u32,
    /// Lines removed.
    pub removed: u32,
    /// Files changed.
    pub files: u32,
    /// When it was counted, in milliseconds.
    pub at: i64,
    /// The machine says nothing now: these are the old numbers.
    pub stale: bool,
}

/// One thing the app itself saw of a job: a run of its check, or a picture that is there.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proof {
    /// When it was seen, in Unix milliseconds.
    pub at: i64,
    /// Whether it speaks for the work.
    pub ok: bool,
    /// The command that ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Its exit code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<i64>,
    /// The end of what it printed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// A picture or a recording on this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

/// One step of a worker's work, as it wrote it down itself: to come, under way or over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// What is done in it.
    pub text: String,
    /// Where it stands.
    pub state: JobState,
}

/// One subagent's work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    /// The conductor below it was given to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// The job's id.
    pub id: String,
    /// Its short name.
    pub title: String,
    /// Ids of the jobs it follows.
    pub after: Vec<String>,
    /// Where it stands.
    pub state: JobState,
    /// The newest lines, at most three.
    pub tail: Vec<String>,
    /// Its open question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<Ask>,
    /// When its subagent started, in Unix milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<i64>,
    /// When it ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
    /// Its own worktree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// The branch of that worktree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Why it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The machine it runs on; without it, this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    /// Why it was put there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The branches nothing is pushed for until the user agrees to them, with ", " between two.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consent: Option<String>,
    /// What the plan told it to do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// The model it runs on, when that is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// What it changed on another machine, as that machine last counted it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<Changed>,
    /// The last thing a child on another machine said: data, never an order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<String>,
    /// What the app saw that proves it, oldest first, over all its attempts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proofs: Vec<Proof>,
    /// Its steps, as who does it marked them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Step>,
    /// Why it has not started, when that is no part before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waits: Option<String>,
}

/// One part of a plan the user has not answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanPart {
    /// Whom it is for: a project below the head, or a worker of a project.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub to: String,
    /// The app of a workspace it works on.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub app: String,
    /// The job that waits for it.
    pub job_id: String,
    /// Its short name.
    pub title: String,
    /// Jobs it follows.
    pub after: Vec<String>,
    /// Files it says it will change.
    pub files: Vec<String>,
    /// It says it takes long.
    pub heavy: bool,
    /// It needs this computer.
    pub home: bool,
    /// What a worker on another machine is told.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub task: String,
    /// Why it needs this computer, in a few words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// When it counts as done.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub done: String,
    /// The one command whose exit code proves it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub check: String,
    /// `add` or `urgent`: it belongs into what its worker is doing now.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub join: String,
}

/// A plan that waits for the press.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    /// Names exactly this plan.
    pub plan_id: String,
    /// What the conductor understood is wanted, why, and what must stay as it is.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub goal: String,
    /// Its parts, in order.
    pub parts: Vec<PlanPart>,
}

/// A correction of the user's, written down to hold from now on. It waits for their yes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Habit {
    /// Names its file.
    pub name: String,
    /// When it applies, in one sentence.
    pub when: String,
    /// A rule for every session; else a skill for when it fits.
    pub always: bool,
    /// What to do.
    pub text: String,
}

/// One line of the conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatItem {
    /// The item's id.
    pub id: String,
    /// When it was said, in Unix milliseconds.
    pub at: i64,
    /// What it holds.
    #[serde(flatten)]
    pub body: ChatBody,
}

/// What a chat item holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ChatBody {
    /// The user's words.
    User {
        /// The text.
        text: String,
    },
    /// The conductor's words.
    Text {
        /// The text.
        text: String,
    },
    /// Something went wrong.
    Error {
        /// The text.
        text: String,
    },
    /// A job started here.
    Job {
        /// The job's id.
        #[serde(rename = "jobId")]
        job_id: String,
    },
}

/// A conductor's place among the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// The head conductor, above every project's.
    Lead,
    /// A lasting worker below a project's conductor.
    Worker,
}

/// One repository of a project that has several.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct App {
    /// Its short name; a part of the plan may carry it.
    pub name: String,
    /// The repository's folder.
    pub folder: String,
}

/// One conductor, whole, without its logs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Orchestra {
    /// The conductor's id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Its project folder.
    pub folder: String,
    /// Index into the page's palette.
    pub look: u32,
    /// The repositories below a folder that is not one itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub apps: Vec<App>,
    /// Set on the head conductor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    /// The head conductor above it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// What it is doing.
    pub state: OrchestraState,
    /// Why it stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The program; without it, Claude Code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<Engine>,
    /// The account; without it, the one the program is signed in with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<Account>,
    /// The cloud machine that has its work; without it, this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    /// Where its children run, when not left to the app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// The model it was started with; without it, the program's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The tool servers its program starts; without it, every server of the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<String>>,
    /// What the user forbids here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<String>,
    /// What a worker is for, from the parts it did: at most 80 characters, no secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub knows: Option<String>,
    /// It has nothing to do on this computer and no program runs; a message wakes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asleep: bool,
    /// A message waits for one of the places of the programs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub queued: bool,
    /// Its Claude Code runs in a terminal of the app.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub screen: bool,
    /// A question from the conductor itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<Ask>,
    /// The parts that wait for the user to press run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<Plan>,
    /// The habit that waits for the user's yes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub habit: Option<Habit>,
    /// Its jobs, in start order.
    pub jobs: Vec<Job>,
    /// Its conversation.
    pub chat: Vec<ChatItem>,
    /// The newest things it did itself. `seq` counts on with the ids of `chat`, so both go in one
    /// order; not kept over a restart.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<LogLine>,
    /// What its children told each other.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub talk: Vec<Talk>,
    /// Tokens in the conversation, as the last answer counted them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<u64>,
}

/// A message from one child to another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Talk {
    /// The sender's title.
    pub from: String,
    /// The receiver's title.
    pub to: String,
    /// Its words.
    pub text: String,
    /// Milliseconds since the Unix epoch.
    pub at: i64,
    /// The receiver has been given it.
    pub delivered: bool,
}

/// Where a log line comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogKind {
    /// A tool call.
    Tool,
    /// The subagent's words.
    Text,
    /// A tool's output.
    Result,
    /// The user's words about the job.
    User,
}

/// One line of a job's log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogLine {
    /// Grows by one per line of the job.
    pub seq: u64,
    /// When it came, in Unix milliseconds.
    pub at: i64,
    /// Where it comes from.
    pub kind: LogKind,
    /// The text.
    pub text: String,
    /// A call or its shortened output: what the trace keeps the whole of it under.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace: Option<String>,
}

/// What the server sends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[expect(
    clippy::large_enum_variant,
    reason = "few live at once, and each only until it is written"
)]
pub enum ServerMessage {
    /// Every conductor; the first message of a socket.
    Snapshot {
        /// The conductors.
        orchestras: Vec<Orchestra>,
        /// A shared link: every command is refused.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        read_only: bool,
    },
    /// One conductor changed.
    Update {
        /// The conductor, whole.
        orchestra: Orchestra,
    },
    /// One conductor is gone.
    Removed {
        /// Its id.
        id: String,
    },
    /// Lines of an open log.
    Log {
        /// The conductor's id.
        id: String,
        /// The job's id.
        job_id: String,
        /// Whether `lines` replaces what is shown.
        reset: bool,
        /// The lines.
        lines: Vec<LogLine>,
    },
    /// A command was taken.
    Ack {
        /// The command's id.
        command_id: String,
    },
    /// A command was refused.
    Refused {
        /// The command's id.
        command_id: String,
        /// Why, for the user.
        message: String,
    },
    /// What a feature's request brings.
    Reply {
        /// The request's id.
        command_id: String,
        /// The answer.
        data: Value,
    },
    /// Something of an open topic.
    Push {
        /// The id of the `open`.
        open: String,
        /// What it brings.
        data: Value,
    },
    /// The topic ended by itself.
    Closed {
        /// The id of the `open`.
        open: String,
        /// Why, when it could not go on.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
}

/// What a client sends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientMessage {
    /// Named by the `ack` or `refused` that answers it.
    pub command_id: String,
    /// What to do.
    #[serde(flatten)]
    pub command: Command,
}

/// What a client asks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Command {
    /// A new conductor for a folder.
    Create {
        /// Its name.
        name: String,
        /// Its folder.
        folder: String,
        /// The program; without it, Claude Code.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        engine: Option<Engine>,
        /// The account's id; without it, the one the program is signed in with.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<String>,
        /// The cloud machine; without it, this computer.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<String>,
        /// The model; without it, the program's own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        /// Where its children run: "home", "cloud" or a machine's name; without it, the app picks.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<String>,
    },
    /// Another name.
    Rename {
        /// The conductor.
        id: String,
        /// Its new name.
        name: String,
    },
    /// Leaves one part out of the waiting plan.
    DropPart {
        /// The conductor.
        id: String,
        /// The plan as the page showed it.
        #[serde(rename = "planId")]
        plan_id: String,
        /// The part's job.
        #[serde(rename = "jobId")]
        job_id: String,
    },
    /// The repositories of a project, as the user wants them listed.
    Apps {
        /// The conductor.
        id: String,
        /// All of them.
        apps: Vec<App>,
    },
    /// Stops and forgets a conductor.
    Remove {
        /// The conductor.
        id: String,
    },
    /// Says something to a conductor.
    Send {
        /// The conductor.
        id: String,
        /// The words.
        text: String,
        /// The job they are about.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        job_id: Option<String>,
    },
    /// Answers a question.
    Answer {
        /// The conductor.
        id: String,
        /// The question.
        ask_id: String,
        /// The chosen values.
        values: Vec<String>,
    },
    /// Stops everything a conductor runs.
    Stop {
        /// The conductor.
        id: String,
    },
    /// The user looks at the conductor's own Claude Code and types there, or no longer.
    Screen {
        /// The conductor.
        id: String,
        /// Whether it is wanted.
        on: bool,
    },
    /// Stops one job; the others go on.
    StopJob {
        /// The conductor.
        id: String,
        /// The job.
        job_id: String,
    },
    /// Takes a job that is over from the list; without one, all that are. No file is touched.
    ForgetJob {
        /// The conductor.
        id: String,
        /// The job.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        job_id: Option<String>,
    },
    /// Asks the conductor to go on with a stopped or failed job.
    ContinueJob {
        /// The conductor.
        id: String,
        /// The job.
        job_id: String,
        /// Run it on this computer from now on.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        home: Option<bool>,
    },
    /// The plan is not wanted: none of its parts starts.
    #[serde(rename_all = "camelCase")]
    DropPlan {
        /// The conductor.
        id: String,
        /// The plan that was on the screen.
        plan_id: String,
    },
    /// Compacts a conductor's session, or has it write its notes and opens a new one.
    Tidy {
        /// The conductor.
        id: String,
        /// Keep the session and only compact it.
        #[serde(default)]
        keep: bool,
    },
    /// A worker the user adds to a project.
    Hire {
        /// The project's conductor.
        id: String,
        /// Its role or repository.
        name: String,
    },
    /// What the user forbids this conductor and all below it, word for word.
    Rules {
        /// The conductor.
        id: String,
        /// Empty takes the ban back.
        text: String,
    },
    /// The next message opens a new conversation.
    Fresh {
        /// The conductor.
        id: String,
    },
    /// Follows a job's log on this socket.
    OpenLog {
        /// The conductor.
        id: String,
        /// The job.
        job_id: String,
    },
    /// Stops following it.
    CloseLog {
        /// The conductor.
        id: String,
        /// The job.
        job_id: String,
    },
}
