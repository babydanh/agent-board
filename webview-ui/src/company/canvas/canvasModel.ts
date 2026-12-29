/**
 * canvasModel: what the canvas shows, from the same state the lanes and the Project tree read.
 *
 * One group per Project. In it stand the agents (tree sessions, herdr panes and board sessions the
 * tree does not hold, cloud agents, conductors and their jobs), each a face with its state, model
 * and last live line, with its subagents and its open work under it. Agents at rest are folded.
 *
 * Pure and DOM-free.
 */

import { AGENT_ENGINES, agentEngineForKind } from '../../../../core/src/agentEngines.js';
import type {
  CompanySessionSummary,
  HerdrAgent,
  ProjectTreeNode,
  WorkItemAssignee,
} from '../../../../core/src/messages.js';
import type { Orchestra, OrchestraJob, OrchestraJobTotal } from '../../../../core/src/orchestra.js';
import { latestLogLine, paneActivity } from '../agentBoard.js';
import type { AgentMenuSubject } from '../agentMenu.js';
import { pendingQuestionSessionIds, sleepingName } from '../agentSidebarView.js';
import { herdrAgentLabel } from '../assigneeOptions.js';
import { laneForTaskStatus, planningPrompts } from '../boardView.js';
import type { CompanyViewState } from '../companyState.js';
import type { CompanyLaneId } from '../constants.js';
import { shortModelName } from '../drawerView.js';
import { parseCloudNodeId } from '../fleet/cloudNodes.js';
import { HERDR_TONE_LABELS, herdrToneFor } from '../herdrView.js';
import { projectMenuContext } from '../projects/projectNodeTargets.js';
import {
  buildAgentTree,
  isEndedNode,
  isIdName,
  isSelectedSession,
  parentFinder,
  type ProjectTreeBranch,
  sessionDisplayName,
  sessionFaceHue,
  type SessionFaceMood,
  sessionFaceMood,
  type SessionFaceShape,
  sessionFaceShape,
  sessionStateLabel,
  type TreeSelection,
} from '../projects/projectTreeView.js';
import { SUBAGENT_STATUS_LABELS } from '../sessionInsightView.js';
import { squadLaneFor, squadStatusLabel, visibleSquadRuns } from '../squadView.js';
import { sessionStatusLabel, taskStatusLabel } from '../statusLabels.js';
import { laneForWorkItem, statusWordVi, visibleWorkItems } from '../workItemView.js';
import { childName } from './childName.js';
import { drafts } from './conductorDrafts.js';
import { waitsFor } from './jobWords.js';
import { type Called, calledOf } from './knows.js';
import { plain } from './plain.js';

/** The chosen Project, or null once it is gone from the tree: a deleted one must not empty the canvas. */
export const shownProject = (
  id: string | null,
  nodes: readonly Pick<ProjectTreeNode, 'id'>[],
): string | null => (nodes.some((node) => node.id === id) ? id : null);

/** The group of agents whose folder no Project holds. */
export const OTHER_GROUP_ID = 'canvas:other';
const OTHER_GROUP_NAME = 'Ngoài dự án';

/** What a press on a face opens. */
export type FaceSubject =
  | { kind: 'node'; node: ProjectTreeNode; folderPath?: string }
  | { kind: 'herdr'; paneId: string }
  | { kind: 'sleeping'; paneId: string }
  | { kind: 'session'; sessionId: string }
  | { kind: 'conductor'; id: string }
  | { kind: 'job'; id: string; jobId: string };

export interface CanvasFace {
  /** Stable across renders and unique on the canvas. */
  id: string;
  subject: FaceSubject;
  name: string;
  /** A worker of whom it is known what it knows. */
  called?: Called;
  mood: SessionFaceMood;
  hue: number;
  /** The shape of its role; round when not said. */
  shape?: SessionFaceShape;
  /** The head of all the conductors. */
  head?: boolean;
  /** Its level in the tree; empty for the head, absent when there is no tree. */
  tier?: string;
  /** What its work changed: "+133 −17 · 4 file", with the worktree for one job. */
  changes?: string;
  /** Another session of a folder where a conductor directs: it works for itself. That one's name. */
  peer?: string;
  /** A project with workers: how many, and whether they are drawn. */
  branch?: { count: number; open: boolean };
  cloud: boolean;
  stateLabel: string;
  /** The model when it is known, else the program; null when neither is. */
  model: string | null;
  /** What it does right now, in one line. */
  live: string | null;
  /** `live` is its own question or error, not just the last thing it said. */
  speaks?: boolean;
  selected: boolean;
  /** A conductor's child: it is drawn as its own card. */
  job?: OrchestraJob;
  /** For whom or what a waiting child waits. */
  waits?: string;
  /** The model or program the child runs on. */
  runsOn?: string;
  /** A conductor's children, for the dots on its card. */
  kids?: { id: string; hue: number; state: OrchestraJob['state'] }[];
}

export type WorkSubject =
  | { kind: 'workItem'; id: string; workspacePath: string }
  | { kind: 'task'; taskId: string }
  | { kind: 'squad'; runId: string; workspacePath: string }
  | { kind: 'plan'; sessionId: string };

export interface CanvasWork {
  id: string;
  subject: WorkSubject;
  text: string;
  stateLabel: string;
  lane: CompanyLaneId;
}

export type CanvasItem =
  | {
      kind: 'face';
      key: string;
      face: CanvasFace;
      children: CanvasItem[];
      band?: string;
      /** The key of the sibling it waits for. */
      after?: string;
    }
  | { kind: 'work'; key: string; work: CanvasWork; children: CanvasItem[] };

export interface CanvasGroup {
  id: string;
  name: string;
  /** The Project's own tree node; null for the agents outside every Project. */
  node: ProjectTreeNode | null;
  /** The Project a repository's own group belongs to; absent on a Project's group. */
  project?: string;
  /** Where new work for this Project goes: its first folder. */
  folderPath: string | null;
  items: CanvasItem[];
  /** Agents at rest, folded into a strip. */
  resting: CanvasFace[];
  /** Pieces of work no agent holds, beyond the few shown. */
  moreWork: number;
  total: number;
  working: number;
  waiting: number;
}

export interface CanvasInput {
  state: CompanyViewState;
  /** The Project tree, cloud rows included, without the ended sessions the user cleared. */
  nodes: readonly ProjectTreeNode[];
  conductors: readonly Orchestra[];
  /** What the jobs changed, when a page has asked. */
  totals?: readonly OrchestraJobTotal[];
  /** Groups whose resting agents are shown too. */
  unfolded: ReadonlySet<string>;
  /** Faces that rested only a moment ago: folding them at once would move the picture under the hand. */
  awake: ReadonlySet<string>;
  selection: TreeSelection;
  /** The face, of a conductor or its job, whose panel is open. */
  conductorOpen?: string | null;
  /** Shows this Project alone. */
  onlyProject?: string | null;
  /** Projects side by side, though there is a head. */
  apart?: boolean;
}

/**
 * What the menu of a face opens on: the board session or the pane it stands for, which have the
 * fullest menus, with the tree's own actions added; else the tree node.
 */
export function menuSubjectOf(
  subject: Exclude<FaceSubject, { kind: 'conductor' | 'job' }>,
  state: CompanyViewState,
  nodes: readonly ProjectTreeNode[],
  cloud: boolean,
): AgentMenuSubject {
  if (subject.kind !== 'node') return { ...subject, drawer: null };
  const { node } = subject;
  const tree = { node, menu: projectMenuContext(nodes, node, cloud) };
  const session = boardSessionOf(state, node);
  if (session !== undefined) return { kind: 'session', sessionId: session.id, drawer: null, tree };
  const paneId = paneOfNode(node);
  if (paneId !== undefined && state.herdr.agents.some((agent) => agent.paneId === paneId))
    return { kind: 'herdr', paneId, drawer: null, tree };
  if (paneId !== undefined && state.herdr.sleeping.some((pane) => pane.paneId === paneId))
    return { kind: 'sleeping', paneId, drawer: null, tree };
  return { kind: 'projectNode', ...tree };
}

/** A face with its subagents, before resting ones are folded. */
interface Family {
  face: CanvasFace;
  children: Family[];
  works: CanvasItem[];
}

interface Draft {
  group: CanvasGroup;
  families: Family[];
  /** Work no agent on the canvas holds. */
  works: { item: CanvasItem; squadRunId?: string }[];
}

/** Loose work beyond this is only counted: the kanban view lists it all. */
const LOOSE_WORK_SHOWN = 4;

const FACE_AT_REST: ReadonlySet<SessionFaceMood> = new Set(['idle', 'sleep']);
/** Board sessions whose process is gone: they rest, whatever ended them. */
const PARKED_STATUSES: ReadonlySet<string> = new Set([
  'parked',
  'paused',
  'stopped',
  'crashed',
  'archived',
]);

const pathKey = (path: string): string =>
  path.replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase();

const tidy = (text: string | undefined): string | null =>
  plain(text ?? '')
    .replace(/\s+/g, ' ')
    .trim() || null;

function modelName(model: string | undefined): string | null {
  return model ? shortModelName(model).replace(/:[^:/]+$/, '') : null;
}

function engineName(kind: string | undefined): string | null {
  const id = agentEngineForKind(kind);
  return AGENT_ENGINES.find((engine) => engine.id === id)?.label ?? null;
}

/** The herdr pane a tree session runs in. */
export const paneOfNode = (node: ProjectTreeNode): string | undefined =>
  node.herdrPaneId ?? (node.agentKind === 'herdr' ? node.sessionId : undefined);

function boardSessionOf(state: CompanyViewState, node: ProjectTreeNode) {
  const id = node.boardSessionId ?? node.sessionId;
  return id === undefined ? undefined : state.sessions[id];
}

/**
 * A herdr session goes by its agent's name, else its folder's: a title is mostly the first command
 * typed into it.
 */
function herdrName(agent: HerdrAgent): string {
  const folder = (agent.cwd ?? agent.worktreeRoot)?.split(/[\\/]/).filter(Boolean).at(-1);
  return agent.name?.trim() || folder || herdrAgentLabel(agent);
}

/** The tree's name for a session, unless that is only its first command or a code. */
function listedName(node: ProjectTreeNode, agent: HerdrAgent | undefined): string {
  const shown = sessionDisplayName(node);
  if (agent === undefined) return shown;
  const given = shown !== agent.title?.trim() && !isIdName(node.name, node.sessionId);
  return given ? shown : herdrName(agent);
}

function nodeFace(
  state: CompanyViewState,
  branch: ProjectTreeBranch,
  asking: ReadonlySet<string>,
  selection: TreeSelection,
): CanvasFace {
  const { node, folderPath } = branch;
  const pane = paneOfNode(node);
  const session = boardSessionOf(state, node);
  const asks = session !== undefined && asking.has(session.id);
  const agent = state.herdr.agents.find((one) => one.paneId === pane);
  const live =
    (pane === undefined ? null : paneActivity(state.herdr.screens[pane]?.text)) ??
    (session === undefined ? null : latestLogLine(state.sessionLogs[session.id]?.entries ?? []));
  return {
    id: node.id,
    subject: { kind: 'node', node, ...(folderPath === undefined ? {} : { folderPath }) },
    name: listedName(node, agent),
    mood: asks ? 'waiting' : sessionFaceMood(node),
    hue: sessionFaceHue(node.sessionId ?? node.id),
    cloud: parseCloudNodeId(node.id) !== null,
    stateLabel: asks ? HERDR_TONE_LABELS.needs : (sessionStateLabel(node.state) ?? 'rảnh'),
    model:
      modelName(session?.effectiveModel ?? session?.requestedModel) ??
      (pane === undefined ? null : modelName(state.herdr.infos[pane]?.model)) ??
      engineName(node.engine) ??
      engineName(node.agentKind),
    live:
      live ??
      tidy(node.progress?.blocked) ??
      tidy(node.progress?.current) ??
      tidy(node.lastReply) ??
      tidy(node.lastRequest),
    selected: isSelectedSession(node, selection),
  };
}

const MOOD_BY_TONE: Readonly<Record<ReturnType<typeof herdrToneFor>, SessionFaceMood>> = {
  working: 'work',
  needs: 'waiting',
  done: 'done',
  idle: 'idle',
  unknown: 'idle',
};

function paneFace(state: CompanyViewState, agent: HerdrAgent, chosen: string | null): CanvasFace {
  const tone = herdrToneFor(agent.status);
  return {
    id: `herdr:${agent.paneId}`,
    subject: { kind: 'herdr', paneId: agent.paneId },
    name: herdrName(agent),
    mood: MOOD_BY_TONE[tone],
    hue: sessionFaceHue(agent.sessionId ?? agent.paneId),
    cloud: false,
    stateLabel: HERDR_TONE_LABELS[tone],
    model:
      modelName(state.herdr.infos[agent.paneId]?.model) ?? engineName(agent.kind) ?? agent.kind,
    live: paneActivity(state.herdr.screens[agent.paneId]?.text),
    selected: chosen === agent.paneId,
  };
}

function sessionMood(session: CompanySessionSummary, asks: boolean): SessionFaceMood {
  if (asks || session.status === 'waiting_input') return 'waiting';
  if (session.status === 'busy' || session.status === 'starting') return 'work';
  return PARKED_STATUSES.has(session.status) ? 'sleep' : 'idle';
}

function sessionFace(
  state: CompanyViewState,
  session: CompanySessionSummary,
  asks: boolean,
  chosen: string | null,
): CanvasFace {
  const mood = sessionMood(session, asks);
  return {
    id: `session:${session.id}`,
    subject: { kind: 'session', sessionId: session.id },
    name: isIdName(session.name, session.id) ? session.code : (tidy(session.name) ?? session.code),
    mood,
    hue: sessionFaceHue(session.id),
    cloud: false,
    stateLabel: mood === 'waiting' ? HERDR_TONE_LABELS.needs : sessionStatusLabel(session.status),
    model: modelName(session.effectiveModel ?? session.requestedModel),
    live: latestLogLine(state.sessionLogs[session.id]?.entries ?? []),
    selected: chosen === session.id,
  };
}

/**
 * Whether a question has no waiting face of its own among `faces`: then only the notice on top can
 * say it. A count would not do, since a blocked pane or a conductor waits as well.
 */
export function asksOutOfSight(
  questions: readonly { sessionId: string }[],
  faces: readonly Pick<CanvasFace, 'mood' | 'subject'>[],
): boolean {
  const seen = new Set<string | undefined>();
  for (const { mood, subject } of faces) {
    if (mood !== 'waiting') continue;
    if (subject.kind === 'session') seen.add(subject.sessionId);
    if (subject.kind === 'node') seen.add(subject.node.boardSessionId ?? subject.node.sessionId);
  }
  return questions.some((question) => !seen.has(question.sessionId));
}

export const CONDUCTOR_FACE: Readonly<
  Record<Orchestra['state'], { mood: SessionFaceMood; label: string }>
> = {
  idle: { mood: 'idle', label: 'rảnh' },
  running: { mood: 'work', label: 'đang chạy' },
  asking: { mood: 'waiting', label: 'chờ bạn' },
  error: { mood: 'error', label: 'lỗi' },
  signed_out: { mood: 'error', label: 'chưa đăng nhập' },
};
/** A plan that waits says so; else a conductor without a program says why it has none. */
function conductorMood(conductor: Orchestra): { mood: SessionFaceMood; label: string } {
  // Before the sleep: its program is closed after a quiet minute while the plan still waits.
  if (awaitsApproval(conductor)) return { mood: 'waiting', label: 'chờ duyệt kế hoạch' };
  // Only a worker needs a place; a conductor is always reached. One that waits for it is not free.
  const isWorker = conductor.role === 'worker';
  if (conductor.queued === true && isWorker) return { mood: 'sleep', label: 'đợi chỗ' };
  // The program of a worker is off here also while it works on another machine or asks.
  if (conductor.asleep === true && (!isWorker || conductor.state === 'idle'))
    return { mood: 'sleep', label: isWorker ? 'rảnh, còn nhớ' : 'ngủ' };
  if (conductor.state === 'running' && isWorker) return { mood: 'work', label: 'đang làm' };
  return CONDUCTOR_FACE[conductor.state];
}

/** Its plan is unanswered, and nothing louder is going on: no question, no failure. */
const awaitsApproval = ({ plan, ask, error, state }: Orchestra): boolean =>
  plan !== undefined &&
  ask === undefined &&
  error === undefined &&
  state !== 'error' &&
  state !== 'signed_out';

export const JOB_FACE: Readonly<
  Record<OrchestraJob['state'], { mood: SessionFaceMood; label: string }>
> = {
  wait: { mood: 'idle', label: 'chờ lượt' },
  run: { mood: 'work', label: 'đang chạy' },
  ask: { mood: 'waiting', label: 'chờ bạn' },
  done: { mood: 'done', label: 'xong' },
  failed: { mood: 'error', label: 'lỗi' },
  stopped: { mood: 'sleep', label: 'đã dừng' },
};

/** Among what the canvas shows: the conductor with words not yet sent, else the one whose
 *  plan waits, else the first. */
export function conductorOf(
  groups: readonly CanvasGroup[],
  orchestras: readonly Orchestra[],
  typed: ReadonlyMap<string, string> = drafts,
): Orchestra | undefined {
  const drawn = new Set(groups.flatMap((group) => group.items.map((item) => item.key)));
  const shown = orchestras.filter((one) => drawn.has(conductorFaceId(one.id)));
  return (
    shown.find((one) => typed.get(one.id)?.trim()) ??
    shown.find((one) => one.plan !== undefined) ??
    shown[0]
  );
}

/** The project whose name was pressed is the one the box speaks to; else any drawn one. */
export function spokenGroups<T extends { id: string }>(groups: T[], aimed: string): T[] {
  const one = groups.find((group) => group.id === aimed);
  return one ? [one] : groups;
}

function tierOf({ role, parent }: Orchestra): { tier?: string } {
  if (role === 'lead') return { tier: '' };
  if (role === 'worker') return { tier: 'Thợ' };
  return parent === undefined ? {} : { tier: 'Dự án' };
}

/** What a face's card passes on to the drawing of it. */
export function faceLook({ shape, head, cloud }: CanvasFace) {
  return {
    ...(shape === undefined ? {} : { shape }),
    ...(head ? { variant: 'head' as const } : cloud ? { variant: 'cloud' as const } : {}),
  };
}

/** The faces' ids of a conductor and of its job. */
export const conductorFaceId = (id: string, jobId?: string): string =>
  jobId === undefined ? `conductor:${id}` : `job:${id}:${jobId}`;

export function conductorItem(
  conductor: Orchestra,
  open: string | null,
): CanvasItem & { face: CanvasFace } {
  const { mood, label } = conductorMood(conductor);
  const cloud = conductor.machine !== undefined;
  const lastLine = [...conductor.chat].reverse().find((line) => line.kind !== 'job');
  const face = (id: string, extra: Omit<CanvasFace, 'id' | 'cloud' | 'selected'>): CanvasFace => ({
    id,
    cloud,
    selected: id === open,
    ...extra,
  });
  const id = conductorFaceId(conductor.id);
  const called = calledOf(conductor);
  // Colour is the project's: a worker wears it, and so do its running children.
  const hue = sessionFaceHue(
    conductor.role === 'worker' ? (conductor.parent ?? conductor.id) : conductor.id,
  );
  return {
    kind: 'face',
    key: id,
    face: face(id, {
      subject: { kind: 'conductor', id: conductor.id },
      name: conductor.name,
      ...(called.aside === undefined ? {} : { called }),
      mood,
      hue,
      shape: conductor.role === 'lead' ? 'round' : sessionFaceShape(conductor.name),
      ...tierOf(conductor),
      ...(conductor.role === 'lead' ? { head: true } : {}),
      stateLabel: label,
      model: engineName(conductor.engine ?? 'claude'),
      live: awaitsApproval(conductor)
        ? null
        : tidy(conductor.ask?.text ?? conductor.error ?? lastLine?.text),
      speaks: conductor.ask !== undefined || conductor.error !== undefined,
      kids: conductor.jobs.map((job) => ({
        id: job.id,
        hue,
        state: job.state,
      })),
    }),
    // With every child on this computer there is nothing to tell apart.
    children: byMachine(conductor.jobs).map(({ job, band, after }): CanvasItem => {
      const jobId = conductorFaceId(conductor.id, job.id);
      return {
        kind: 'face',
        key: jobId,
        face: face(jobId, {
          subject: { kind: 'job', id: conductor.id, jobId: job.id },
          name: childName(conductor.id, job.id),
          mood: JOB_FACE[job.state].mood,
          hue,
          shape: sessionFaceShape(childName(conductor.id, job.id)),
          stateLabel: JOB_FACE[job.state].label,
          model: mail(conductor, job.title),
          live: tidy(job.ask?.text ?? job.tail.at(-1)),
          job,
          ...waiting(conductor, job),
          ...runsOn(conductor, job),
        }),
        children: [],
        ...(band === undefined ? {} : { band }),
        ...(after === undefined ? {} : { after: conductorFaceId(conductor.id, after) }),
      };
    }),
  };
}

function waiting(conductor: Orchestra, job: OrchestraJob): { waits?: string } {
  const waits = waitsFor(conductor, job);
  return waits === undefined ? {} : { waits };
}

function runsOn(conductor: Orchestra, job: OrchestraJob): { runsOn?: string } {
  const model = modelName(job.model ?? conductor.model);
  const family = /opus|sonnet|haiku/i.exec(model ?? '')?.[0].toLowerCase();
  const short = family ? family[0]!.toUpperCase() + family.slice(1) : model;
  const name = short ?? engineName(conductor.engine ?? 'claude');
  return name === null ? {} : { runsOn: name };
}

/** How many messages a child has sent or got, for its card. */
function mail(conductor: Orchestra, title: string): string | null {
  const count = conductor.talk?.filter((one) => one.from === title || one.to === title).length;
  return count ? `${count} tin` : null;
}

/**
 * The jobs, those of one machine together; this computer's first. One that still waits and has no
 * machine of its own stands behind the job it waits for.
 */
function byMachine(jobs: readonly OrchestraJob[]) {
  const byId = new Map(jobs.map((job) => [job.id, job]));
  const placed = jobs.map((job) => {
    const first = byId.get(job.after[0] ?? '');
    const waits = job.state === 'wait' && job.machine === undefined;
    const before = waits || first?.machine === job.machine ? first : undefined;
    const machine = (before ?? job).machine ?? 'Máy nhà';
    // Every child stands in the frame of a machine, this computer's included.
    return { job, band: machine, after: before?.id };
  });
  return placed.sort((a, b) => (a.job.machine ?? '').localeCompare(b.job.machine ?? ''));
}

/** Finds the group a folder belongs to: the Project whose folder holds it, the deepest one first. */
function groupFinder(drafts: readonly Draft[], nodes: readonly ProjectTreeNode[], other: Draft) {
  const parentOf = parentFinder(nodes);
  const byRoot = new Map(drafts.map((draft) => [draft.group.id, draft]));
  const homes = new Map<string, { root: string; draft?: Draft }>();
  // The nearest above it that has a group of its own, else its Project's.
  const homeOf = (node: ProjectTreeNode): { root: string; draft?: Draft } => {
    const known = homes.get(node.id);
    if (known) return known;
    const parent = parentOf(node);
    const above = parent && homeOf(parent);
    const root = above?.root ?? node.id;
    const usual = above ? above.draft : byRoot.get(root);
    const home = { root, draft: byRoot.get(`${root}:${node.id}`) ?? usual };
    homes.set(node.id, home);
    return home;
  };
  const folders = new Map<string, Draft>();
  for (const node of nodes) {
    if (node.kind === 'session' || node.path === undefined) continue;
    const key = pathKey(node.path);
    if (folders.has(key)) continue;
    const { draft } = homeOf(node);
    if (draft !== undefined) folders.set(key, draft);
  }
  // Up from the folder itself: a tree holds hundreds of folders, a path has a few steps.
  return (path: string | undefined): Draft => {
    for (
      let key = pathKey(path ?? '');
      key !== '';
      key = key.slice(0, Math.max(0, key.lastIndexOf('/')))
    ) {
      const draft = folders.get(key);
      if (draft !== undefined) return draft;
    }
    return other;
  };
}

function firstFolder(branch: ProjectTreeBranch): string | null {
  if (branch.node.kind === 'session') return null;
  if (branch.node.kind !== 'project' && branch.node.path) return branch.node.path;
  for (const child of branch.children) {
    const path = firstFolder(child);
    if (path !== null) return path;
  }
  return branch.node.path ?? null;
}

function emptyDraft(id: string, name: string, root: ProjectTreeBranch | null): Draft {
  const group: CanvasGroup = {
    id,
    name,
    node: root?.node ?? null,
    folderPath: root === null ? null : firstFolder(root),
    items: [],
    resting: [],
    moreWork: 0,
    total: 0,
    working: 0,
    waiting: 0,
  };
  return { group, families: [], works: [] };
}

/**
 * Whether `folder` only lies inside a Project's folder that is a plain folder: it is then a project
 * of its own, and gets its own frame. A Project's folder that is a repository keeps its subfolders.
 */
function workspaceAbove(nodes: readonly ProjectTreeNode[]): (folder: string) => boolean {
  const pathsOf = (kind: ProjectTreeNode['kind']) =>
    nodes.flatMap((node) =>
      node.kind === kind && node.path !== undefined ? [pathKey(node.path)] : [],
    );
  const repos = new Set(pathsOf('repository'));
  const folders = pathsOf('folder').sort((a, b) => b.length - a.length);
  return (folder) => {
    const key = pathKey(folder);
    const above = folders.find((one) => key === one || key.startsWith(`${one}/`));
    return above !== undefined && above !== key && !repos.has(above);
  };
}

/** The subagents OMP reports for a session, for when the tree has no session of theirs. */
function reportedSubagents(session: CompanySessionSummary | undefined): Family[] {
  if (session === undefined) return [];
  return (session.insight?.subagents ?? [])
    .filter((sub) => sub.status === 'running' || sub.status === 'pending')
    .map((sub) => ({
      face: {
        id: `sub:${session.id}:${sub.id}`,
        subject: { kind: 'session', sessionId: session.id },
        name: tidy(sub.task) ?? sub.agent,
        mood: sub.status === 'running' ? 'work' : 'idle',
        hue: sessionFaceHue(sub.id),
        cloud: false,
        stateLabel: SUBAGENT_STATUS_LABELS[sub.status].toLowerCase(),
        model: sub.agent,
        live: tidy(sub.currentTool),
        selected: false,
      },
      children: [],
      works: [],
    }));
}

/** The sessions of a Project's tree, each with its subagents, wherever they sit in its folders. */
function familiesOf(
  state: CompanyViewState,
  branch: ProjectTreeBranch,
  asking: ReadonlySet<string>,
  selection: TreeSelection,
): Family[] {
  const below = branch.children.flatMap((child) => familiesOf(state, child, asking, selection));
  if (branch.node.kind !== 'session' || isEndedNode(branch.node)) return below;
  const children = below.length > 0 ? below : reportedSubagents(boardSessionOf(state, branch.node));
  return [{ face: nodeFace(state, branch, asking, selection), children, works: [] }];
}

/** The agents no tree session stands for: panes, sleeping panes and board sessions. */
function looseFaces(
  state: CompanyViewState,
  nodes: readonly ProjectTreeNode[],
  asking: ReadonlySet<string>,
  selection: TreeSelection,
): { face: CanvasFace; path: string | undefined; repo?: string }[] {
  const held = new Set(
    nodes.flatMap((node) =>
      node.kind === 'session'
        ? [paneOfNode(node), node.boardSessionId, node.sessionId].filter((id) => id !== undefined)
        : [],
    ),
  );
  return [
    ...state.herdr.agents
      .filter((agent) => !held.has(agent.paneId) && !held.has(agent.sessionId ?? agent.paneId))
      .map((agent) => ({
        face: paneFace(state, agent, selection.paneId),
        path: agent.worktreeRoot ?? agent.cwd ?? agent.workspacePath,
        repo: repositoryOf(agent.worktreeRoot),
      })),
    ...state.herdr.sleeping
      .filter((pane) => !held.has(pane.paneId))
      .map((pane) => ({
        face: {
          id: `sleeping:${pane.paneId}`,
          subject: { kind: 'sleeping' as const, paneId: pane.paneId },
          name: sleepingName(pane),
          mood: 'sleep' as const,
          hue: sessionFaceHue(pane.paneId),
          cloud: false,
          stateLabel: 'ngủ',
          model: null,
          live: null,
          selected: selection.paneId === pane.paneId,
        },
        path: pane.worktreeRoot ?? pane.cwd ?? pane.workspacePath,
        repo: repositoryOf(pane.worktreeRoot),
      })),
    ...Object.values(state.sessions)
      .filter((session) => !held.has(session.id))
      .map((session) => ({
        face: sessionFace(state, session, asking.has(session.id), selection.sessionId),
        path: session.cwd ?? state.settings?.workspacePath,
      })),
  ];
}

/** A linked worktree as the board and Claude Code make them, inside its repository. */
const LINKED_WORKTREE = /[\\/](\.claude[\\/])?\.?worktrees[\\/][^\\/]+[\\/]?$/;

/** The repository a checkout belongs to; absent when the agent is not known to be in one. */
function repositoryOf(checkout: string | null | undefined): string | undefined {
  return checkout?.replace(LINKED_WORKTREE, '');
}

/** Every open piece of work, with the agent that has it and the folder it is filed under. */
function openWork(state: CompanyViewState) {
  const card = (work: CanvasWork): CanvasItem => ({
    kind: 'work',
    key: work.id,
    work,
    children: [],
  });
  const holderOf = (assignee: WorkItemAssignee) => assignee.paneId ?? assignee.sessionId;
  const home = state.settings?.workspacePath;
  return [
    ...visibleWorkItems(state)
      .filter(({ item }) => item.status !== 'done')
      .map(({ item, workspacePath }) => ({
        item: card({
          id: `work:${workspacePath}:${item.id}`,
          subject: { kind: 'workItem', id: item.id, workspacePath },
          text: item.text,
          stateLabel: statusWordVi(item.status),
          lane: laneForWorkItem(item.status),
        }),
        holder: holderOf(item.assignee),
        path: workspacePath,
        squadRunId: item.squadRunId,
      })),
    ...Object.values(state.tasks)
      .filter((task) => laneForTaskStatus(task.status) !== 'done')
      .map((task) => ({
        item: card({
          id: `task:${task.id}`,
          subject: { kind: 'task', taskId: task.id },
          text: task.title,
          stateLabel: taskStatusLabel(task.status),
          lane: laneForTaskStatus(task.status),
        }),
        holder: task.sessionId,
        path: home,
        squadRunId: undefined,
      })),
    ...planningPrompts(state).flatMap(({ promptId, preview, session }) =>
      session === null
        ? []
        : [
            {
              item: card({
                id: `plan:${promptId}`,
                subject: { kind: 'plan', sessionId: session.id },
                text: preview,
                stateLabel: 'Đang lên kế hoạch',
                lane: 'running',
              }),
              holder: session.id,
              path: home,
              squadRunId: undefined,
            },
          ],
    ),
  ];
}

/** The ids work can name an agent by. */
function holderIds({ subject }: CanvasFace): (string | undefined)[] {
  switch (subject.kind) {
    case 'node':
      return [paneOfNode(subject.node), subject.node.boardSessionId, subject.node.sessionId];
    case 'herdr':
    case 'sleeping':
      return [subject.paneId];
    case 'session':
      return [subject.sessionId];
    default:
      return [];
  }
}

/** Every face among items, parents before children. */
export const facesIn = (items: readonly CanvasItem[]): CanvasFace[] =>
  items.flatMap((item) => [
    ...(item.kind === 'face' ? [item.face] : []),
    ...facesIn(item.children),
  ]);

const everyFamily = (families: readonly Family[]): Family[] =>
  families.flatMap((family) => [family, ...everyFamily(family.children)]);

/** What of a family is in sight; its resting members go to `resting`. */
function shown(
  family: Family,
  keep: (face: CanvasFace) => boolean,
  resting: CanvasFace[],
): CanvasItem | null {
  const children = family.children
    .map((child) => shown(child, keep, resting))
    .filter((child) => child !== null);
  const { face, works } = family;
  if (children.length === 0 && works.length === 0 && !keep(face)) {
    resting.push(face);
    return null;
  }
  return { kind: 'face', key: face.id, face, children: [...children, ...works] };
}

/** A conductor with nothing left to do keeps its card; its children wait in the row of faces. */
function fold(conductor: CanvasItem, resting: CanvasFace[]): void {
  if (conductor.kind !== 'face') return;
  const rests = conductor.face.mood === 'idle' || conductor.face.mood === 'sleep';
  const done = rests && conductor.children.every(isDone);
  if (done && conductor.children.length > 0) resting.push(...facesIn(conductor.children.splice(0)));
}

const isDone = (item: CanvasItem) =>
  item.kind === 'face' && item.face.job?.state === 'done' && !item.face.selected;

/** One that failed is still told while the worker it belongs to is at it. */
const isClosed = (item: CanvasItem, rests: boolean) =>
  isDone(item) ||
  (item.kind === 'face' &&
    !item.face.selected &&
    (item.face.job?.state === 'stopped' || (rests && item.face.job?.state === 'failed')));

/** The first view frames the first group: what a conductor directs is drawn before the rest. */
export function ledFirst(groups: CanvasGroup[]): CanvasGroup[] {
  const led = (group: CanvasGroup) =>
    Number(group.items.some((one) => one.kind === 'face' && one.face.subject.kind === 'conductor'));
  return [...groups].sort((a, b) => led(b) - led(a));
}

/** The project of `folder` before the others: the canvas frames the first one. */
export function leadFirst<T extends { folderPath?: string | null }>(
  groups: T[],
  folder: string | undefined,
): T[] {
  if (folder === undefined) return groups;
  const leads = (group: T) => Number(group.folderPath === folder);
  return [...groups].sort((a, b) => leads(b) - leads(a));
}

/** Past this many cards what is done is only a dot, whether or not its conductor still works. */
export const LIGHT_ABOVE = 20;

function foldDone(groups: readonly CanvasGroup[], unfolded: ReadonlySet<string>): void {
  if (groups.reduce((sum, group) => sum + group.total, 0) <= LIGHT_ABOVE) return;
  const fold = (group: CanvasGroup, items: readonly CanvasItem[]) => {
    for (const item of items) {
      if (item.kind !== 'face' || item.face.subject.kind !== 'conductor') continue;
      // Projects and workers of a tree stand under their head.
      fold(group, item.children);
      const done = item.children.filter(isDone);
      const gone = new Set(done.map((child) => child.key));
      item.children = item.children.filter((child) => !gone.has(child.key));
      for (const child of item.children)
        if (child.kind === 'face' && gone.has(child.after ?? '')) delete child.after;
      group.resting.push(...facesIn(done));
    }
  };
  for (const group of groups.filter((one) => !unfolded.has(one.id))) fold(group, group.items);
}

/** Whether any work can have change counts: on a branch of its own, or given to a worker. */
export function asksForChanges(orchestras: readonly Orchestra[]): boolean {
  return orchestras.some((one) =>
    one.jobs.some((job) => job.branch !== undefined || job.to !== undefined),
  );
}

/** Puts the change counts on the faces: a job's own, a conductor's sum with all those below. */
function countChanges(groups: readonly CanvasGroup[], input: CanvasInput): void {
  const { totals = [], conductors } = input;
  if (totals.length === 0) return;
  const parents = new Map(conductors.map((one) => [one.id, one.parent]));
  const isHead = new Set(conductors.filter((one) => one.role === 'lead').map((one) => one.id));
  const within = (id: string, above: string) => {
    for (let at: string | undefined = id, step = 0; at !== undefined && step < 4; step++) {
      if (at === above) return true;
      at = parents.get(at);
    }
    return false;
  };
  // The newest work handed to a worker: its card is about that, not about all it ever did.
  const givenLast = (worker: string) => {
    const given = conductors.flatMap((giver) =>
      giver.jobs.filter((job) => job.to === worker).map((job) => ({ id: giver.id, job: job.id })),
    );
    return given
      .map(({ id, job }) => totals.find((one) => one.id === id && one.jobId === job))
      .filter((one) => one !== undefined)
      .at(-1);
  };
  const said = (counted: readonly OrchestraJobTotal[]) => {
    const sum = (of: (one: OrchestraJobTotal) => number) =>
      counted.reduce((all, one) => all + of(one), 0);
    const now = `+${sum((one) => one.added)} −${sum((one) => one.removed)} · ${sum((one) => one.files)} file`;
    // The oldest of the counts that are no longer fresh.
    const old = counted.flatMap((one) => (one.at === undefined ? [] : [one.at]));
    if (old.length === 0) return now;
    const at = new Date(Math.min(...old));
    const two = (n: number) => String(n).padStart(2, '0');
    const clock = `${two(at.getHours())}:${two(at.getMinutes())}`;
    // A count of another day says which.
    const today = at.toDateString() === new Date().toDateString();
    return `${now} · lúc ${clock}${today ? '' : ` ${two(at.getDate())}/${two(at.getMonth() + 1)}`}`;
  };
  for (const face of groups.flatMap((group) => [...facesIn(group.items), ...group.resting])) {
    const { subject } = face;
    if (subject.kind === 'job') {
      const own = totals.find((one) => one.id === subject.id && one.jobId === subject.jobId);
      if (own) face.changes = [said([own]), own.worktree].filter(Boolean).join(' · ');
    } else if (subject.kind === 'conductor' && !isHead.has(subject.id)) {
      const below = totals.filter((one) => within(one.id, subject.id));
      const last = givenLast(subject.id);
      if (last) face.changes = [said([last]), last.worktree].filter(Boolean).join(' · ');
      else if (below.length > 0) face.changes = said(below);
    }
  }
}

export function buildCanvas(input: CanvasInput): CanvasGroup[] {
  const groups = arrange(input);
  countChanges(groups, input);
  return groups;
}

function arrange(input: CanvasInput): CanvasGroup[] {
  const { state, nodes, selection } = input;
  const asking = pendingQuestionSessionIds(state);
  const drafts = buildAgentTree(nodes).flatMap((root) => {
    const taken = new Map<string, ProjectTreeBranch>();
    const own = emptyDraft(root.node.id, root.node.name, root);
    const repos = reposOf(root.node.id, nodes);
    own.families = familiesOf(state, without(root, repos, taken), asking, selection);
    const beside = repos.map((repo) => {
      const branch = taken.get(repo.id) ?? { node: repo, children: [] };
      const draft = emptyDraft(`${root.node.id}:${repo.id}`, repo.name, branch);
      draft.group.project = root.node.id;
      draft.families = familiesOf(state, branch, asking, selection);
      return draft;
    });
    return [own, ...beside];
  });
  const other = emptyDraft(OTHER_GROUP_ID, OTHER_GROUP_NAME, null);
  const groupOf = groupFinder(drafts, nodes, other);
  // A conductor or an agent no Project holds, or one in a plain workspace, stands in a group of
  // its own folder.
  const inWorkspace = workspaceAbove(nodes);
  const ownFrame = (held: Draft, folder: string) =>
    held === other || (held.group.project === undefined && inWorkspace(folder));
  const folders = new Map<string, Draft>();
  const folderDraft = (folder: string, held: Draft) => {
    let draft = folders.get(pathKey(folder));
    if (draft === undefined) {
      const name = folder.split(/[\\/]/).filter(Boolean).at(-1) ?? folder;
      draft = emptyDraft(`canvas:folder:${pathKey(folder)}`, name, null);
      draft.group.folderPath = folder;
      // Under a workspace it stays with that Project's entry in the list.
      if (held !== other) draft.group.project = held.group.id;
      folders.set(pathKey(folder), draft);
    }
    return draft;
  };
  for (const { face, path, repo } of looseFaces(state, nodes, asking, selection)) {
    const held = groupOf(path);
    const draft = repo !== undefined && ownFrame(held, repo) ? folderDraft(repo, held) : held;
    draft.families.push({ face, children: [], works: [] });
  }
  const rootOf = (folder: string) => repositoryOf(folder) ?? folder;
  for (const { folder } of input.conductors) {
    const held = groupOf(folder);
    if (ownFrame(held, rootOf(folder))) folderDraft(rootOf(folder), held);
  }
  const homeOf = (folder: string) => folders.get(pathKey(rootOf(folder))) ?? groupOf(folder);
  const everyDraft = [...drafts, ...folders.values(), other];
  const holders = new Map<string, Family>();
  for (const family of everyDraft.flatMap((draft) => everyFamily(draft.families)))
    for (const id of holderIds(family.face))
      // A session comes before the subagents it reports, which carry its id too.
      if (id !== undefined && !holders.has(id)) holders.set(id, family);
  /** Which families work for each squad run. */
  const crews = new Map<string, Set<Family>>();
  for (const { item, holder, path, squadRunId } of openWork(state)) {
    const family = holder === undefined ? undefined : holders.get(holder);
    if (family === undefined) {
      groupOf(path).works.push({ item, ...(squadRunId === undefined ? {} : { squadRunId }) });
      continue;
    }
    family.works.push(item);
    if (squadRunId !== undefined)
      crews.set(squadRunId, (crews.get(squadRunId) ?? new Set()).add(family));
  }

  // Beside conductors, ordinary sessions wait behind their frame: only what needs the user shows.
  // Having worked a moment ago counts only where there is no conductor: the sessions were seen at
  // work before the conductors loaded, and would otherwise never fold.
  const directed = input.conductors.length > 0;
  // Under a head there is one tree for all of them, unless one project alone is looked at.
  const lead = input.conductors.find((conductor) => conductor.role === 'lead');
  const head = input.onlyProject || input.apart ? undefined : lead;
  const inSight = directed
    ? (face: CanvasFace) => face.mood === 'waiting'
    : (face: CanvasFace) => !FACE_AT_REST.has(face.mood) || input.awake.has(face.id);
  const groups = everyDraft.map((draft) => {
    const { group } = draft;
    const faces = everyFamily(draft.families).map((family) => family.face);
    const unfolded = input.unfolded.has(head ? TREE_GROUP_ID : group.id);
    const keep = (face: CanvasFace) => inSight(face) || face.selected || unfolded;
    const items = new Map<Family, CanvasItem>();
    for (const family of draft.families) {
      const item = shown(family, keep, group.resting);
      if (item !== null) items.set(family, item);
    }
    const squads = visibleSquadRuns(state).flatMap(({ run, workspacePath }): CanvasItem[] => {
      const lane = squadLaneFor(run);
      if (lane === null || lane === 'done' || groupOf(workspacePath) !== draft) return [];
      const crew = [...(crews.get(run.id) ?? [])].flatMap((family) => {
        const item = items.get(family);
        items.delete(family);
        return item === undefined ? [] : [item];
      });
      const waitingWork = draft.works.filter((work) => work.squadRunId === run.id);
      draft.works = draft.works.filter((work) => work.squadRunId !== run.id);
      const id = `squad:${run.id}`;
      return [
        {
          kind: 'work',
          key: id,
          work: {
            id,
            subject: { kind: 'squad', runId: run.id, workspacePath },
            text: run.request,
            stateLabel: squadStatusLabel(run.status),
            lane,
          },
          children: [...crew, ...waitingWork.map((work) => work.item)],
        },
      ];
    });
    // The head has a folder of its own, which is nobody's project.
    const conductors = (head ? [] : input.conductors)
      .filter((conductor) => conductor !== lead && homeOf(conductor.folder) === draft)
      .map((conductor) => conductorItem(conductor, input.conductorOpen ?? null));
    faces.push(...facesIn(conductors));
    if (!input.unfolded.has(group.id)) conductors.forEach((one) => fold(one, group.resting));
    group.items = [
      ...conductors,
      ...squads,
      ...items.values(),
      ...draft.works.slice(0, LOOSE_WORK_SHOWN).map((work) => work.item),
    ];
    group.moreWork = Math.max(0, draft.works.length - LOOSE_WORK_SHOWN);
    group.total = faces.length;
    group.working = faces.filter((face) => face.mood === 'work').length;
    group.waiting = faces.filter((face) => face.mood === 'waiting').length;
    return group;
  });
  if (head) {
    const tree = oneTree(head, groups, input);
    foldDone([tree], input.unfolded);
    return [tree];
  }
  foldDone(groups, input.unfolded);
  const shownGroups = withoutEmptyParts(groups);
  if (input.onlyProject)
    return shownGroups.filter((group) => (group.project ?? group.id) === input.onlyProject);
  return shownGroups.filter(
    (group) => group.node !== null || group.items.length > 0 || group.resting.length > 0,
  );
}

/** The one frame under the head. */
export const TREE_GROUP_ID = 'orchestra';

/** What a closed branch may not hide. */
const isBusy = (face: CanvasFace) =>
  face.mood === 'work' || face.mood === 'waiting' || face.mood === 'error';

/** Sessions of a folder where another one directs, by that one: who has workers, else the first. */
export function peersOf(
  under: readonly Orchestra[],
  all: readonly Orchestra[],
): Map<Orchestra, Orchestra[]> {
  const folders = new Map<string, Orchestra[]>();
  for (const one of under) {
    const key = pathKey(one.folder);
    folders.set(key, [...(folders.get(key) ?? []), one]);
  }
  return new Map(
    [...folders.values()].map((here) => {
      const main = here.find((one) => all.some((other) => other.parent === one.id)) ?? here[0];
      return [main, here.filter((one) => one !== main)] as const;
    }),
  );
}

/** A project's conductor, with the other sessions of its folder under it. */
function projectUnder(
  main: Orchestra,
  peers: readonly Orchestra[],
  input: CanvasInput,
  head: Orchestra,
): CanvasItem & { face: CanvasFace } {
  const item = treeUnder(main, input, head);
  if (peers.length === 0) return item;
  for (const peer of peers) {
    const beside = treeUnder(peer, input, head);
    beside.face.peer = main.name;
    beside.face.hue = item.face.hue;
    item.children.push(beside);
  }
  return item;
}

/** A conductor, those below it, and its own running work. A project without work is closed until
 *  it is opened. */
function treeUnder(
  conductor: Orchestra,
  input: CanvasInput,
  head: Orchestra,
): CanvasItem & { face: CanvasFace } {
  const item = conductorItem(conductor, input.conductorOpen ?? null);
  const under = input.conductors.filter(
    (one) => one.id !== head.id && (one.parent ?? head.id) === conductor.id,
  );
  const below =
    conductor.id === head.id
      ? [...peersOf(under, input.conductors)].map(([main, peers]) =>
          projectUnder(main, peers, input, head),
        )
      : under.map((one) => treeUnder(one, input, head));
  // Work given below is the card of who has it; what is done and at rest is history.
  const rests = item.face.mood === 'idle' || item.face.mood === 'sleep';
  // A worker's own subagent closes with its work; what it brought stands in the list of the work.
  const closed = (child: CanvasItem) =>
    conductor.role === 'worker' ? isClosed(child, rests) : rests && isDone(child);
  const own = item.children.filter(
    (child) => child.kind !== 'face' || (child.face.job?.to === undefined && !closed(child)),
  );
  item.children = [...below, ...own];
  if (conductor.id === head.id || below.length === 0) return item;
  const open = input.unfolded.has(item.face.id) || facesIn(item.children).some(isBusy);
  item.face.branch = { count: below.length, open };
  if (!open) item.children = [];
  return item;
}

/** Everything in one frame: the tree, then work nobody of it holds. Ordinary sessions wait behind
 *  one button; those that need the user stay in sight. */
function oneTree(head: Orchestra, groups: readonly CanvasGroup[], input: CanvasInput): CanvasGroup {
  const tree = treeUnder(head, input, head);
  const items = [tree, ...groups.flatMap((group) => group.items)];
  const resting = groups.flatMap((group) => group.resting);
  const faces = [...facesIn(items), ...resting];
  return {
    id: TREE_GROUP_ID,
    name: 'Dự án của tôi',
    node: null,
    folderPath: head.folder,
    items,
    resting,
    moreWork: groups.reduce((sum, group) => sum + group.moreWork, 0),
    total: faces.length,
    working: faces.filter((face) => face.mood === 'work').length,
    waiting: faces.filter((face) => face.mood === 'waiting').length,
  };
}

/** One entry for each Project, whatever repositories it was drawn as, and one for each folder
 *  that no Project holds. */
export function panelProjects(
  groups: readonly CanvasGroup[],
  nodes: readonly ProjectTreeNode[],
): { id: string; name: string; active: boolean }[] {
  const found = new Map<string, { id: string; name: string; active: boolean }>();
  for (const group of groups) {
    if (group.id === OTHER_GROUP_ID) continue;
    const id = group.project ?? group.id;
    const name = nodes.find((node) => node.id === id)?.name ?? group.name;
    const active = group.working + group.waiting > 0 || (found.get(id)?.active ?? false);
    found.set(id, { id, name, active });
  }
  return [...found.values()];
}

const hasSome = (group: CanvasGroup) =>
  group.items.length > 0 || group.resting.length > 0 || group.moreWork > 0;

/** A repository nobody works in has no group, nor has a Project whose work is all in its repositories. */
function withoutEmptyParts(groups: CanvasGroup[]): CanvasGroup[] {
  const split = new Set(groups.filter((one) => one.project && hasSome(one)).map((g) => g.project));
  return groups.filter((group) =>
    group.project === undefined ? hasSome(group) || !split.has(group.id) : hasSome(group),
  );
}

/** The repositories below a Project's folders, by name: each is where its own agents work. */
function reposOf(project: string, nodes: readonly ProjectTreeNode[]): ProjectTreeNode[] {
  const byId = new Map(nodes.map((node) => [node.id, node]));
  const parentOf = parentFinder(nodes);
  return nodes
    .filter((node) => {
      if (node.kind !== 'repository' || node.path === undefined) return false;
      const folder = byId.get(node.parentId ?? '');
      if (folder?.path !== undefined && pathKey(folder.path) === pathKey(node.path)) return false;
      let up = node;
      for (let next = parentOf(up); next; next = parentOf(next)) up = next;
      return up.id === project;
    })
    .sort((a, b) => a.name.localeCompare(b.name));
}

/** The branch without its repositories' headings, which are handed to `taken`. */
function without(
  branch: ProjectTreeBranch,
  repos: readonly ProjectTreeNode[],
  taken: Map<string, ProjectTreeBranch>,
): ProjectTreeBranch {
  const children = branch.children.flatMap((child) => {
    if (!repos.some((repo) => repo.id === child.node.id)) return [without(child, repos, taken)];
    taken.set(child.node.id, child);
    return [];
  });
  return { ...branch, children };
}
