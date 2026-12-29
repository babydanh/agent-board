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
}

export interface TaskGroup {
  id: string;
  name: string;
  done: number;
  total: number;
  tasks: Task[];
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

function whyItWaits(job: OrchestraJob, jobs: readonly OrchestraJob[]): string {
  const before =
    jobs.find((one) => job.after.includes(one.id) && !isOver(one)) ??
    jobs.find((one) => one !== job && one.to !== undefined && one.to === job.to && isOn(one));
  if (before) return `sau: ${before.title}`;
  if (job.waits) return job.waits;
  return job.machine === undefined ? 'chờ lượt' : `chờ chỗ ở ${job.machine}`;
}

function about(job: OrchestraJob, jobs: readonly OrchestraJob[]): string | undefined {
  if (job.state === 'wait') return whyItWaits(job, jobs);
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

function taskOf(job: OrchestraJob, giver: Orchestra, worker: Orchestra | undefined): Task {
  const own = job.steps ?? [];
  const since = job.startedAt ?? 0;
  const children = isOn(job)
    ? (worker?.jobs ?? []).filter(
        (one) => one.to === undefined && (one.startedAt ?? since) >= since,
      )
    : [];
  const who = worker?.name ?? childName(giver.id, job.id);
  return {
    jobId: job.id,
    title: job.title,
    state: job.state === 'run' && asks(worker) ? 'ask' : job.state,
    note: [who, about(job, giver.jobs)].filter(Boolean).join(' · '),
    machine: isOn(job) ? (machineOf(job, worker) ?? '') : job.machine,
    at: worker ? conductorFaceId(worker.id) : conductorFaceId(giver.id, job.id),
    since: worker ? job.startedAt : job.endedAt,
    steps: [...own, ...children.map(childStep)],
    done: countDone(own),
    total: own.length,
  };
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

/** The work each conductor gave, what needs the user first and what is over last. */
export function taskGroups(orchestras: readonly Orchestra[]): TaskGroup[] {
  const byId = new Map(orchestras.map((one) => [one.id, one]));
  return orchestras
    .filter((one) => one.role !== 'worker' && one.jobs.length > 0)
    .map((one) => ({
      id: one.id,
      name: one.name,
      done: countDone(one.jobs),
      total: one.jobs.length,
      tasks: inOrder(one.jobs.map((job) => taskOf(job, one, byId.get(job.to ?? '')))),
    }));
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
