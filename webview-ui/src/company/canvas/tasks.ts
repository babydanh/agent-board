/**
 * tasks: who has which piece of work and how far it is, for the list beside the canvas, the lists in
 * the terminals and the mark on each of them. Pure and DOM-free.
 */

import type { JobState, Orchestra, OrchestraJob } from '../../../../core/src/orchestra.js';
import { conductorFaceId } from './canvasModel.js';
import { childName } from './childName.js';
import { reasonOf } from './jobWords.js';
import { plain } from './plain.js';

/** `rest`: it has nothing to do. */
export type MarkState = JobState | 'rest';

export interface Mark {
  state: MarkState;
  words: string;
}

interface Step {
  text: string;
  state: JobState;
}

export interface Task {
  jobId: string;
  title: string;
  state: JobState;
  /** Who has it, and why it waits, since when it runs or when it was over. */
  note: string;
  /** The cloud machine it runs on, `''` for this computer; without it, nobody is at it now. */
  machine?: string;
  /** The tile of who has it. */
  at: string;
  /** When it was given, or over when who had it is gone: where the talk goes on about it. */
  since?: number;
  /** What who has it marked, then the subagents it started for it. */
  steps: Step[];
  /** Of what it marked itself. */
  done: number;
  total: number;
  /** Who has it. */
  who: string;
  /** For what it waits: parts with one `key` are said together. */
  hold?: { key: string; words: string };
  /** How long it runs, and since when its worker showed nothing new. */
  ran?: string;
  quiet?: string;
  /** How many of this title are open, when more than one. */
  twins?: number;
  /** Stopped, or failed and given again: it is no part of the whole. */
  spare?: boolean;
  /** It came since the user last looked. */
  isNew?: boolean;
}

/** How far the whole is, what moves and what waits. */
export interface Tally {
  done: number;
  total: number;
  running: number;
  waiting: number;
  asking: number;
  failed: number;
  /**
   * New and not done: kept out of `total`, so that adding work does not take the bar back. None
   * when all that is older is done: the bar would be full with work still to do.
   */
  added: number;
  /** Open parts whose title is open more than once. */
  doubled: number;
}

export interface TaskGroup extends Tally {
  id: string;
  name: string;
  tasks: Task[];
}

/** Parts put together: they wait for one and the same thing, or are over and were left. */
export interface Held {
  key: string;
  state: 'wait' | 'stopped';
  words: string;
  tasks: Task[];
}

/** What the page knows that the wire does not say. */
export interface Seeing {
  /** The time, for how long things take; without it, nothing is said of that. */
  now?: number;
  /** The new parts, as "conductor:job". */
  added?: ReadonlySet<string>;
}

/** The work a worker was given: what it is on, else what comes next, else what it did last. */
export interface Given {
  now?: OrchestraJob;
  next?: OrchestraJob;
  last?: OrchestraJob;
}

/** What needs the user stands first, then what goes on: what failed may have long been made good. */
const ORDER: readonly JobState[] = ['ask', 'run', 'wait', 'failed', 'stopped', 'done'];

const isOver = ({ state }: OrchestraJob) => ['done', 'failed', 'stopped'].includes(state);
const isOn = ({ state }: OrchestraJob) => state === 'run' || state === 'ask';
const asks = (one: Orchestra | undefined) => one?.ask !== undefined || one?.state === 'asking';
export const countDone = (all: readonly { state: JobState }[]) =>
  all.filter((one) => one.state === 'done').length;

export const clock = (at: number) =>
  new Date(at).toLocaleTimeString('vi-VN', { hour: '2-digit', minute: '2-digit' });

const MINUTE_MS = 60_000;
/** Silent for this long is worth a mark. */
const QUIET_MS = 15 * MINUTE_MS;
/** The part it follows is not over yet. */
const AFTER = { key: 'after', words: 'chờ phần trước xong' };
const NO_PROGRAM = 'chờ chỗ chạy';
/** As the engine says it of a plan that was not let run. */
const NOT_PRESSED = 'chờ người dùng bấm Chạy';

/** What the app says it waits for, as words that begin with "chờ". */
function phrase(waits: string): string {
  if (waits.startsWith('máy đang chạy ')) return waits.replace('máy đang chạy ', 'chờ máy: ');
  return waits.startsWith('chờ ') ? waits : `chờ: ${waits}`;
}

/** One group for one kind of reason, whichever work is in the way now: its list then stays open. */
function kindOf(waits: string): string {
  if (/^(máy đang chạy )?việc nặng «/.test(waits)) return 'heavy';
  return /^(.*?) đang làm «/.exec(waits)?.[0] ?? waits;
}

/** Why a part waits: what its own line says, and what parts with the same reason say together. */
function whyItWaits(job: OrchestraJob, jobs: readonly OrchestraJob[], who: string) {
  const after = jobs.find((one) => job.after.includes(one.id) && !isOver(one));
  if (after && job.waits !== NOT_PRESSED) return { said: `sau: ${after.title}`, hold: AFTER };
  const busy = jobs.find(
    (one) => one !== job && one.to !== undefined && one.to === job.to && isOn(one),
  );
  const free = job.machine === undefined ? 'chờ lượt' : `chờ chỗ ở ${job.machine}`;
  const waits = job.waits ?? (busy ? `${who} đang làm «${busy.title}»` : free);
  return {
    said: busy ? `sau: ${busy.title}` : (job.waits ?? free),
    hold: { key: kindOf(waits), words: phrase(waits) },
  };
}

function about(job: OrchestraJob): string | undefined {
  if (job.state === 'failed') return job.error ? reasonOf(job.error) : 'hỏng';
  if (job.state === 'stopped') return 'đã dừng';
  if (job.state === 'done')
    return job.endedAt === undefined ? undefined : `xong ${clock(job.endedAt)}`;
  return job.startedAt === undefined ? undefined : `từ ${clock(job.startedAt)}`;
}

/** A subagent of who has the work, with the last line of what it brought. */
function childStep(job: OrchestraJob): Step {
  const brought = job.state === 'done' ? job.tail.at(-1) : undefined;
  return {
    text: `Con: ${job.title}${brought === undefined ? '' : `, ${plain(brought)}`}`,
    state: job.state,
  };
}

/** The cloud machine that has the work: its own, that of who has it, or of what they sent there. */
export const machineOf = (job: OrchestraJob | undefined, worker: Orchestra | undefined) =>
  job?.machine ??
  worker?.machine ??
  worker?.jobs.find((one) => isOn(one) && one.machine !== undefined)?.machine;

/** "23 phút", "1 giờ 5 phút"; nothing under a minute. */
function spanOf(ms: number): string | undefined {
  const minutes = Math.floor(ms / MINUTE_MS);
  if (minutes < 1) return undefined;
  const hours = Math.floor(minutes / 60);
  return hours === 0 ? `${minutes} phút` : `${hours} giờ ${minutes % 60} phút`;
}

/** The last time the worker showed anything, when the page can tell. */
function lastSign(job: OrchestraJob, worker: Orchestra): number | undefined {
  // A subagent of its own, or its own terminal, shows nothing here.
  if (worker.screen || asks(worker) || worker.jobs.some(isOn)) return undefined;
  const times = [job.startedAt, ...(worker.steps ?? []), ...worker.chat, ...(job.proofs ?? [])];
  return Math.max(0, ...times.map((one) => (typeof one === 'number' ? one : (one?.at ?? 0))));
}

/** How long a running part is at it, and how long its worker is silent. */
export function clocksOf(
  job: OrchestraJob,
  worker: Orchestra | undefined,
  now: number | undefined,
): Pick<Task, 'ran' | 'quiet'> {
  if (now === undefined || job.state !== 'run') return {};
  const ran = job.startedAt === undefined ? undefined : spanOf(now - job.startedAt);
  const sign = worker && lastSign(job, worker);
  const silent = sign ? now - sign : 0;
  return { ran, quiet: silent < QUIET_MS ? undefined : `im ${spanOf(silent)}` };
}

/** The same two in one line, for the tile of who has the part. */
export function timingOf(
  job: OrchestraJob | undefined,
  worker: Orchestra,
  now: number,
): string | undefined {
  const { ran, quiet } = job ? clocksOf(job, worker, now) : {};
  return [ran, quiet].filter(Boolean).join(' · ') || undefined;
}

function taskOf(
  job: OrchestraJob,
  giver: Orchestra,
  worker: Orchestra | undefined,
  { now, added }: Seeing,
): Task {
  const own = job.steps ?? [];
  const since = job.startedAt ?? 0;
  const children = isOn(job)
    ? (worker?.jobs ?? []).filter(
        (one) => one.to === undefined && (one.startedAt ?? since) >= since,
      )
    : [];
  const who = worker?.name ?? childName(giver.id, job.id);
  const state = job.state === 'run' && asks(worker) ? 'ask' : job.state;
  const why = state === 'wait' ? whyItWaits(job, giver.jobs, who) : undefined;
  return {
    jobId: job.id,
    title: job.title,
    state,
    who,
    note: [who, why ? why.said : about(job)].filter(Boolean).join(' · '),
    hold: why?.hold,
    ...clocksOf(job, worker, now),
    isNew: added?.has(`${giver.id}:${job.id}`),
    machine: isOn(job) ? (machineOf(job, worker) ?? '') : job.machine,
    at: worker ? conductorFaceId(worker.id) : conductorFaceId(giver.id, job.id),
    since: worker ? job.startedAt : job.endedAt,
    steps: [...own, ...children.map(childStep)],
    done: countDone(own),
    total: own.length,
  };
}

const sameWork = (title: string) => title.trim().toLocaleLowerCase('vi');
const isOpen = ({ state }: Pick<Task, 'state'>) =>
  state === 'run' || state === 'ask' || state === 'wait';

/** What was dropped, or done again since. */
const OLD = { key: 'old', words: 'đã bỏ hoặc làm lại' };

/** Marks what is open twice, and what does not belong to the whole. `tasks` as they were given. */
function weigh(tasks: Task[]): Task[] {
  const open = new Map<string, number>();
  /** Where the last part of this title stands that makes good what failed before it. */
  const again = new Map<string, number>();
  tasks.forEach((task, at) => {
    const key = sameWork(task.title);
    if (isOpen(task)) open.set(key, (open.get(key) ?? 0) + 1);
    if (isOpen(task) || task.state === 'done') again.set(key, at);
  });
  return tasks.map((task, at) => {
    const key = sameWork(task.title);
    const twins = isOpen(task) ? open.get(key)! : 1;
    const spare =
      task.state === 'stopped' || (task.state === 'failed' && (again.get(key) ?? -1) > at);
    return {
      ...task,
      twins: twins > 1 ? twins : undefined,
      spare,
      hold: spare ? OLD : task.hold,
    };
  });
}

export function tally(tasks: readonly Task[]): Tally {
  const counted = tasks.filter((task) => !task.spare);
  const older = counted.some((task) => !task.isNew && task.state !== 'done');
  const fresh = older ? counted.filter((task) => task.isNew && task.state !== 'done') : [];
  const of = (state: JobState) => counted.filter((task) => task.state === state).length;
  return {
    done: of('done'),
    total: counted.length - fresh.length,
    running: of('run'),
    waiting: of('wait'),
    asking: of('ask'),
    failed: of('failed'),
    added: fresh.length,
    doubled: tasks.filter((task) => task.twins).length,
  };
}

/** What moves and waits, in the few words that stand beside done/total. */
export function headWords({ running, asking, waiting, failed, added }: Tally): string {
  const said: [number, (n: number) => string][] = [
    [asking, (n) => `${n} cần bạn`],
    [running, (n) => `${n} chạy`],
    [waiting, (n) => `${n} chờ`],
    [failed, (n) => `${n} hỏng`],
    [added, (n) => `+${n} mới`],
  ];
  return said
    .filter(([n]) => n > 0)
    .map(([n, words]) => words(n))
    .join(' · ');
}

/** For a card with room for one short line: how far, what runs, what waits. */
export function progressWords(whole: Tally): string {
  const moves = headWords({ ...whole, asking: 0, failed: 0 });
  return [`${whole.done}/${whole.total}`, moves].filter(Boolean).join(' · ');
}

/** The list with parts that wait for one thing, or were left, put together, where the first of them stood. */
export function heldBy(tasks: readonly Task[]): (Task | Held)[] {
  const groups = new Map<string, Held>();
  for (const task of tasks) {
    if (!task.hold) continue;
    const state = task.spare ? 'stopped' : 'wait';
    const held = groups.get(task.hold.key) ?? { ...task.hold, state, tasks: [] };
    held.tasks.push(task);
    groups.set(task.hold.key, held);
  }
  return tasks.flatMap<Task | Held>((task) => {
    const held = task.hold && groups.get(task.hold.key);
    if (!held || held.tasks.length < 2) return [task];
    return held.tasks[0] === task ? [held] : [];
  });
}

/**
 * The newest `most` of a talk, or more: all from the line that came at `since`, which is `given`.
 */
export function linesFrom<T extends { at: number }>(
  talk: readonly T[],
  most: number,
  since?: number,
) {
  const newest = Math.max(0, talk.length - most);
  const at = since === undefined ? -1 : talk.findIndex((one) => one.at >= since);
  return at < 0
    ? { lines: talk.slice(newest), given: undefined }
    : { lines: talk.slice(Math.min(at, newest)), given: talk[at] };
}

/** What needs the user first, what is over last. */
export const inOrder = <T extends { state: JobState }>(all: readonly T[]): T[] =>
  [...all].sort((a, b) => ORDER.indexOf(a.state) - ORDER.indexOf(b.state));

/**
 * The conductors with every part whose worker has no program yet as one that waits: nothing of it
 * runs. The same array when there is none.
 */
export function unplaced(orchestras: readonly Orchestra[]): readonly Orchestra[] {
  const queued = new Set(orchestras.filter((one) => one.queued && !asks(one)).map(({ id }) => id));
  const stuck = (job: OrchestraJob) => job.state === 'run' && queued.has(job.to ?? '');
  if (!orchestras.some((one) => one.jobs.some(stuck))) return orchestras;
  return orchestras.map((one) => {
    if (!one.jobs.some(stuck)) return one;
    const jobs = one.jobs.map((job): OrchestraJob => {
      if (!stuck(job)) return job;
      return { ...job, state: 'wait', waits: job.waits ?? NO_PROGRAM };
    });
    return { ...one, jobs };
  });
}

/** The work each conductor gave, what needs the user first and what is over last. */
export function taskGroups(orchestras: readonly Orchestra[], seeing: Seeing = {}): TaskGroup[] {
  const placed = unplaced(orchestras);
  const byId = new Map(placed.map((one) => [one.id, one]));
  return placed
    .filter((one) => one.role !== 'worker' && one.jobs.length > 0)
    .map((one) => {
      const given = one.jobs.map((job) => taskOf(job, one, byId.get(job.to ?? ''), seeing));
      const tasks = inOrder(weigh(given));
      return { id: one.id, name: one.name, ...tally(tasks), tasks };
    });
}

/** What `id` was given by the one above it. */
export function givenTo(orchestras: readonly Orchestra[], id: string): Given | undefined {
  const parent = orchestras.find((one) => one.id === id)?.parent;
  const jobs = orchestras.find((one) => one.id === parent)?.jobs.filter((job) => job.to === id);
  if (!jobs?.length) return undefined;
  const over = jobs.filter(isOver).sort((a, b) => (b.endedAt ?? 0) - (a.endedAt ?? 0));
  return {
    now: jobs.find(isOn),
    next: jobs.find((job) => job.state === 'wait'),
    last: over[0],
  };
}

const steps = (job: OrchestraJob | undefined) =>
  job?.steps?.length ? ` ${countDone(job.steps)}/${job.steps.length}` : '';

const JOB_WORDS: Readonly<Record<JobState, string>> = {
  ask: 'Cần bạn',
  failed: 'Hỏng',
  run: 'Đang làm',
  wait: 'Chờ',
  stopped: 'Đã dừng',
  done: 'Xong',
};
export const wordsOf = (state: JobState) => JOB_WORDS[state];

/** What stands in the bar of a terminal: an icon and a word or two. */
export function markOf(one: Orchestra, given: Given | undefined, job?: OrchestraJob): Mark {
  if (job) return { state: job.state, words: JOB_WORDS[job.state] };
  if (asks(one) || one.plan) return { state: 'ask', words: JOB_WORDS.ask };
  if (one.state === 'error' || one.state === 'signed_out')
    return { state: 'failed', words: JOB_WORDS.failed };
  if (one.state === 'running')
    return { state: 'run', words: `${JOB_WORDS.run}${steps(given?.now)}` };
  if (one.queued) return { state: 'wait', words: 'Chờ lượt' };
  if (one.role !== 'worker' && one.jobs.some(isOn)) return { state: 'run', words: 'Chờ thợ' };
  if (one.role === 'worker' && given?.next) return { state: 'wait', words: JOB_WORDS.wait };
  const off = one.asleep === true;
  const last = one.role === 'worker' ? given?.last?.state : undefined;
  if (last === 'failed') return { state: 'failed', words: JOB_WORDS.failed };
  if (last !== undefined)
    return { state: last, words: off && last === 'done' ? 'Xong' : JOB_WORDS[last] };
  if (one.role === 'worker') return { state: 'rest', words: 'Chưa có việc' };
  return { state: 'rest', words: off ? 'Đang ngủ' : 'Rảnh' };
}
