/**
 * Wire types of the Orchestra socket (`/ws/orchestra`). Mirrored by `rust/crates/pa-orchestra`
 * (`wire.rs`, `contract/`); samples in `contract/orchestra`. Changes only add optional fields or new
 * names, so an open page and a saved `orchestra.json` stay readable.
 *
 * No type here holds a secret value: accounts, keys and machines are names and states.
 */

export type OrchestraState = 'idle' | 'running' | 'asking' | 'error' | 'signed_out';
/** The program that conducts. */
export type OrchestraEngine = 'claude' | 'omp';
export type JobState = 'wait' | 'run' | 'ask' | 'done' | 'failed' | 'stopped';

export interface OrchestraAsk {
  id: string;
  kind: 'question' | 'permission';
  text: string;
  /** What a permission request would run or touch. */
  detail?: string;
  options: { value: string; label: string; hint?: string }[];
  multi: boolean;
  /** The conductor marked it as a plain choice. */
  plain?: boolean;
}

/** A correction of the user's, written down to hold from now on: a file of the project. */
export interface OrchestraHabit {
  name: string;
  /** When it applies, in one sentence. */
  when: string;
  /** A rule for every session; else a skill for when it fits. */
  always: boolean;
  text: string;
}

/** One thing the app itself saw of a job: a run of its check, or a picture that is there. */
export interface OrchestraProof {
  at: number;
  /** Whether it speaks for the work. */
  ok: boolean;
  command?: string;
  exit?: number;
  /** The end of what the command printed. */
  text?: string;
  /** A picture or a recording on this computer. */
  file?: string;
}

/** One step of a worker's work, as it wrote it down itself. */
export interface OrchestraStep {
  text: string;
  state: JobState;
}

export interface OrchestraJob {
  /** What who does it marked: to come, under way, over. */
  steps?: OrchestraStep[];
  /** Why it has not started, when that is no part before it. */
  waits?: string;
  /** What the app saw that proves it, oldest first, over all its attempts. */
  proofs?: OrchestraProof[];
  /** The last thing a child on another machine said. */
  report?: string;
  /** What it changed, as last counted. */
  changes?: { added: number; removed: number; files: number; at: number; stale: boolean };
  /** The conductor below it was given to. */
  to?: string;
  id: string;
  title: string;
  /** Ids of the jobs this one follows. */
  after: string[];
  state: JobState;
  /** The newest lines, at most three. */
  tail: string[];
  ask?: OrchestraAsk;
  startedAt?: number;
  endedAt?: number;
  /** Its own worktree and branch, when it has them (F1). */
  folder?: string;
  branch?: string;
  /** Why it failed. */
  error?: string;
  /** The machine it runs on; without it, this computer. */
  machine?: string;
  /** Why it was put there. */
  reason?: string;
  /** The branches nothing is pushed for until the user agrees to them, with ", " between two. */
  consent?: string;
  /** What the plan told it to do. */
  task?: string;
  /** The model it runs on, when that is known. */
  model?: string;
}

/** One part of a plan the user has not answered. */
export interface OrchestraPlanPart {
  /** Whom it is for: a project below the head, or a worker of a project. */
  to?: string;
  /** The app of a workspace it works on. */
  app?: string;
  jobId: string;
  title: string;
  /** Jobs it follows. */
  after: string[];
  /** Files it says it will change. */
  files: string[];
  heavy: boolean;
  /** It needs this computer. */
  home: boolean;
  /** What a worker on another machine is told. */
  task?: string;
  /** Why it needs this computer. */
  why?: string;
  /** When it counts as done. */
  done?: string;
  /** The one command whose exit code proves it. */
  check?: string;
  /** `add` or `urgent`: it belongs into what its worker is doing now. */
  join?: 'add' | 'urgent';
}

export type OrchestraChatItem =
  | { id: string; at: number; kind: 'user' | 'text' | 'error'; text: string }
  | { id: string; at: number; kind: 'job'; jobId: string };

/** A message from one child to another; it is data, never an instruction. */
export interface OrchestraTreeFile {
  path: string;
  added: number;
  removed: number;
  uncommitted: boolean;
}

export interface OrchestraTreeBranch {
  name: string;
  parent?: string;
  worktree?: string;
  detached: boolean;
  ahead: number;
  behind: number;
  merged: boolean;
  files: OrchestraTreeFile[];
  more: number;
}

export interface OrchestraGraph {
  base: string;
  branches: OrchestraTreeBranch[];
  more: number;
}

export interface OrchestraTalk {
  from: string;
  to: string;
  text: string;
  at: number;
  delivered: boolean;
}

export interface OrchestraApp {
  name: string;
  folder: string;
}

export interface Orchestra {
  /** Its Claude Code runs in a terminal of the app: 'terminal.list' with `screen` names it. */
  screen?: boolean;
  /** Tokens in the conversation, as the last answer counted them. */
  context?: number;
  id: string;
  name: string;
  folder: string;
  /** Index into the page's palette and faces; stable for the conductor's life. */
  look: number;
  /** The repositories below a folder that is not one itself. */
  apps?: OrchestraApp[];
  /** Set on the head conductor, which stands above every project's. */
  role?: 'lead' | 'worker';
  knows?: string;
  /** The head conductor above it. */
  parent?: string;
  state: OrchestraState;
  error?: string;
  /** Without it, Claude Code (F3). */
  engine?: OrchestraEngine;
  /** Without it, the account the program is signed in with (F4). */
  account?: { id: string; name: string };
  /** The cloud machine that has its work; without it, this computer (F8). */
  machine?: string;
  /** The model it was started with; without it, the program's own. */
  model?: string;
  /** Where its children run: "home", "cloud" or a machine; without it, the app picks. */
  mode?: string;
  /** What a worker is for, from the parts it did: at most 80 characters, no secret. */
  knows?: string;
  /** It has nothing to do on this computer and no program runs; a message wakes it. */
  /** What the user forbids here, word for word. */
  rules?: string;
  asleep?: boolean;
  /** The tool servers its program starts; without it, every server of the user. */
  tools?: string[];
  /** A message waits for one of the places of the conductors' programs. */
  queued?: boolean;
  /** A question from the conductor itself; a subagent's question is on its job. */
  ask?: OrchestraAsk;
  /** The parts that wait for the user to press run; no child starts before. */
  /** `goal`: what the conductor understood is wanted, why, and what must stay as it is. */
  plan?: { planId: string; goal?: string; parts: OrchestraPlanPart[] };
  /** The habit that waits for the user's yes. */
  habit?: OrchestraHabit;
  /** Jobs of the current turn and any still active, in start order. */
  jobs: OrchestraJob[];
  chat: OrchestraChatItem[];
  /** The newest things it did itself; `seq` counts on with the ids of `chat`. */
  steps?: OrchestraLogLine[];
  /** What its children told each other. */
  talk?: OrchestraTalk[];
}

export interface OrchestraLogLine {
  seq: number;
  at: number;
  kind: 'tool' | 'text' | 'result' | 'user';
  text: string;
  /** A call, or its shortened output: 'trace.read' brings the whole of it. */
  trace?: string;
}

export type OrchestraServerMessage =
  /** `readOnly`: a shared link (F11); every command is refused and the page hides its controls. */
  | { type: 'snapshot'; orchestras: Orchestra[]; readOnly?: boolean }
  | { type: 'update'; orchestra: Orchestra }
  | { type: 'removed'; id: string }
  /** `reset` replaces the shown lines; otherwise append by `seq`. */
  | { type: 'log'; id: string; jobId: string; reset: boolean; lines: OrchestraLogLine[] }
  | { type: 'ack'; commandId: string }
  | { type: 'refused'; commandId: string; message: string }
  /** The answer of a feature's request; one without an answer gets `ack`. */
  | { type: 'reply'; commandId: string; data: unknown }
  /** Something of an open topic; `open` is the `commandId` that opened it. */
  | { type: 'push'; open: string; data: unknown }
  /** The topic ended by itself; with `message`, because it could not go on. */
  | { type: 'closed'; open: string; message?: string };

export type OrchestraClientMessage = { commandId: string } & (
  | {
      type: 'create';
      name: string;
      folder: string;
      engine?: OrchestraEngine;
      /** An id of `accounts.list`. */
      account?: string;
      /** A name of the topic `machines`. */
      machine?: string;
      /** Such as "opus"; without it, the program's own. */
      model?: string;
      /** Where its children run: "home", "cloud" or a machine; "" leaves it to the app. */
      mode?: string;
    }
  | { type: 'rename'; id: string; name: string }
  | { type: 'apps'; id: string; apps: OrchestraApp[] }
  | { type: 'remove'; id: string }
  /** The plan is not wanted: none of its parts starts. */
  | { type: 'dropPlan'; id: string; planId: string }
  /** One part of the waiting plan is not wanted: it never starts. */
  | { type: 'dropPart'; id: string; planId: string; jobId: string }
  /** With `jobId` the conductor is told the message is about that job. */
  | { type: 'send'; id: string; text: string; jobId?: string }
  | { type: 'answer'; id: string; askId: string; values: string[] }
  | { type: 'stop'; id: string }
  /** The user looks at the head's own Claude Code and types there (`on`), or no longer. */
  | { type: 'screen'; id: string; on: boolean }
  /** Stops one job; the others go on. It ends as 'stopped'. */
  | { type: 'stopJob'; id: string; jobId: string }
  /** Takes a job that is over from the list; without `jobId`, all that are. Files stay. */
  | { type: 'forgetJob'; id: string; jobId?: string }
  /** Asks the conductor to go on with a stopped or failed job, from its last commit. */
  | { type: 'continueJob'; id: string; jobId: string; home?: boolean }
  /** The same conductor with an empty conversation from the next message on. */
  | { type: 'fresh'; id: string }
  /** A worker the user adds to a project. */
  | { type: 'hire'; id: string; name: string }
  /** What the user forbids this conductor and all below it; empty takes it back. */
  | { type: 'rules'; id: string; text: string }
  /** Compacts the session (`keep`), or saves its notes and opens a new one. */
  | { type: 'tidy'; id: string; keep?: boolean }
  | { type: 'openLog'; id: string; jobId: string }
  | { type: 'closeLog'; id: string; jobId: string }
);
/*
 * Features F1-F12. One scheme for all of them:
 *
 * - A request {commandId, type: '<feature>.<verb>', params} gets one 'reply', 'ack' or 'refused'. One
 *   client's requests to one feature run in the order they came.
 * - {commandId, type: 'open', topic, params} gets 'ack', then 'push'es until {type: 'close', open} or
 *   'closed'. The first push is the whole state, so opening again after a lost connection is enough.
 *   A topic is read only while somebody has it open.
 * - A long list comes in pages: ask again with 'after: next' until there is no 'next'. A message over
 *   256 KB is refused.
 * - Bytes (sound, images) go first as 'upload' frames of one 'uploadId'; the request that uses them
 *   names it in 'params.upload'.
 *
 * The part before the dot names the one feature that owns the request or topic.
 */

/** A page of a list. */
export interface OrchestraPage<T> {
  items: T[];
  /** Asks for the next page; absent at the end. */
  next?: string;
}

/** A line of a conversation that is not in the page's own chat (F6, F7). */
export interface OrchestraPastLine {
  at?: number;
  kind: 'user' | 'text' | 'tool' | 'result';
  text: string;
}

/* F1 changes */

export interface OrchestraChangedFile {
  path: string;
  /** Where a renamed file was. */
  from?: string;
  state: 'added' | 'modified' | 'deleted' | 'renamed';
  /** Lines; absent for a binary file. */
  added?: number;
  removed?: number;
}

export interface OrchestraChanges {
  /** Absent when the job has no worktree of its own: then nobody knows which changes are its own. */
  branch?: string;
  /** What the branch is compared with. */
  base?: string;
  files: OrchestraChangedFile[];
  /** There are more files than are listed. */
  truncated: boolean;
}

/** What one job changed, in short, for its card. */
export interface OrchestraJobTotal {
  id: string;
  jobId: string;
  added: number;
  removed: number;
  files: number;
  /** The name of its worktree's folder. */
  worktree: string;
  branch: string;
  /** When old numbers were counted: the machine says nothing now. */
  at?: number;
}

export interface OrchestraDiffHunk {
  /** The "@@ -1,2 +1,3 @@" line. */
  header: string;
  /** Lines with their first character: space, + or -. */
  lines: string[];
}

/* F2 usage */

export interface OrchestraUsageWindow {
  /** Such as "5 giờ". */
  label: string;
  /** A whole number, 0 to 100; absent when it is not known. Never made up. */
  leftPercent?: number;
  resetsAt?: number;
}

export interface OrchestraUsageAccount {
  /** Such as "anthropic". */
  provider: string;
  /** Masked by the program that reports it. */
  name?: string;
  /** 'old': the last known numbers, because the newest reading failed. */
  state: 'ok' | 'old' | 'signed_out' | 'unknown';
  windows: OrchestraUsageWindow[];
}

export interface OrchestraUsage {
  accounts: OrchestraUsageAccount[];
  readAt?: number;
  /** Why nothing is known, for the user. */
  trouble?: string;
}

/* F3 engines */

export interface OrchestraEngineInfo {
  id: OrchestraEngine;
  name: string;
  installed: boolean;
  /** It is there and nobody is signed in to it. */
  signedOut?: boolean;
  /** Set only when the check said so. */
  signedIn?: boolean;
  version?: string;
  /** What the user should do, or what this engine cannot do here. */
  note?: string;
}

/* F4 accounts */

export interface OrchestraAccount {
  id: string;
  name: string;
  engine: OrchestraEngine;
  state: 'ready' | 'signed_out' | 'limited' | 'unknown';
  /** The one used when none is chosen. */
  standard: boolean;
}

/* F5 terminal */

export interface OrchestraTerminal {
  terminalId: string;
  title: string;
}

export type OrchestraTerminalPush =
  /** The whole screen with its history: replaces what is shown. Always first. */
  | { kind: 'screen'; data: string; cols: number; rows: number }
  | { kind: 'output'; data: string }
  | { kind: 'ended'; code?: number };

/* F6 sessions */

export interface OrchestraSession {
  sessionId: string;
  engine: OrchestraEngine;
  title: string;
  folder: string;
  updatedAt: number;
  /** Where it was found. */
  source: 'terminal' | 'herdr';
  /** Another program still runs it: it can be read, not taken over. */
  live: boolean;
}

/* F7 history */

export interface OrchestraHit {
  /** Asks for the whole conversation; absent when there is only this line. */
  hitId?: string;
  kind: 'chat' | 'job' | 'session' | 'activity';
  title: string;
  /** The words around what was found, as plain text. */
  snippet: string;
  at?: number;
  /** The conductor and the job to open, when they still exist. */
  id?: string;
  jobId?: string;
}

/* F8 machines */

export interface OrchestraMachine {
  /** What a command names. */
  machine: string;
  state: 'awake' | 'asleep' | 'unknown';
  seenAt?: number;
  /** Sessions that run on it. */
  sessions: number;
}

export interface OrchestraMachines {
  machines: OrchestraMachine[];
  /** Why the list is empty or old, for the user. */
  trouble?: string;
}

/** What would be sent, for the user to read. Nothing has left the computer yet. */
export interface OrchestraMachinePlan {
  /** Names exactly this plan in 'machines.give'; ends after a few minutes and after one use. */
  planId: string;
  machine: string;
  /** Where a push goes: host and path of origin, without a login. */
  repo: string;
  branch: string;
  /** The branch the machine pushes its work back to. */
  back: string;
  /** Commits that are not in the remote repository yet and would be pushed. */
  commits: number;
  /** Files with changes that are not committed: they stay here. */
  uncommitted: number;
}

export interface OrchestraMachineWork {
  machine: string;
  branch: string;
  state: 'sending' | 'running' | 'asking' | 'ended' | 'failed' | 'unknown';
  /** The newest lines, at most twenty. */
  tail: string[];
  question?: string;
  /** Why it failed or is unknown, for the user. */
  message?: string;
}

/* Where the parts of a plan run */

/** Parts that run on one machine, one after the other. */
export interface OrchestraRouteGroup {
  jobIds: string[];
  /** Without it, this computer. */
  machine?: string;
  reason: string;
  /** The branch a press would push for it; no other one is pushed, never main. */
  branch?: string;
  /** The branch its machine pushes the work back to. */
  back?: string;
}

export interface OrchestraRoutePreview {
  planId: string;
  groups: OrchestraRouteGroup[];
  /** Machines a part can be moved to, beside this computer. */
  machines: string[];
  /** Commits and uncommitted files of the project; the latter stay here. */
  commits: number;
  uncommitted: number;
  /** Machines of those that sleep: giving work wakes one. */
  asleep?: string[];
  /** By machine, what keeps the app from picking it by itself. */
  lacking?: Record<string, string>;
  /** Why nothing can go to another machine. */
  trouble?: string;
  /** Marks the commit and origin that were looked at. */
  seen?: string;
}

/** A part that is over and still on its machine. */
export interface OrchestraCloudKept {
  machine: string;
  slug: string;
  why: string;
  /** The size of its folder; 0 while unknown. */
  kb: number;
}

/** What keeps this computer usable. */
export interface OrchestraLimits {
  /** Under this many free gigabytes no new child starts here; 0 never holds one back. */
  freeGb: number;
  /** Workers with a program at once, 1 to 8; 0: no limit but what the machine can bear. A conductor
   * needs no place. */
  conductors: number;
}

export interface OrchestraMachineSlot {
  /** '' is this computer. */
  machine: string;
  on: boolean;
  /** Children at once. */
  limit: number;
}

/* F9 library */

export interface OrchestraLibraryItem {
  itemId: string;
  kind: 'skill' | 'prompt';
  /** What goes after "/" in a message. */
  name: string;
  description: string;
  source: 'project' | 'user' | 'plugin';
}

/* F11 share */

export interface OrchestraShare {
  state: 'off' | 'on';
  /** The link: whoever has it can read this one conductor. It is not the page's own address. */
  url?: string;
  endsAt?: number;
  viewers: number;
}

/* F12 desktop */

export interface OrchestraDesktop {
  canPickFolder: boolean;
  /** Absent where the app cannot start with the system. */
  startsWithSystem?: boolean;
}

/** A Claude Code session in a terminal outside the app. */
export interface OrchestraOpenSession {
  sessionId: string;
  title: string;
  folder: string;
  /** 'command': at rest, but a command it started still runs. */
  state: 'idle' | 'busy' | 'asks' | 'command' | 'unknown';
  /** The conductor it would become the talk of; without it, it gets one of its own. */
  into?: string;
}

/* Sessions */

/** What a new session starts from, and the app's own switches. Written whole. */
export interface OrchestraDefaults {
  engine?: OrchestraEngine;
  /** An id of `accounts.list`. */
  account?: string;
  model?: string;
  /** Where a new session's children run; without it, the app picks. */
  mode?: string;
  /** Show the plan and wait before any child starts. */
  askPlan: boolean;
  /**
   * Every command runs without a question, except what reaches others: a push to a shared or unnamed
   * branch, a merge on the forge, a deploy, a publication, a secret file. Left out: on.
   */
  fullRights?: boolean;
  /** Keep the computer awake while a child works here. */
  keepAwake: boolean;
}

export interface OrchestraQuietSession {
  sessionId: string;
  name: string;
  folder: string;
  quietMinutes: number;
  /** The memory of its processes. */
  bytes?: number;
  /** Why it cannot be put to sleep. */
  reason?: string;
}

/** A worktree a session left behind. */
export interface OrchestraLeftover {
  path: string;
  branch?: string;
  title: string;
  /** The conductor's name. */
  project: string;
  /** Only 'removable' can be chosen; 'not_ours' was not made by this app. */
  state: 'removable' | 'kept' | 'not_ours';
  reason: string;
  bytes?: number;
}

/** Work a project repeats: a script looks first, a model is asked only when it printed something. */
export interface OrchestraRoutine {
  id: string;
  /** The project's conductor; a worker of the routine's name does the work, in a new session each time. */
  owner: string;
  name: string;
  /** What wakes it: a new commit in the project, or the timer, at most once an hour. */
  on: 'commit' | 'hour';
  /** Prints what was found, or nothing. Another exit code than 0 is a failed run. */
  script: string;
  /** What the model is asked to do with it. */
  words: string;
  /** It ran by hand with a clean result: only then it may run alone. */
  proven: boolean;
  alone: boolean;
  running?: boolean;
  /** 'quiet': nothing was found and no model asked. 'text': its last words, or why it failed. */
  last?: { at: number; ended: 'quiet' | 'done' | 'failed'; text: string };
}

/** A call of a tool by a conductor, a worker or a child of one, without its output. */
export interface OrchestraTraceLine {
  /** Asks for the output. */
  id: string;
  at: number;
  /** The conductor or worker that ran it, and its name. */
  owner: string;
  who: string;
  /** The title of the child, when one ran it. */
  job?: string;
  /** As the program names it, such as "Bash". */
  tool: string;
  /** The command, the file or what else it was given. */
  what: string;
  folder?: string;
  exit?: number;
  failed: boolean;
  /** How long it took, in milliseconds. */
  ms?: number;
  /** Lines of output there were. */
  lines: number;
}

/** One thing that waits for the user, whoever asks. */
export interface OrchestraDeskItem {
  /** The same as long as it is the same question, also after a restart. */
  id: string;
  /**
   * 'choice': the last words of a conductor at rest offer A, B, C. 'page': a page a program made to
   * be looked at.
   */
  kind: 'question' | 'permission' | 'plan' | 'choice' | 'page';
  /** The conductor or worker that asks, its name, and its project's name. */
  owner: string;
  who: string;
  project: string;
  /** The child that asks, or the part whose branch waits. */
  jobId?: string;
  /** Unix milliseconds. */
  since: number;
  text: string;
  detail?: string;
  /** For a plan: 'run' and 'drop'. */
  options: OrchestraAsk['options'];
  multi: boolean;
  /** Names the plan of `owner`. */
  planId?: string;
  /** `url`: from the page's own address, for a frame without rights. */
  page?: { title: string; url: string };
  /** What the user asked back, while it is not answered yet. */
  askedBack?: { at: number; text: string };
  /** Put off by the user: it goes to the end. */
  later?: boolean;
}

/** Every request of a feature: what it takes, and what 'reply' brings ('null': only 'ack'). */
export interface OrchestraRequests {
  /** The user corrects how a conductor works: it proposes an `OrchestraHabit`. */
  'habit.ask': { params: { id: string; words: string }; reply: null };
  /** Writes the habit that waits into the project, with this text; `replace`: over an older one. */
  'habit.keep': { params: { id: string; text: string; replace?: boolean }; reply: null };
  'habit.drop': { params: { id: string }; reply: null };
  'routine.list': { params: Record<string, never>; reply: { routines: OrchestraRoutine[] } };
  'routine.add': {
    params: Pick<OrchestraRoutine, 'owner' | 'name' | 'on' | 'script' | 'words'>;
    reply: null;
  };
  /** Runs it by hand, the model included; 'routine.list' tells how it ended. */
  'routine.run': { params: { id: string }; reply: null };
  /** Refused before a clean run by hand; a failed run turns it off. */
  'routine.alone': { params: { id: string; on: boolean }; reply: null };
  'routine.remove': { params: { id: string }; reply: null };
  /** A conductor's notebook; writing empty text removes it. */
  'notes.read': { params: { id: string }; reply: { text: string } };
  'notes.write': { params: { id: string; text: string }; reply: null };
  'changes.diff': {
    params: { id: string; jobId: string; path: string; after?: string };
    /** 'binary' has no hunks. 'truncated': the last page, and there was more than is read. */
    reply: OrchestraPage<OrchestraDiffHunk> & { binary?: boolean; truncated?: boolean };
  };
  /** Reads again now, at most once a minute. */
  'usage.refresh': { params: NoParams; reply: OrchestraUsage };
  'engines.list': { params: NoParams; reply: { engines: OrchestraEngineInfo[] } };
  'accounts.list': {
    params: { engine: OrchestraEngine };
    /** `trouble`: why the user's own accounts are not in the list, for the user. */
    reply: { accounts: OrchestraAccount[]; trouble?: string };
  };
  /** Without 'account', back to the standard one. Refused while the conductor works. */
  'accounts.choose': { params: { id: string; account?: string }; reply: null };
  /** The names of the tool servers the user has, for the conductor's account and folder. */
  'tools.list': { params: { id: string }; reply: { servers: string[] } };
  /** Without 'tools', every server; empty, none but the Board's. Refused while it works. */
  'tools.choose': { params: { id: string; tools?: string[] }; reply: null };
  /**
   * With 'jobId', the shells of that job; without it, only those of the conductor. With 'screen',
   * the conductor's own Claude Code instead.
   */
  'terminal.list': {
    params: { id: string; jobId?: string; screen?: boolean };
    reply: { terminals: OrchestraTerminal[] };
  };
  /** With 'jobId', in the worktree of that job, on the machine it runs on. */
  'terminal.start': {
    params: { id: string; jobId?: string; cols: number; rows: number };
    reply: OrchestraTerminal;
  };
  'terminal.input': { params: { terminalId: string; data: string }; reply: null };
  'terminal.resize': {
    params: { terminalId: string; cols: number; rows: number };
    reply: null;
  };
  'terminal.end': { params: { terminalId: string }; reply: null };
  /** Newest first. */
  'sessions.list': {
    params: { query?: string; after?: string };
    reply: OrchestraPage<OrchestraSession>;
  };
  /** The newest lines first; each page in reading order. */
  'sessions.read': {
    params: { sessionId: string; after?: string };
    reply: OrchestraPage<OrchestraPastLine>;
  };
  /** Makes a conductor that goes on with the session. */
  'sessions.take': { params: { sessionId: string; name: string }; reply: { id: string } };
  /** Claude Code sessions open in terminals outside the app. */
  'sessions.open': { params: NoParams; reply: { items: OrchestraOpenSession[] } };
  /**
   * Ends the terminal's program and goes on with its session here: in the conductor of its folder
   * while that has no talk, else in one beside it. Refused while it works or asks, and while a
   * command it started runs unless 'stopCommand'.
   */
  'sessions.move': {
    params: { sessionId: string; stopCommand?: boolean };
    reply: { id: string };
  };
  /** Newest first. */
  'history.search': {
    params: { query: string; kind?: OrchestraHit['kind']; after?: string };
    reply: OrchestraPage<OrchestraHit>;
  };
  /** As 'sessions.read'. */
  'history.read': {
    params: { hitId: string; after?: string };
    reply: OrchestraPage<OrchestraPastLine>;
  };
  /** The one question before code leaves the computer: the page shows the plan and asks. */
  'machines.plan': {
    params: { id: string; machine: string; text: string };
    reply: OrchestraMachinePlan;
  };
  /** Where the parts of the waiting plan would run; nothing is sent. */
  'route.preview': {
    params: { id: string; runAt?: string; machines?: Record<string, string> };
    reply: OrchestraRoutePreview;
  };
  'tree.graph': { params: { folder: string }; reply: OrchestraGraph };
  'tree.diff': {
    params: { folder: string; branch: string; path: string };
    reply: { diff: string; cut: boolean };
  };
  /** Moves a child that still waits for its machine to another one. */
  'route.move': { params: { id: string; jobId: string; machine: string }; reply: null };
  /** The press: covers exactly the parts and branches of the preview. */
  'route.run': {
    params: {
      id: string;
      planId: string;
      machines: Record<string, string>;
      seen?: string;
      /** By job id, the model chosen for a part. */
      models?: Record<string, string>;
    };
    reply: null;
  };
  /** The user agrees to push this branch of a waiting child; no press listed it before. */
  'route.allow': { params: { id: string; jobId: string; branch: string }; reply: null };
  'route.settings': {
    params: NoParams;
    reply: { machines: OrchestraMachineSlot[]; mode?: string } & OrchestraLimits;
  };
  /** What parts that are over still hold on their machines, and why. */
  'route.kept': { params: NoParams; reply: { items: OrchestraCloudKept[] } };
  /** Whether the origin of the project at 'folder' answers. Asked, never pushed to. */
  'route.ready': { params: { folder: string }; reply: { github: boolean } };
  /** Where new parts run, of 'id' or of every conductor that did not say: "", "home" or "cloud". */
  'route.mode': { params: { id?: string; mode: string }; reply: null };
  'route.switch': { params: OrchestraMachineSlot; reply: null };
  'route.limits': { params: OrchestraLimits; reply: null };
  /** The user said yes to the plan. */
  'machines.give': { params: { planId: string }; reply: null };
  'library.list': {
    /** 'id': also what the conductor's project has. */
    params: { id?: string; query?: string; after?: string };
    reply: OrchestraPage<OrchestraLibraryItem>;
  };
  'library.read': { params: { itemId: string }; reply: { text: string; truncated: boolean } };
  /** 'ready' is false without a key; the key itself never leaves the server. */
  'voice.state': { params: NoParams; reply: { ready: boolean; note?: string } };
  /** 'mime' as the recorder names it. */
  'voice.write': { params: { upload: string; mime: string }; reply: { text: string } };
  'share.start': { params: { id: string; minutes: number }; reply: OrchestraShare };
  'share.end': { params: { id: string }; reply: null };
  /**
   * Newest first. With 'id' what this conductor and all below it ran, else everybody; 'owner' is one
   * of them. Every word of 'words' must be in the command or its output.
   */
  'trace.list': {
    params: { id?: string; owner?: string; words?: string; failed?: boolean; after?: string };
    reply: OrchestraPage<OrchestraTraceLine>;
  };
  /** `cut`: bytes left out of the middle, which is said there too. */
  'trace.read': { params: { id: string }; reply: { output: string; cut?: number } };
  /** The values of the options, or the user's own words. Answers exactly this one. */
  'desk.answer': { params: { id: string; values: string[] }; reply: null };
  /** Asks the asker about it; the item stays until it is answered or asked anew. */
  'desk.back': { params: { id: string; text: string }; reply: null };
  'desk.later': { params: { id: string; on: boolean }; reply: null };
  'desktop.state': { params: NoParams; reply: OrchestraDesktop };
  /** No 'folder': the user changed their mind. */
  'desktop.pickFolder': { params: NoParams; reply: { folder?: string } };
  'desktop.startWithSystem': { params: { on: boolean }; reply: null };
  /** The path goes into the text of the message; the program opens the file itself. */
  'desktop.saveImage': { params: { upload: string; mime: string }; reply: { path: string } };
  'defaults.read': { params: NoParams; reply: OrchestraDefaults };
  'defaults.write': { params: OrchestraDefaults; reply: null };
  /** What git says is there now; nothing is removed. */
  'tidy.list': { params: NoParams; reply: { items: OrchestraLeftover[]; trouble?: string } };
  /** Each path is checked again right before it is removed; never forced. */
  'tidy.remove': {
    params: { paths: string[] };
    reply: { removed: string[]; kept: { path: string; reason: string }[] };
  };
  /**
   * The workers of project 'id', or of all, that are done, merged and clean. Only with 'go' they are
   * removed, each looked at again; 'kept' says why the others stay.
   */
  'tidy.crew': {
    params: { id?: string; go: boolean };
    reply: {
      gone: { id: string; name: string }[];
      kept: { id: string; name: string; reason: string }[];
    };
  };
  /** Claude Code sessions left open and quiet for long; nothing is closed. */
  'tidy.sessions': { params: NoParams; reply: { items: OrchestraQuietSession[] } };
  /** Each is looked at again; one that works, asks or runs a command stays. */
  'tidy.sleep': {
    params: { sessionIds: string[] };
    reply: { slept: string[]; kept: { sessionId: string; reason: string }[] };
  };
}

/** Every topic of a feature: what 'open' takes, and what each 'push' brings. */
export interface OrchestraTopics {
  changes: { params: { id: string; jobId: string }; push: OrchestraChanges };
  /** Counted while a page looks, for work that moves; a job without changes is not listed. */
  'changes.totals': { params: NoParams; push: { jobs: OrchestraJobTotal[] } };
  usage: { params: NoParams; push: OrchestraUsage };
  terminal: { params: { terminalId: string }; push: OrchestraTerminalPush };
  machines: { params: NoParams; push: OrchestraMachines };
  /** Follows the parts on other machines while somebody looks; pushes the switches and limits. */
  route: {
    params: NoParams;
    push: { machines: OrchestraMachineSlot[]; mode?: string } & OrchestraLimits;
  };
  /** 'null': this conductor's work is not on a machine. */
  'machines.work': { params: { id: string }; push: OrchestraMachineWork | null };
  share: { params: { id: string }; push: OrchestraShare };
  /** Everything that waits for the user, oldest first, what was put off last. */
  desk: { params: NoParams; push: { items: OrchestraDeskItem[] } };
}

type NoParams = Record<string, never>;

export type OrchestraFeatureMessage = { commandId: string } & (
  | {
      [K in keyof OrchestraRequests]: { type: K; params: OrchestraRequests[K]['params'] };
    }[keyof OrchestraRequests]
  | {
      [K in keyof OrchestraTopics]: {
        type: 'open';
        topic: K;
        params: OrchestraTopics[K]['params'];
      };
    }[keyof OrchestraTopics]
  | { type: 'close'; open: string }
  /** The next bytes of an upload, base64; each frame waits for the 'ack' of the one before. */
  | { type: 'upload'; uploadId: string; data: string }
);
