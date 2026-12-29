/**
 * factory: all the work as bands of parts in five stages, every open question with what waits for
 * it, and all that is known of one part. Pure and DOM-free.
 */

import type {
  Orchestra,
  OrchestraAsk,
  OrchestraJob,
  OrchestraMachineSlot,
  OrchestraPlanPart,
  OrchestraProof,
} from '../../../../core/src/orchestra.js';
import type { DeskEntry } from './deskQueue.js';
import { reasonOf } from './jobWords.js';
import { loadOf, machineRows } from './machines.js';
import { pushesOf, sameAsked } from './needs.js';
import { givenTo, machineOf, markOf, type Tally, tally, type Task, taskGroups } from './tasks.js';

/** In the order work goes through them. */
export const STAGES = ['wait', 'work', 'join', 'review', 'done'] as const;
export type Stage = (typeof STAGES)[number];

/** One part, by the conductor that gave it. */
export interface PartRef {
  id: string;
  jobId: string;
}

export const partKey = ({ id, jobId }: PartRef) => `${id}:${jobId}`;

export interface Card {
  key: string;
  ref: PartRef;
  task: Task;
  /** Who has it, why it waits or how it ended; nobody is named before it was given to somebody. */
  note: string;
  /** The plan it belongs to waits for the user. */
  planned: boolean;
}

export interface Band extends Tally {
  id: string;
  name: string;
  goal?: string;
  stages: Record<Stage, Card[]>;
  /** Dropped, or done again since: no part of the whole. */
  spare: Task[];
  /** Open questions of its conductor and of all who work for it. */
  asks: number;
}

export interface Question {
  entry: DeskEntry;
  /** The parts whose worker asks. */
  asking: PartRef[];
  /** Titles of the parts that wait for the answer: those that ask, then those that follow them. */
  holds: string[];
}

export interface Questions {
  open: Question[];
  /** Put off, or asked back and not answered yet: they do not need the user now. */
  quiet: Question[];
}

const isOver = ({ state }: OrchestraJob) => ['done', 'failed', 'stopped'].includes(state);
const isOn = ({ state }: OrchestraJob) => state === 'run' || state === 'ask';

const JOIN =
  /^(?:ghép|gộp|hợp nhất|merge|(?:chạy (?:(?:cả|trọn|toàn bộ|lại) )?)?(?:test|kiểm thử))(?![\p{L}\p{N}])/iu;
const REVIEW = /^(?:soát|rà soát|review)(?![\p{L}\p{N}])/iu;
/** A title may begin with whom it is for. */
const NAMED = /^[^:]{1,40}:\s*/;

/** The wire has no stage: the word a title begins with tells it, else how the part stands. */
function stageOf({ title, state }: Task): Stage {
  if (state === 'done') return 'done';
  const words = title.normalize('NFC').trim();
  const heads = [words, words.replace(NAMED, '')];
  if (heads.some((head) => JOIN.test(head))) return 'join';
  if (heads.some((head) => REVIEW.test(head))) return 'review';
  return state === 'wait' ? 'wait' : 'work';
}

const isPlanned = (one: Orchestra, { id, state }: OrchestraJob) =>
  state === 'wait' && (one.plan?.parts.some(({ jobId }) => jobId === id) ?? false);

/** The conductors with the parts of a waiting plan among their jobs, also those not there yet. */
function withPlans(orchestras: readonly Orchestra[]): Orchestra[] {
  return orchestras.map((one) => {
    const there = new Set(one.jobs.map(({ id }) => id));
    const more = (one.plan?.parts ?? []).filter(({ jobId }) => !there.has(jobId));
    if (more.length === 0) return one;
    const jobs = more.map(({ jobId, title, after, to }): OrchestraJob => {
      return { id: jobId, title, after, state: 'wait', tail: [], ...(to ? { to } : {}) };
    });
    return { ...one, jobs: [...one.jobs, ...jobs] };
  });
}

/**
 * Whether the project that was given this shows it in its own band. What it has not taken up, and a
 * failure it does not show, stay with the one who gave it.
 */
function isShownBelow(
  job: OrchestraJob,
  project: Orchestra | undefined,
  tasks: readonly Task[],
): boolean {
  if (!project || project.role === 'worker' || job.state === 'wait') return false;
  const since = job.startedAt ?? 0;
  // What was there before may be of an earlier piece of work, also when it is still open.
  const taken = project.jobs.filter(
    ({ startedAt }) => startedAt !== undefined && startedAt >= since,
  );
  if (job.state !== 'failed') return taken.length > 0;
  const spare = new Set(tasks.filter((task) => task.spare).map(({ jobId }) => jobId));
  return taken.some(({ id, state }) => state === 'failed' && !spare.has(id));
}

/** What needs the user first, then what runs, then the rest. */
const rankOf = ({ asks, asking, running }: Band) => (asks + asking > 0 ? 0 : running > 0 ? 1 : 2);

/** The work of every conductor that gave any, no piece of it twice. */
export function bandsOf(
  orchestras: readonly Orchestra[],
  { open }: Questions,
  now?: number,
): Band[] {
  const all = withPlans(orchestras);
  const byId = new Map(all.map((one) => [one.id, one]));
  const groups = taskGroups(all, { now });
  const tasksOf = new Map(groups.map((group) => [group.id, group.tasks]));
  const bands = groups.flatMap(({ id, name, tasks }): Band[] => {
    const one = byId.get(id)!;
    const jobs = new Map(one.jobs.map((job) => [job.id, job]));
    const own = tasks.filter(({ jobId }) => {
      const job = jobs.get(jobId)!;
      const to = job.to ?? '';
      return !isShownBelow(job, byId.get(to), tasksOf.get(to) ?? []);
    });
    if (own.length === 0) return [];
    const stages: Band['stages'] = { wait: [], work: [], join: [], review: [], done: [] };
    for (const task of own) {
      if (task.spare) continue;
      const ref = { id, jobId: task.jobId };
      const job = jobs.get(task.jobId)!;
      const planned = isPlanned(one, job);
      const nobody = task.state === 'wait' && !byId.has(job.to ?? '');
      const note = nobody ? task.note.replace(`${task.who} · `, '') : task.note;
      stages[stageOf(task)].push({ key: partKey(ref), ref, task, note, planned });
    }
    const endOf = ({ ref }: Card) => jobs.get(ref.jobId)?.endedAt ?? 0;
    stages.done.sort((a, b) => endOf(b) - endOf(a));
    const isOfBand = ({ owner }: DeskEntry) =>
      owner === id || (byId.get(owner)?.role === 'worker' && byId.get(owner)?.parent === id);
    const asks = open.filter(({ entry }) => [entry, ...(entry.also ?? [])].some(isOfBand)).length;
    const spare = own.filter((task) => task.spare);
    return [{ ...tally(own), id, name, goal: one.plan?.goal, stages, spare, asks }];
  });
  return bands.sort((a, b) => rankOf(a) - rankOf(b));
}

/** The parts a question comes from: the one that asks, or the one its worker was given. */
function askingParts({ owner, jobId }: DeskEntry, all: readonly Orchestra[]): PartRef[] {
  const given = all.flatMap((one) =>
    one.jobs
      .filter((job) => job.to === owner && isOn(job))
      .map((job) => ({ id: one.id, jobId: job.id })),
  );
  const isWorker = all.find((one) => one.id === owner)?.role === 'worker';
  if (jobId === undefined || (isWorker && given.length > 0)) return given;
  return [{ id: owner, jobId }];
}

/** Titles of these parts and of all open ones that follow them, however far. */
function heldTitles(asking: readonly PartRef[], all: readonly Orchestra[]): string[] {
  const held = new Map<string, string>();
  const hold = (one: Orchestra, job: OrchestraJob) => {
    const key = partKey({ id: one.id, jobId: job.id });
    if (held.has(key)) return;
    held.set(key, job.title);
    for (const next of one.jobs) if (next.after.includes(job.id) && !isOver(next)) hold(one, next);
  };
  for (const { id, jobId } of asking) {
    const one = all.find((other) => other.id === id);
    const job = one?.jobs.find((other) => other.id === jobId);
    if (one && job) hold(one, job);
  }
  return [...held.values()];
}

/** The questions as the wire has them, for a link without a desk. When they were asked is unknown. */
function wireEntries(orchestras: readonly Orchestra[]): DeskEntry[] {
  const asked = orchestras.flatMap((one): DeskEntry[] => {
    const above = one.role === 'worker' && orchestras.find(({ id }) => id === one.parent);
    const about = {
      owner: one.id,
      who: one.name,
      project: above ? above.name : one.name,
      since: 0,
    };
    const of = (ask: OrchestraAsk): DeskEntry => ({ ...ask, ...about, id: `${one.id}/${ask.id}` });
    const plan = one.plan && {
      ...about,
      id: `${one.id}/${one.plan.planId}`,
      kind: 'plan' as const,
      text: `Kế hoạch ${one.plan.parts.length} phần chờ duyệt`,
      options: [],
      multi: false,
    };
    const jobs = one.jobs.flatMap(({ id, title, ask }) =>
      ask ? [{ ...of(ask), jobId: id, who: `${one.name} › ${title}` }] : [],
    );
    return [...(one.ask ? [of(one.ask)] : []), ...(plan ? [plan] : []), ...jobs];
  });
  return sameAsked([...asked, ...pushesOf(orchestras)]);
}

/** Every open question with what waits for it; without `entries`, as the wire has them. */
export function questionsOf(
  orchestras: readonly Orchestra[],
  entries: readonly DeskEntry[] | undefined,
): Questions {
  const all = withPlans(orchestras);
  const planned = ({ kind, owner }: DeskEntry): PartRef[] => {
    const parts = kind === 'plan' ? all.find(({ id }) => id === owner)?.plan?.parts : undefined;
    return (parts ?? []).map(({ jobId }) => ({ id: owner, jobId }));
  };
  const joined = (entries ?? wireEntries(orchestras)).map((entry): Question => {
    const everyone = [entry, ...(entry.also ?? [])];
    const asking = everyone.flatMap((one) => askingParts(one, all));
    const holds = heldTitles([...asking, ...everyone.flatMap(planned)], all);
    return { entry, asking, holds };
  });
  const isQuiet = ({ entry }: Question) => entry.later === true || entry.askedBack !== undefined;
  return { open: joined.filter((one) => !isQuiet(one)), quiet: joined.filter(isQuiet) };
}

export interface MachineLine {
  name: string;
  on: boolean;
  load: string;
}

/** The machines as the server named them; none while it has not. */
export function machinesOf(
  slots: readonly OrchestraMachineSlot[],
  orchestras: readonly Orchestra[],
): MachineLine[] {
  return machineRows(slots, orchestras).map(({ slot: { machine, on, limit }, running }) => {
    const load = loadOf(on, running, limit);
    return { name: machine || 'Máy này', on, load: on ? `đang chạy ${load}` : load };
  });
}

/** Where each part stands now. */
export const stagesOf = (bands: readonly Band[]): Map<string, Stage> =>
  new Map(
    bands.flatMap(({ stages }) =>
      STAGES.flatMap((stage) => stages[stage].map(({ key }) => [key, stage] as const)),
    ),
  );

/** The parts that became done since `was`, each with the stage it left. */
export function movedToDone(
  was: ReadonlyMap<string, Stage>,
  now: ReadonlyMap<string, Stage>,
): Map<string, Stage> {
  const moved = new Map<string, Stage>();
  for (const [key, stage] of now) {
    const before = was.get(key);
    if (stage === 'done' && before !== undefined && before !== 'done') moved.set(key, before);
  }
  return moved;
}

/** All that is known of one part; what is not known is left out. */
export interface PartDetail {
  ref: PartRef;
  project: string;
  job: OrchestraJob;
  task: Task;
  planned: boolean;
  /** The server has it as a job: it can be written to and looked at. */
  given: boolean;
  brief?: string;
  doneWhen?: string;
  /** Files it says it will change. */
  files: string[];
  checks: string[];
  /** Newest first. */
  proofs: OrchestraProof[];
  folder?: string;
  /** `''` for this computer. */
  machine?: string;
  /** Its worker, while it is there. */
  worker?: Orchestra;
  who?: string;
  /** What its worker does now, which may be another part. */
  stands?: string;
  model?: string;
  /** Titles of the open parts it follows. */
  follows: string[];
  /** Why it failed. */
  reason?: string;
  lastWords?: string;
  question?: Question;
}

/** The last thing said about the part: its report, else its worker's words while it ran. */
function lastWordsOf(job: OrchestraJob, worker: Orchestra | undefined): string | undefined {
  if (job.report) return job.report;
  const { startedAt, endedAt = Infinity } = job;
  const said =
    startedAt === undefined
      ? undefined
      : [...(worker?.chat ?? [])]
          .reverse()
          .find((line) => line.kind === 'text' && line.at >= startedAt && line.at <= endedAt);
  return (said?.kind === 'text' && said.text) || job.tail.join('\n') || undefined;
}

const checksOf = (job: OrchestraJob, part: OrchestraPlanPart | undefined): string[] => {
  if (part?.check) return [part.check];
  return [...new Set((job.proofs ?? []).flatMap(({ command }) => command ?? []))];
};

export function detailOf(
  orchestras: readonly Orchestra[],
  ref: PartRef,
  { open, quiet }: Questions,
  now?: number,
): PartDetail | undefined {
  const all = withPlans(orchestras);
  const one = all.find(({ id }) => id === ref.id);
  const job = one?.jobs.find(({ id }) => id === ref.jobId);
  const group = taskGroups(all, { now }).find(({ id }) => id === ref.id);
  const task = group?.tasks.find(({ jobId }) => jobId === ref.jobId);
  if (!one || !job || !task) return undefined;
  const part = one.plan?.parts.find(({ jobId }) => jobId === ref.jobId);
  const worker = all.find(({ id }) => id === job.to);
  const begun = job.startedAt !== undefined || isOn(job);
  // What the worker sent to a machine says where it is only while this part runs.
  const machine = isOn(job) ? machineOf(job, worker) : (job.machine ?? worker?.machine);
  return {
    ref,
    project: one.name,
    job,
    task,
    planned: isPlanned(one, job),
    given: orchestras.some(({ id, jobs }) => id === ref.id && jobs.some((j) => j.id === job.id)),
    brief: job.task ?? part?.task,
    doneWhen: part?.done,
    files: part?.files ?? [],
    checks: checksOf(job, part),
    proofs: [...(job.proofs ?? [])].reverse(),
    folder: job.folder ?? worker?.folder,
    machine: machine ?? (begun ? '' : undefined),
    worker,
    who: worker || begun ? task.who : undefined,
    stands: worker && markOf(worker, givenTo(orchestras, worker.id)).words,
    model: job.model ?? worker?.model,
    follows: isOver(job)
      ? []
      : one.jobs.filter((b) => job.after.includes(b.id) && !isOver(b)).map((b) => b.title),
    reason: job.state === 'failed' && job.error ? reasonOf(job.error) : undefined,
    lastWords: lastWordsOf(job, worker),
    question: [...open, ...quiet].find(({ asking }) =>
      asking.some((asked) => partKey(asked) === partKey(ref)),
    ),
  };
}
