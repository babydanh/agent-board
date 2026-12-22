/**
 * Conformance suite of the projects slice (design §12b.2 F/RR/B, §12b.4.7; task 3.6): one set of
 * cases run against every implementation of the projects seam (the 17 \`project*\` messages, the
 * runtime \`cli.ts\` wires: \`prepareWorktree\`, \`refreshSettings\`, \`warm\`, the session tree of
 * the agent route, \`boardSessionFor\`). Node's replies are the reference the stub + Rust must equal.
 *
 * Each implementation gets its own world, built the same way: a temp HOME with projects.json and
 * activity.db, a real git repo with a bare origin and a linked worktree, a fake herdr and fake
 * company coordinators that record every call. Paths under the world's root, pids and minted ids
 * are normalized away. Git runs with an empty global config; nothing of the operator's machine
 * (repos, ~/.pixel-agents, ~/.omp, the real activity.db) is read or written.
 */
import { type ChildProcess, execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';

import { FakeHerdr } from '../../../contract/fakes/fake-herdr.mjs';
import type { ProjectTreeNode, ServerMessage, SquadSettings } from '../../../core/src/messages.js';
import { SQUAD_SETTINGS_DEFAULT } from '../../src/company/workItems/squadSettings.js';
import { transcriptFile } from '../../src/herdr/agentReply.js';
import { createHerdrLink, type HerdrLink } from '../../src/herdr/herdrLink.js';
import { createGitRunner } from '../../src/ledger/git.js';
import { openLedgerSource } from '../../src/ledger/ledgerDb.js';
import { createWhoRunner } from '../../src/ledger/ledgerRuntime.js';
import { NodeLedgerService } from '../../src/ledger/ledgerService.js';
import { formatLedgerTime } from '../../src/ledger/ledgerTime.js';
import {
  type ProcessRunner,
  runProcess,
  type ScriptRunner,
} from '../../src/ledger/processRunner.js';
import { handleProjectMessage } from '../../src/projects/handler.js';
import { createProjectRuntime } from '../../src/projects/projectRuntime.js';
import * as projectStoreModule from '../../src/projects/projectStore.js';
import { ProjectStore } from '../../src/projects/projectStore.js';
import { buildProjectTreeSnapshot, herdrProjectSessions } from '../../src/projects/projectTree.js';
import { createTranscriptProgress } from '../../src/projects/sessionProgress.js';
import { processAlive, processLiveness } from '../../src/projects/sessionStop.js';
import {
  type ProjectRuntimePort,
  type ProjectsSeam,
  rustProjects,
} from '../../src/rust/projects.js';
import type { RustRpcError } from '../../src/rust/rpcClient.js';
import { herdrLinkFor, rustLedger } from '../../src/rust/services.js';
import { stubReady } from '../../src/rust/stub.js';
import type { AgentState } from '../../src/types.js';
import { connectAgain, hasRust, type RustServe, startServe, stopServe } from './rustServe.js';

// Counts every ProjectStore built in Node: with the stub none may be (TC-CONF-PROJ-OWNER-01).
vi.mock('../../src/projects/projectStore.js', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../src/projects/projectStore.js')>();
  const constructed = vi.fn();
  class CountedProjectStore extends actual.ProjectStore {
    constructor(...args: ConstructorParameters<typeof actual.ProjectStore>) {
      super(...args);
      constructed();
    }
  }
  return { ...actual, ProjectStore: CountedProjectStore, constructed };
});
const storesBuilt = (projectStoreModule as unknown as { constructed: ReturnType<typeof vi.fn> })
  .constructed;

type Reply = Record<string, unknown>;
const SERVICES = 'herdr,ledger,terminal,fleet,projects';
const FAKE_PYTHON = fileURLToPath(
  new URL('../../../contract/fakes/bin/python.cjs', import.meta.url),
);
const rid = (n: number) => `00000000-0000-4000-8000-0000000036${n.toString().padStart(2, '0')}`;
/** The fixtures' clock: both worlds write the same ledger times. */
const BASE = Date.now();
const GIT_DATE = '2026-12-01T10:00:00+07:00';
const S_LIVE = 'sess-live-0001';
const S_BOARD = 'sess-board-0002';
const S_ENDED = 'sess-ended-0003';
const S_STOP = 'sess-stop-0004';
const AGENT_SESSION = 'agent-sess-0001';

interface CoordinatorCall {
  readonly method: string;
  readonly input: unknown;
}

/** A folder's coordinator as the projects runtime uses it; records every call. */
class FakeCoordinator {
  readonly calls: CoordinatorCall[] = [];
  readonly sessions: { id: string; status: string; runEpoch: number; nativeSessionId?: string }[] =
    [
      { id: 'board-1', status: 'idle', runEpoch: 1, nativeSessionId: S_BOARD },
      { id: AGENT_SESSION, status: 'idle', runEpoch: 1 },
    ];
  /** The native id the next chat gets (a ledger session in the repo): TC-RR-ORDER-01. */
  nextNative: string | undefined = S_LIVE;

  openNewChat = async (input: unknown): Promise<string> => {
    this.calls.push({ method: 'openNewChat', input });
    const id = `board-${this.sessions.length + 1}`;
    this.sessions.push({
      id,
      status: 'idle',
      runEpoch: 1,
      ...(this.nextNative ? { nativeSessionId: this.nextNative } : {}),
    });
    this.nextNative = undefined;
    return id;
  };
  submitPrompt = async (
    input: { requestId?: string } & Record<string, unknown>,
  ): Promise<unknown> => {
    const { requestId: _minted, ...rest } = input;
    this.calls.push({ method: 'submitPrompt', input: rest });
    return { id: 'prompt-1' };
  };
  controlSession = async (id: string, action: string, runEpoch: number): Promise<void> => {
    this.calls.push({ method: 'controlSession', input: { id, action, runEpoch } });
  };
  sessionForNative = (nativeSessionId: string): string | null =>
    this.sessions.find((session) => session.nativeSessionId === nativeSessionId)?.id ?? null;
  nativeSessions = (): (readonly [string, string])[] =>
    this.sessions.flatMap((session) =>
      session.nativeSessionId === undefined ? [] : [[session.nativeSessionId, session.id] as const],
    );
  snapshot = () => ({
    sessions: this.sessions.map(({ id, status, runEpoch }) => ({ id, status, runEpoch })),
  });
  holds = (id: string): boolean => this.sessions.some((session) => session.id === id);
}

/** A folder's work items as the settings layers use them; records every applied value. */
class FakeWorkItems {
  settings: SquadSettings = { ...SQUAD_SETTINGS_DEFAULT };
  readonly applied: SquadSettings[] = [];
  currentSettings = (): SquadSettings => this.settings;
  setSettings = async (input: { settings: SquadSettings }): Promise<void> => {
    this.applied.push(input.settings);
    this.settings = input.settings;
  };
}

interface World {
  root: string;
  home: string;
  app: string;
  feature: string;
  lib: string;
  db: string;
  gitConfig: string;
  guardRoots: string;
  herdr: FakeHerdr;
  coordinator: FakeCoordinator;
  workItems: FakeWorkItems;
  company: Parameters<ProjectsSeam['runtime']>[0]['company'];
  agents: AgentState[];
  sleepers: ChildProcess[];
  stopPid: number;
  /** When the ledger last heard from the live sessions: after their processes started. */
  seenMs: number;
}

function slashed(raw: string): string {
  return raw.replace(/\\/g, '/');
}

function gitEnv(world: Pick<World, 'gitConfig'>): NodeJS.ProcessEnv {
  return {
    ...process.env,
    GIT_CONFIG_GLOBAL: world.gitConfig,
    GIT_CONFIG_NOSYSTEM: '1',
    GIT_AUTHOR_NAME: 'Conformance',
    GIT_AUTHOR_EMAIL: 'conformance@example.invalid',
    GIT_COMMITTER_NAME: 'Conformance',
    GIT_COMMITTER_EMAIL: 'conformance@example.invalid',
    GIT_AUTHOR_DATE: GIT_DATE,
    GIT_COMMITTER_DATE: GIT_DATE,
  };
}

function git(world: Pick<World, 'gitConfig'>, cwd: string, ...args: string[]): string {
  return execFileSync('git', args, {
    cwd,
    env: gitEnv(world),
    encoding: 'utf8',
    windowsHide: true,
  });
}

function write(file: string, content: string): void {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, content);
}

const SCHEMA = `
  CREATE TABLE sessions (session_id TEXT PRIMARY KEY, pid INTEGER, cwd TEXT, agent_kind TEXT,
    agent_name TEXT, parent_id TEXT, session_file TEXT, started_at TEXT, last_seen TEXT,
    ended_at TEXT, state TEXT, heartbeat TEXT);
  CREATE TABLE events (id INTEGER PRIMARY KEY, ts TEXT, session_id TEXT, kind TEXT, tool TEXT,
    path TEXT, path_key TEXT, repo TEXT, checkout TEXT, is_main_checkout INTEGER, branch TEXT,
    intent TEXT);
  CREATE TABLE pending (checkout TEXT, session_id TEXT, branch TEXT, dirty INTEGER,
    unpushed INTEGER, not_in_main INTEGER, has_remote INTEGER, ts TEXT);
  CREATE TABLE notices (id INTEGER PRIMARY KEY, ts TEXT, to_session TEXT, from_session TEXT,
    rel_key TEXT, content TEXT, delivered INTEGER);
`;

function at(minutesAgo: number): string {
  return formatLedgerTime(BASE - minutesAgo * 60_000);
}

/** A process that only waits: a live session's pid that a stop may kill. */
function sleeper(): ChildProcess {
  return spawn(process.execPath, ['-e', 'setInterval(() => {}, 1000)'], {
    stdio: 'ignore',
    windowsHide: true,
  });
}

function writeActivityDb(world: World, livePid: number): void {
  const seen = formatLedgerTime(world.seenMs);
  const db = new DatabaseSync(world.db);
  db.exec('PRAGMA busy_timeout = 5000');
  db.exec(SCHEMA);
  const transcript = path.join(world.root, 'transcripts', 'live.jsonl');
  write(
    transcript,
    [
      { type: 'user', message: { role: 'user', content: 'Sửa lỗi đăng nhập' } },
      {
        type: 'assistant',
        message: { role: 'assistant', content: [{ type: 'text', text: 'Đã sửa xong phần đầu.' }] },
      },
    ]
      .map((line) => JSON.stringify(line))
      .join('\n') + '\n',
  );
  const session = db.prepare('INSERT INTO sessions VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)');
  session.run(
    S_LIVE,
    livePid,
    slashed(world.app),
    'main',
    'Main',
    null,
    transcript,
    at(30),
    seen,
    null,
    'working',
    seen,
  );
  session.run(
    S_BOARD,
    livePid,
    slashed(world.feature),
    'omp',
    'Board chat',
    null,
    null,
    at(20),
    seen,
    null,
    'idle',
    seen,
  );
  session.run(
    S_ENDED,
    null,
    slashed(world.app),
    'main',
    'Ended',
    null,
    null,
    at(120),
    at(60),
    at(60),
    'ended',
    at(60),
  );
  session.run(
    S_STOP,
    world.stopPid,
    slashed(world.lib),
    'main',
    'Stoppable',
    null,
    null,
    at(10),
    seen,
    null,
    'working',
    seen,
  );
  const event = db.prepare(
    'INSERT INTO events (ts, session_id, kind, tool, path, path_key, repo, checkout, is_main_checkout, branch, intent) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)',
  );
  const file = slashed(path.join(world.feature, 'a.txt'));
  event.run(
    at(5),
    S_BOARD,
    'edit',
    'Edit',
    file,
    file.toLowerCase(),
    slashed(world.app),
    slashed(world.feature),
    0,
    'feat/x',
    'sửa a',
  );
  db.close();
}

/** A pid no OS hands out: above every pid limit, so it never names a process. */
const NO_PROCESS_PID = 2_147_483_647;

/**
 * The stopped session's ledger row names a pid that stays dead. Its own pid is free again once the
 * process is gone, and Windows gives a free pid to a new process within seconds: the row then reads
 * as running in whichever world lost its pid.
 */
function retirePid(world: World): void {
  const db = new DatabaseSync(world.db);
  db.exec('PRAGMA busy_timeout = 5000');
  db.prepare('UPDATE sessions SET pid = ? WHERE session_id = ?').run(NO_PROCESS_PID, S_STOP);
  db.close();
}

/** The fake herdr's one agent pane, working in the feature worktree. */
function herdrAgent(
  world: World,
  overrides: Record<string, unknown> = {},
): Record<string, unknown> {
  return {
    pane_id: 'w1:p1',
    workspace_id: 'w1',
    agent: 'claude',
    agent_status: 'idle',
    name: 'claude-review',
    terminal_title: 'claude-review',
    terminal_title_stripped: 'claude-review',
    cwd: slashed(world.feature),
    focused: false,
    ...overrides,
  };
}

async function createWorld(): Promise<World> {
  const root = fs.realpathSync.native(fs.mkdtempSync(path.join(os.tmpdir(), 'pa-conf-proj-')));
  const home = path.join(root, 'home');
  const work = path.join(root, 'work');
  const origin = path.join(root, 'origin.git');
  const app = path.join(work, 'app');
  const feature = path.join(work, 'app.worktrees', 'feat-x');
  const lib = path.join(work, 'lib');
  const gitConfig = path.join(root, 'gitconfig');
  const guardRoots = path.join(root, 'guard-roots');
  for (const dir of [
    home,
    app,
    lib,
    guardRoots,
    path.join(home, '.omp', 'agent'),
    path.join(home, '.omp', 'scripts'),
  ]) {
    fs.mkdirSync(dir, { recursive: true });
  }
  for (const script of ['who.py', 'overlap.py', 'tool-usage.py']) {
    write(path.join(home, '.omp', 'scripts', script), '# conformance stand-in\n');
  }
  write(gitConfig, '');
  const env = { gitConfig };
  git(env, root, 'init', '--bare', '--initial-branch=main', origin);
  git(env, app, 'init', '--initial-branch=main');
  write(path.join(app, 'README.md'), '# app\n');
  write(path.join(app, 'a.txt'), 'one\ntwo\nthree\n');
  git(env, app, 'add', '.');
  git(env, app, 'commit', '-m', 'init');
  git(env, app, 'remote', 'add', 'origin', origin);
  git(env, app, 'push', 'origin', 'main');
  git(env, app, 'worktree', 'add', '-b', 'feat/x', feature);
  write(path.join(feature, 'a.txt'), 'one\nTWO\nthree\n');
  git(env, feature, 'commit', '-am', 'feat x');
  write(path.join(feature, 'a.txt'), 'one\nTWO\nthree\nfour\n');
  write(path.join(feature, 'new.txt'), 'mới\n');
  write(path.join(lib, 'notes.md'), 'không phải repo\n');
  const sleepers = [sleeper(), sleeper()];
  const herdr = new FakeHerdr();
  await herdr.listen();
  const coordinator = new FakeCoordinator();
  const workItems = new FakeWorkItems();
  const services = { coordinator, workItems };
  const key = (target: string) => slashed(target).toLowerCase();
  const world: World = {
    root,
    home,
    app,
    feature,
    lib,
    db: path.join(home, '.omp', 'agent', 'activity.db'),
    gitConfig,
    guardRoots,
    herdr,
    coordinator,
    workItems,
    company: {
      entries: () => [{ path: app, open: true }],
      servicesFor: (target: string) => (key(target) === key(app) ? services : undefined),
      servicesHolding: (id: string) => (coordinator.holds(id) ? services : null),
      ensure: async () => services,
    } as never,
    agents: [
      {
        sessionId: AGENT_SESSION,
        projectDir: feature,
        isWaiting: true,
        permissionSent: false,
        activeToolNames: new Map(),
        agentName: 'Reviewer',
      } as unknown as AgentState,
    ],
    sleepers,
    stopPid: sleepers[1]?.pid ?? 0,
    seenMs: Math.floor(Date.now() / 1000) * 1000,
  };
  writeActivityDb(world, sleepers[0]?.pid ?? 0);
  // The fixture's projects.json: fixed ids, so both implementations read the same tree.
  write(
    path.join(home, '.pixel-agents', 'projects.json'),
    JSON.stringify(
      {
        version: 1,
        projects: [
          {
            id: 'p-alpha',
            name: 'Alpha',
            color: 'var(--company-project-0)',
            order: 0,
            children: [
              {
                id: 'g-core',
                type: 'group',
                name: 'Lõi',
                children: [{ id: 'f-app', type: 'folder', path: app, name: 'app' }],
              },
              { id: 'f-lib', type: 'folder', path: lib, name: 'lib' },
            ],
          },
          { id: 'p-beta', name: 'Beta', color: 'var(--company-project-1)', order: 1, children: [] },
        ],
      },
      null,
      2,
    ),
  );
  herdr.reply('agent.list', () => ({ agents: [herdrAgent(world)] }));
  herdr.reply('workspace.list', () => ({
    type: 'workspace_list',
    workspaces: [{ workspace_id: 'w1', label: 'work', focused: true }],
  }));
  herdr.reply('tab.create', () => ({ type: 'tab_created', root_pane: { pane_id: 'w1:p9' } }));
  herdr.reply('agent.start', () => ({ type: 'ok' }));
  return world;
}

function destroyWorld(world: World): void {
  for (const child of world.sleepers) child.kill();
  void world.herdr.close();
  fs.rmSync(world.root, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
}

/** Paths under the world's root, pids, the last-seen time and ids minted per run read the same on every run. */
function norm<T>(value: T, world: World): T {
  const ids = new Map<string, string>();
  let text = JSON.stringify(value);
  for (const variant of [world.root, slashed(world.root), world.root.replace(/\\/g, '\\\\')]) {
    text = text.split(variant).join('<root>');
    text = text.split(variant.toLowerCase()).join('<root>');
  }
  for (const seen of [
    formatLedgerTime(world.seenMs),
    new Date(world.seenMs).toISOString(),
    String(world.seenMs),
  ])
    text = text.split(seen).join('<seen>');
  text = text
    .replace(/<root>\\\\/g, '<root>/')
    .replace(/\\\\/g, '/')
    .replace(/[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}/gi, (id) => {
      if (id.startsWith('00000000-0000-4000-8000-')) return id;
      if (!ids.has(id)) ids.set(id, `<id${ids.size}>`);
      return ids.get(id) ?? id;
    });
  // A pid only as a whole number: its digits may also sit inside a commit sha.
  for (const child of world.sleepers)
    if (child.pid !== undefined)
      text = text.replace(new RegExp(`(?<![0-9A-Za-z])${child.pid}(?![0-9A-Za-z])`, 'g'), '<pid>');
  return JSON.parse(text) as T;
}

function readProjectsJson(world: World): unknown {
  return JSON.parse(
    fs.readFileSync(path.join(world.home, '.pixel-agents', 'projects.json'), 'utf8'),
  );
}

interface Implementation {
  readonly name: string;
  readonly reference: boolean;
  start(
    world: World,
  ): Promise<{ seam: ProjectsSeam; runtime: ProjectRuntimePort; herdr: HerdrLink }>;
  stop(): Promise<void>;
}

/** Applies a world's env to this process while Node's implementation runs. */
function applyEnv(world: World): () => void {
  const values: Record<string, string> = {
    HOME: world.home,
    USERPROFILE: world.home,
    GIT_CONFIG_GLOBAL: world.gitConfig,
    GIT_CONFIG_NOSYSTEM: '1',
    PIXEL_AGENTS_GIT_GUARD_ROOTS: world.guardRoots,
  };
  const saved = new Map<string, string | undefined>();
  for (const [key, value] of Object.entries(values)) {
    saved.set(key, process.env[key]);
    process.env[key] = value;
  }
  return () => {
    for (const [key, value] of saved) {
      if (value === undefined) delete process.env[key];
      else process.env[key] = value;
    }
  };
}

function nodeImplementation(): Implementation {
  let restore: (() => void) | undefined;
  let cleanup: (() => void) | undefined;
  return {
    name: 'Node (projects/handler.ts + projectRuntime.ts)',
    reference: true,
    start: async (world) => {
      restore = applyEnv(world);
      const scripts = path.join(world.home, '.omp', 'scripts');
      const python: ProcessRunner = (_file, args, options) =>
        runProcess(process.execPath, [FAKE_PYTHON, ...args], options);
      const script =
        (name: string): ScriptRunner =>
        (argv, options) =>
          python('python', [path.join(scripts, name), ...argv], options);
      const ledger = new NodeLedgerService({
        source: openLedgerSource(world.db),
        git: createGitRunner(runProcess),
        overlap: script('overlap.py'),
        who: createWhoRunner(python, path.join(scripts, 'who.py')),
        now: Date.now,
        schedule: { setInterval, clearInterval },
        extraRepoPaths: () => [world.app],
        workspaceFor: async () => undefined,
        toolUsage: script('tool-usage.py'),
        toolUsageFile: path.join(world.home, '.omp', 'agent', 'tool-usage.json'),
      });
      const source = openLedgerSource(world.db);
      const ledgerTree = {
        projectTreeSource: source,
        projectTreeGit: createGitRunner(runProcess),
        close: () => source.close(),
      };
      const herdr = createHerdrLink({
        socketPath: world.herdr.endpoint,
        sleepRegistryFile: path.join(world.home, '.omp', 'agent', 'omp-ngu.json'),
        workspaceFor: async () => undefined,
      });
      herdr.start();
      const runtime = createProjectRuntime({
        company: world.company,
        ledger,
        ledgerTree,
        runProcess,
        herdr,
      });
      const progress = createTranscriptProgress();
      const sessionFacts = async (fileOrId: string) => {
        const file = await transcriptFile(fileOrId);
        return file === undefined ? {} : progress(file);
      };
      const tree = {
        ledger: source,
        git: ledgerTree.projectTreeGit,
        ...processLiveness,
        readRepo: (repo: string) => ledger.repoScan(repo),
        overlapScans: () => ledger.currentOverlapScans(),
        sessionFacts,
      };
      // What httpServer.ts hands the handler for a socket.
      const context = () => ({
        store: runtime.store,
        services: runtime.services,
        boardSessionFor: runtime.boardSessionFor,
        tree,
        agents: world.agents,
        herdrSessions: () => herdrProjectSessions(herdr.snapshot()),
      });
      const port: ProjectRuntimePort = {
        ...runtime,
        // What httpServer.ts agentSessions builds without a sessionNodes seam.
        sessionNodes: async () =>
          (
            await buildProjectTreeSnapshot(runtime.store, {
              ...tree,
              sessionsOnly: true,
              agents: world.agents,
              herdrSessions: () => herdrProjectSessions(herdr.snapshot()),
            })
          ).nodes,
      };
      cleanup = () => {
        herdr.stop();
        ledger.dispose();
        source.close();
      };
      const seam: ProjectsSeam = {
        handle: (msg, send, ctx) =>
          handleProjectMessage(msg, send, { ...context(), privileged: ctx.privileged }),
        socketClosed: () => undefined,
        runtime: () => port,
      };
      return { seam, runtime: port, herdr };
    },
    stop: async () => {
      cleanup?.();
      restore?.();
    },
  };
}

function rustEnv(world: World): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = {
    ...process.env,
    HOME: world.home,
    USERPROFILE: world.home,
    HERDR_SOCKET_PATH: world.herdr.endpoint,
    PA_HERDR_SLEEP_REGISTRY: path.join(world.home, '.omp', 'agent', 'omp-ngu.json'),
    PA_LEDGER_PYTHON: JSON.stringify([process.execPath, FAKE_PYTHON]),
    GIT_CONFIG_GLOBAL: world.gitConfig,
    GIT_CONFIG_NOSYSTEM: '1',
    PIXEL_AGENTS_GIT_GUARD_ROOTS: world.guardRoots,
  };
  delete env.HERDR_SESSION;
  return env;
}

function rustImplementation(): Implementation {
  let rust: RustServe | undefined;
  let herdr: HerdrLink | undefined;
  return {
    name: 'stub + Rust (pa-services projects)',
    reference: false,
    start: async (world) => {
      const serve = await startServe(rustEnv(world), SERVICES);
      serve.client.close();
      // The host always names a generation; Rust runs no request for a peer without one.
      const client = await connectAgain(serve, 1);
      rust = { ...serve, client };
      rustLedger(client, {
        extraRepoPaths: () => [world.app],
        workspaceFor: async () => undefined,
      });
      herdr = herdrLinkFor(client, true, { workspaceFor: async () => undefined });
      await stubReady(herdr);
      herdr.start();
      storesBuilt.mockClear();
      const factory = rustProjects;
      if (factory === undefined) throw new Error('rustProjects is still the placeholder');
      const seam = factory(client);
      const runtime = seam.runtime({ company: world.company, agents: () => world.agents });
      return { seam, runtime, herdr };
    },
    stop: async () => {
      herdr?.stop();
      await stopServe(rust);
    },
  };
}

/** One socket's conversation with a seam. */
function socket(seam: ProjectsSeam, socketId: string, privileged = true) {
  const inbox: Reply[] = [];
  const send = (message: ServerMessage) => void inbox.push(message as unknown as Reply);
  return {
    inbox,
    claims: (msg: Record<string, unknown>) => seam.handle(msg, send, { privileged, socketId }),
    /** Sends a request and waits for its replies, up to the one \`last\` accepts. */
    async ask(
      msg: Record<string, unknown>,
      last: (reply: Reply) => boolean = () => true,
    ): Promise<Reply[]> {
      const before = inbox.length;
      expect(seam.handle(msg, send, { privileged, socketId })).toBe(true);
      await vi.waitFor(() => expect(inbox.slice(before).some(last)).toBe(true), {
        timeout: 60_000,
        interval: 25,
      });
      const replies = inbox.slice(before);
      return replies.slice(0, replies.findIndex(last) + 1);
    },
  };
}

const isFullTree = (reply: Reply) => reply.type === 'projectTreeSnapshot' && reply.partial !== true;
const isResult = (reply: Reply) => reply.type === 'projectCommandResult';
/** The full snapshot and every other reply but the partial ones (whether one is sent is a matter of timing). */
const settled = (replies: Reply[]) =>
  replies.filter((reply) => !(reply.type === 'projectTreeSnapshot' && reply.partial === true));

const reference = new Map<string, unknown>();
const implementations: Implementation[] = [
  nodeImplementation(),
  ...(hasRust ? [rustImplementation()] : []),
];

function projectsConformance(implementation: Implementation): void {
  describe(`projects conformance: ${implementation.name}`, () => {
    let world: World;
    let seam: ProjectsSeam;
    let runtime: ProjectRuntimePort;
    let sock: ReturnType<typeof socket>;
    /** Records the reference value, or checks this one equals it. */
    const same = (key: string, value: unknown) => {
      const normalized = norm(value, world);
      if (implementation.reference) reference.set(key, normalized);
      else expect(normalized).toEqual(reference.get(key));
    };
    const tree = async (requestId: string): Promise<ProjectTreeNode[]> => {
      const replies = await sock.ask({ type: 'projectTreeRequest', requestId }, isFullTree);
      return (replies.at(-1)?.nodes ?? []) as ProjectTreeNode[];
    };

    beforeAll(async () => {
      world = await createWorld();
      ({ seam, runtime } = await implementation.start(world));
      sock = socket(seam, 'sock-a');
      // herdr's roster is in before the first tree: both implementations show the pane.
      await vi.waitFor(
        () => expect(world.herdr.requestsTo('agent.list').length).toBeGreaterThan(0),
        { timeout: 30_000 },
      );
    }, 600_000);

    afterAll(async () => {
      await implementation.stop();
      destroyWorld(world);
    });

    it('TC-CONF-PROJ-01 tree: projects, groups, folders, repos, checkouts and every session kind', async () => {
      await vi.waitFor(
        async () => {
          const nodes = await tree(rid(1));
          expect(nodes.some((node) => node.kind === 'session' && node.agentKind === 'herdr')).toBe(
            true,
          );
        },
        { timeout: 30_000, interval: 500 },
      );
      await new Promise((resolve) => setTimeout(resolve, 3_100));
      const nodes = await tree(rid(2));
      for (const kind of ['project', 'group', 'folder', 'repository', 'checkout', 'session']) {
        expect(nodes.some((node) => node.kind === kind)).toBe(true);
      }
      same('tree', nodes);
    }, 120_000);

    it('TC-CONF-PROJ-02 nodes: create, rename, move and delete every node type; projects.json follows', async () => {
      const steps: Record<string, unknown>[] = [
        { type: 'projectNodeCreate', requestId: rid(10), kind: 'project', name: 'Gamma' },
        {
          type: 'projectNodeCreate',
          requestId: rid(11),
          kind: 'group',
          parentId: 'p-beta',
          name: 'Nhóm B',
        },
        {
          type: 'projectNodeCreate',
          requestId: rid(12),
          kind: 'folder',
          parentId: 'p-beta',
          name: 'x',
          path: world.lib,
        },
        {
          type: 'projectNodeCreate',
          requestId: rid(13),
          kind: 'folder',
          parentId: 'p-beta',
          name: 'x',
          path: '  ',
        },
        {
          type: 'projectNodeCreate',
          requestId: rid(14),
          kind: 'group',
          parentId: 'nope',
          name: 'Lạc',
        },
        { type: 'projectNodeUpdate', requestId: rid(15), nodeId: 'p-beta', name: 'Beta mới' },
        { type: 'projectNodeUpdate', requestId: rid(16), nodeId: 'g-core', name: 'Lõi mới' },
        { type: 'projectNodeUpdate', requestId: rid(17), nodeId: 'f-lib', name: 'Thư viện' },
        { type: 'projectNodeUpdate', requestId: rid(18), nodeId: 'missing', name: 'x' },
        { type: 'projectNodeMove', requestId: rid(19), nodeId: 'p-beta', index: 0 },
        {
          type: 'projectNodeMove',
          requestId: rid(20),
          nodeId: 'f-lib',
          parentId: 'g-core',
          index: 0,
        },
        { type: 'projectNodeDelete', requestId: rid(21), nodeId: 'missing' },
      ];
      const results: Reply[] = [];
      for (const step of steps) {
        const replies = await sock.ask(
          step,
          (reply) => isFullTree(reply) || (isResult(reply) && reply.ok === false),
        );
        results.push(...settled(replies).filter(isResult));
      }
      same('nodes.results', results);
      same('nodes.file', readProjectsJson(world));
      // Deleting what the steps made: a group, a folder and a project.
      const created = results.filter((reply) => reply.ok === true && reply.nodeId !== undefined);
      for (const [index, reply] of created.slice(0, 3).reverse().entries()) {
        const deleted = await sock.ask(
          { type: 'projectNodeDelete', requestId: rid(22 + index), nodeId: reply.nodeId },
          (answer) => isFullTree(answer) || (isResult(answer) && answer.ok === false),
        );
        same(`nodes.delete.${index}`, settled(deleted).filter(isResult));
      }
      same('nodes.final', readProjectsJson(world));
      same('nodes.tree', await tree(rid(29)));
    }, 120_000);

    it('TC-CONF-PROJ-03 settings: read, set and clear per Project and folder; open folders get the values', async () => {
      const read = async (n: number, nodeId: string) =>
        (await sock.ask({ type: 'projectSettingsRequest', requestId: rid(n), nodeId }))[0];
      same('settings.project', await read(30, 'p-alpha'));
      const results: Reply[] = [];
      for (const [n, msg] of [
        [31, { scope: 'project', nodeId: 'p-alpha', field: 'maxParallel', value: 3 }],
        [32, { scope: 'folder', nodeId: 'f-app', field: 'engineWorker', value: 'claude' }],
        [33, { scope: 'project', nodeId: 'p-alpha', field: 'maxParallel', value: 999 }],
        [
          34,
          {
            scope: 'project',
            nodeId: 'p-alpha',
            field: 'worktreePrepare',
            value: {
              argv: [process.execPath, '-e', "require('fs').writeFileSync('prepared.txt','ok')"],
              timeoutMs: 30_000,
            },
          },
        ],
      ] as const) {
        results.push(
          ...(await sock.ask({ type: 'projectSettingsSet', requestId: rid(n), ...msg })),
        );
      }
      results.push(
        ...(await sock.ask({
          type: 'projectSettingsClear',
          requestId: rid(35),
          scope: 'folder',
          nodeId: 'f-app',
          field: 'engineWorker',
        })),
      );
      same(
        'settings.results',
        results.map((reply) => ({ ...reply, value: undefined })),
      );
      same('settings.folder', await read(36, 'f-app'));
      same('settings.applied', world.workItems.applied);
      // refreshSettings reapplies inherited values to every open folder.
      world.workItems.applied.length = 0;
      await runtime.refreshSettings();
      same('settings.refreshed', world.workItems.applied);
      const file = path.join(world.home, '.pixel-agents', 'project-settings.json');
      same('settings.file', JSON.parse(fs.readFileSync(file, 'utf8')));
    }, 120_000);

    it('TC-CONF-PROJ-04 git reads: diff of every scope, merge preview and branch compare', async () => {
      const replies: Reply[] = [];
      for (const [n, msg] of [
        [
          40,
          { type: 'projectDiffRequest', checkout: world.feature, scope: 'uncommitted', sha: '' },
        ],
        [41, { type: 'projectDiffRequest', checkout: world.feature, scope: 'branch', sha: '' }],
        [42, { type: 'projectDiffRequest', checkout: world.app, scope: 'commit', sha: 'HEAD' }],
        [
          43,
          {
            type: 'projectDiffRequest',
            checkout: path.join(world.root, 'elsewhere'),
            scope: 'uncommitted',
            sha: '',
          },
        ],
        [
          44,
          {
            type: 'projectMergePreviewRequest',
            repo: world.app,
            branchA: 'main',
            branchB: 'feat/x',
          },
        ],
        [
          45,
          {
            type: 'projectBranchCompareRequest',
            repo: world.app,
            branchA: 'main',
            branchB: 'feat/x',
          },
        ],
        [
          46,
          {
            type: 'projectBranchCompareRequest',
            repo: world.app,
            branchA: 'main',
            branchB: 'missing',
          },
        ],
      ] as const) {
        replies.push(...(await sock.ask({ ...msg, requestId: rid(n) })));
      }
      same('git', replies);
    }, 120_000);

    it('TC-CONF-PROJ-05 comment: a board session gets it through its coordinator; bad ones are refused', async () => {
      const comment = (n: number, receivingSessionId: string, content = 'Đổi tên biến này') => ({
        type: 'projectComment',
        requestId: rid(n),
        checkout: world.feature,
        file: 'a.txt',
        line: 2,
        snippet: 'TWO',
        content,
        receivingSessionId,
      });
      const replies = [
        ...(await sock.ask(comment(50, AGENT_SESSION))),
        ...(await sock.ask(comment(51, 'nobody'))),
        ...(await sock.ask(comment(52, AGENT_SESSION, '   '))),
      ];
      same('comment.replies', replies);
      same('comment.coordinator', world.coordinator.calls);
    }, 60_000);

    it('TC-CONF-PROJ-06 session start: an omp chat in the folder, a claude agent in a new worktree (TC-RR-ORDER-01)', async () => {
      const nodes = await tree(rid(60));
      const checkout = nodes.find(
        (node) => node.kind === 'checkout' && slashed(node.path ?? '') === slashed(world.app),
      );
      expect(checkout).toBeDefined();
      world.coordinator.calls.length = 0;
      const chat = await sock.ask(
        {
          type: 'projectSessionStart',
          requestId: rid(61),
          nodeId: checkout?.id,
          engine: 'omp',
          worktree: 'shared',
          taskName: 'Chat',
          initialPrompt: 'Xin chào',
        },
        isFullTree,
      );
      same('start.chat', settled(chat));
      // The chat's native session is a ledger session in the repo: the tree sent right after the start
      // already names its board session (the replica came back with openNewChat's answer).
      const after = chat.at(-1)?.nodes as ProjectTreeNode[];
      expect(
        after.find((node) => node.kind === 'session' && node.sessionId === S_LIVE)?.boardSessionId,
      ).toBe('board-3');
      same('start.coordinator', world.coordinator.calls);
      const agent = await sock.ask(
        {
          type: 'projectSessionStart',
          requestId: rid(62),
          nodeId: checkout?.id,
          engine: 'claude',
          worktree: 'separate',
          taskName: 'Sửa lỗi A',
          initialPrompt: '',
        },
        isFullTree,
      );
      same(
        'start.agent',
        settled(agent).filter((reply) => reply.type !== 'projectTreeSnapshot'),
      );
      const created = path.join(world.root, 'work', 'app.worktrees', 'sua-loi-a');
      expect(fs.readFileSync(path.join(created, 'prepared.txt'), 'utf8')).toBe('ok');
      same(
        'start.herdr',
        world.herdr.requests.filter((request) =>
          ['tab.create', 'agent.start'].includes(request.method),
        ),
      );
      same(
        'start.refused',
        await sock.ask({
          type: 'projectSessionStart',
          requestId: rid(63),
          nodeId: 'missing',
          engine: 'omp',
          worktree: 'shared',
          taskName: 'x',
          initialPrompt: '',
        }),
      );
    }, 180_000);

    it("TC-CONF-PROJ-07 prepareWorktree runs the folder's effective setup script; refreshSettings and warm resolve", async () => {
      const target = path.join(world.root, 'work', 'prepared-here');
      fs.mkdirSync(target, { recursive: true });
      await runtime.prepareWorktree({ folder: world.app, repo: world.app, worktree: target });
      expect(fs.readFileSync(path.join(target, 'prepared.txt'), 'utf8')).toBe('ok');
      await expect(
        runtime.prepareWorktree({ folder: world.lib, repo: world.lib, worktree: target }),
      ).resolves.toBeUndefined();
      await expect(runtime.warm()).resolves.toBeUndefined();
    }, 120_000);

    it("TC-CONF-PROJ-08 sessions: stopped page, stop kills the session's process, wake reopens the board chat", async () => {
      same(
        'stopped',
        await sock.ask({ type: 'projectStoppedRequest', requestId: rid(80), limit: 10 }),
      );
      const stopped = await sock.ask({
        type: 'projectSessionStop',
        requestId: rid(81),
        sessionId: S_STOP,
      });
      same('stop', stopped);
      await vi.waitFor(() => expect(processAlive(world.stopPid)).toBe(false), { timeout: 15_000 });
      retirePid(world);
      world.coordinator.sessions.push({
        id: 'board-ended',
        status: 'parked',
        runEpoch: 2,
        nativeSessionId: S_ENDED,
      });
      world.coordinator.calls.length = 0;
      // A wake answers its result, then the tree; wait for the tree so it never lands in the
      // next request's replies (Rust's tree comes well after the result on a slow runner). The
      // tree itself is not compared: the stopped session reads running or ended depending on
      // when each side last read its process (PROJ-01 and PROJ-11 compare trees).
      const woken = await sock.ask(
        { type: 'projectSessionWake', requestId: rid(82), sessionId: S_ENDED, prompt: 'tiếp' },
        isFullTree,
      );
      same(
        'wake',
        woken.filter((reply) => reply.type !== 'projectTreeSnapshot'),
      );
      same('wake.coordinator', world.coordinator.calls);
      same(
        'wake.refused',
        await sock.ask({
          type: 'projectSessionWake',
          requestId: rid(83),
          sessionId: S_LIVE,
          prompt: '',
        }),
      );
    }, 120_000);

    it("TC-CONF-PROJ-09 image save: kept under the home's attachments; a bad image is refused", async () => {
      const png = Buffer.from('89504e470d0a1a0a0000000d49484452', 'hex').toString('base64');
      const saved = await sock.ask({
        type: 'projectImageSave',
        requestId: rid(90),
        fileName: 'a.png',
        mediaType: 'image/png',
        dataBase64: png,
      });
      expect(saved[0]?.type).toBe('projectImageSaved');
      expect(fs.existsSync(String(saved[0]?.path))).toBe(true);
      same('image.saved', { ...saved[0], path: path.dirname(String(saved[0]?.path)) });
      same(
        'image.refused',
        await sock.ask({
          type: 'projectImageSave',
          requestId: rid(91),
          fileName: 'a.png',
          mediaType: 'image/png',
          dataBase64: '',
        }),
      );
    }, 60_000);

    it('TC-CONF-PROJ-10 agent sessions: the session tree without its git scan', async () => {
      const nodes = await runtime.sessionNodes?.();
      expect(nodes?.length).toBeGreaterThan(0);
      same('sessionNodes', nodes);
    }, 60_000);

    it('TC-CONF-PROJ-11 per-socket refresh: a herdr event and a ledger event reach the next refresh', async () => {
      world.herdr.reply('agent.list', () => ({
        agents: [
          herdrAgent(world),
          herdrAgent(world, {
            pane_id: 'w1:p2',
            name: 'claude-two',
            terminal_title: 'claude-two',
            terminal_title_stripped: 'claude-two',
            cwd: slashed(world.app),
          }),
        ],
      }));
      world.herdr.push('agent_status_changed', { pane_id: 'w1:p2', agent_status: 'working' });
      const db = new DatabaseSync(world.db);
      db.exec('PRAGMA busy_timeout = 5000');
      db.prepare('INSERT INTO sessions VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)').run(
        'sess-new-0005',
        world.sleepers[0]?.pid ?? 0,
        slashed(world.app),
        'main',
        'New',
        null,
        null,
        at(1),
        formatLedgerTime(world.seenMs),
        null,
        'working',
        formatLedgerTime(world.seenMs),
      );
      db.close();
      await vi.waitFor(
        async () => {
          await new Promise((resolve) => setTimeout(resolve, 3_100));
          const nodes = (
            await sock.ask(
              { type: 'projectTreeRequest', requestId: 'project-tree-refresh' },
              isFullTree,
            )
          ).at(-1)?.nodes as ProjectTreeNode[];
          expect(nodes.some((node) => node.sessionId === 'sess-new-0005')).toBe(true);
          expect(
            nodes.some((node) => node.herdrPaneId === 'w1:p2' || node.sessionId === 'w1:p2'),
          ).toBe(true);
          // Killed in PROJ-08 and never closed in the ledger: its dead process is what ends it.
          expect(nodes.find((node) => node.sessionId === S_STOP)?.state).toBe('ended');
        },
        { timeout: 60_000, interval: 100 },
      );
      same(
        'refresh',
        (
          await sock.ask(
            { type: 'projectTreeRequest', requestId: 'project-tree-refresh' },
            isFullTree,
          )
        ).at(-1),
      );
    }, 120_000);

    it("TC-CONF-PROJ-12 an unprivileged socket is refused in Node; another family's message is not claimed", async () => {
      const guest = socket(seam, 'sock-guest', false);
      const refused = [
        ...(await guest.ask({ type: 'projectTreeRequest', requestId: rid(120) })),
        ...(await guest.ask({
          type: 'projectMergePreviewRequest',
          requestId: rid(121),
          repo: 'r',
          branchA: 'a',
          branchB: 'b',
        })),
        ...(await guest.ask({ type: 'projectStoppedRequest', requestId: rid(122) })),
      ];
      same('refused', refused);
      expect(sock.claims({ type: 'fleetRequest', requestId: rid(123) })).toBe(false);
      expect(sock.claims({ type: 'libraryAccountsRequest', requestId: rid(124) })).toBe(false);
    });

    describe('a pid the OS gave to another process', () => {
      const S_RECYCLED = 'sess-recycled-0006';
      const S_RESUMED = 'sess-resumed-0007';
      const S_UNTIMED = 'sess-untimed-0008';
      const pids = new Map<string, number>();

      beforeAll(async () => {
        const db = new DatabaseSync(world.db);
        db.exec('PRAGMA busy_timeout = 5000');
        const add = async (id: string, started: string | null, seen: () => string | null) => {
          const child = sleeper();
          world.sleepers.push(child);
          await once(child, 'spawn');
          pids.set(id, child.pid ?? 0);
          const last = seen();
          db.prepare('INSERT INTO sessions VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)').run(
            id,
            child.pid ?? 0,
            slashed(world.lib),
            'main',
            id,
            null,
            null,
            started,
            last,
            null,
            'working',
            last,
          );
        };
        // Last heard from an hour before the process now holding its pid started.
        await add(S_RECYCLED, at(90), () => at(60));
        // Resumed: an old session whose new process wrote to the ledger again.
        await add(S_RESUMED, at(90), () => formatLedgerTime(Date.now()));
        // Nothing to compare the process with.
        await add(S_UNTIMED, null, () => null);
        db.close();
      });

      it('TC-CONF-PROJ-17 the session reads as ended; a resumed one and one without times stay running', async () => {
        await new Promise((resolve) => setTimeout(resolve, 3_100));
        const nodes = await tree(rid(170));
        const stateOf = (id: string) => nodes.find((node) => node.sessionId === id)?.state;
        expect(stateOf(S_RECYCLED)).toBe('ended');
        const states = [S_RECYCLED, S_RESUMED, S_UNTIMED].map(stateOf);
        expect(states[1]).toBe(nodes.find((node) => node.sessionId === S_LIVE)?.state);
        expect(states[2]).toBe(states[1]);
        same('recycled.states', states);
        const [page] = await sock.ask({
          type: 'projectStoppedRequest',
          requestId: rid(171),
          limit: 50,
          query: 'sess-re',
        });
        expect((page?.items as ProjectTreeNode[]).map((item) => item.sessionId)).toEqual([
          S_RECYCLED,
        ]);
        same('recycled.stopped', page);
      }, 120_000);

      it('TC-CONF-PROJ-18 stop never kills a process it cannot prove is the session', async () => {
        const stop = async (n: number, sessionId: string) =>
          (await sock.ask({ type: 'projectSessionStop', requestId: rid(n), sessionId }))[0];
        const recycled = await stop(180, S_RECYCLED);
        const untimed = await stop(181, S_UNTIMED);
        // Long enough for a kill sent in the background to land.
        await new Promise((resolve) => setTimeout(resolve, 2_000));
        expect(processAlive(pids.get(S_RECYCLED) ?? 0)).toBe(true);
        expect(processAlive(pids.get(S_UNTIMED) ?? 0)).toBe(true);
        expect(recycled).toMatchObject({
          ok: false,
          reason: 'Tiến trình của phiên đã dừng: mã tiến trình của nó nay thuộc chương trình khác.',
        });
        expect(untimed).toMatchObject({
          ok: false,
          reason: 'Không xác minh được tiến trình này có phải của phiên hay không nên không dừng.',
        });
        const resumed = await stop(182, S_RESUMED);
        expect(resumed).toMatchObject({ ok: true });
        await vi.waitFor(() => expect(processAlive(pids.get(S_RESUMED) ?? 0)).toBe(false), {
          timeout: 15_000,
        });
        same('recycled.stop', [recycled, untimed, resumed]);
      }, 120_000);
    });

    if (!implementation.reference) {
      it('TC-CONF-PROJ-OWNER-01 no ProjectStore is built in Node when projects is listed', () => {
        expect(storesBuilt).not.toHaveBeenCalled();
        expect(runtime.store).toBeUndefined();
      });
    }
  });
}

for (const implementation of implementations) projectsConformance(implementation);

describe.skipIf(!hasRust)(
  'projects stub + rust: pipe drops and the end of a Node generation',
  () => {
    const handle = (callId: string, requestId: string) => ({
      callId,
      socketId: 'sock-pipe',
      msg: { type: 'projectSettingsRequest', requestId, nodeId: 'p-alpha' },
    });

    it('TC-CONF-PROJ-13 replies sent while the pipe was down are read back by status; a resent call id runs once', async () => {
      const world = await createWorld();
      const serve = await startServe(rustEnv(world), SERVICES);
      serve.client.close();
      // Each connection resyncs as the host does (`$nodeReplica` at attach and every resync):
      // a reverse call the drop left unknown waits for it to be sent again.
      let replicaVersion = 0;
      const connect = async () => {
        const next = await connectAgain(serve, 1);
        await next.call('projects.$nodeReplica', { version: ++replicaVersion });
        return next;
      };
      let client = await connect();
      try {
        // Admitted, then the pipe drops while the request's reverse call is out: on every platform
        // the server sees the drop before the next connection (a Unix socket tells it late).
        const first = client;
        const asked = new Promise<void>((resolve) => {
          first.handle('projects.folderSettings', () => {
            first.close();
            resolve();
            return new Promise(() => {});
          });
        });
        await client.call('projects.handle', handle('lost-1', rid(130)));
        await asked;
        client.close();
        client = await connect();
        let status: {
          calls: {
            state: string;
            replies?: { index: number; message?: Reply; final: boolean }[];
          }[];
        } = { calls: [] };
        await vi.waitFor(
          async () => {
            status = await client.call('projects.status', {
              calls: [{ callId: 'lost-1', from: 0 }],
            });
            expect(status.calls[0]?.state).toBe('done');
          },
          { timeout: 30_000, interval: 100 },
        );
        const replies = status.calls[0]?.replies ?? [];
        expect(replies.map((frame) => [frame.index, frame.message?.type, frame.final])).toEqual([
          [0, 'projectSettings', false],
          [1, undefined, true],
        ]);
        // Sent again under the same id after the drop: admitted, not run a second time.
        await client.call('projects.handle', handle('lost-1', rid(130)));
        const again = (await client.call('projects.status', {
          calls: [{ callId: 'lost-1', from: 0 }],
        })) as typeof status;
        expect(again.calls[0]?.replies).toHaveLength(2);
        // Read from the next undelivered index: only what is left.
        const rest = (await client.call('projects.status', {
          calls: [{ callId: 'lost-1', from: 1 }],
        })) as typeof status;
        expect(rest.calls[0]?.replies?.map((frame) => frame.final)).toEqual([true]);
        // An id Rust never ran is unknown: the stub answers the generic failure.
        const unknown = (await client.call('projects.status', {
          calls: [{ callId: 'never', from: 0 }],
        })) as typeof status;
        expect(unknown.calls[0]?.state).toBe('unknown');
      } finally {
        client.close();
        await stopServe(serve);
        destroyWorld(world);
      }
    }, 600_000);

    it('TC-CONF-PROJ-15 a request too big for the pipe gets its generic failure and the pipe stays up', async () => {
      const world = await createWorld();
      const impl = rustImplementation();
      try {
        const { seam } = await impl.start(world);
        const sock = socket(seam, 'sock-big');
        const huge = 'x'.repeat(17 * 1024 * 1024);
        const [refused] = await sock.ask({
          type: 'projectComment',
          requestId: rid(150),
          checkout: world.feature,
          file: 'a.txt',
          line: 1,
          snippet: '',
          content: huge,
          receivingSessionId: AGENT_SESSION,
        });
        expect(refused).toMatchObject({
          type: 'projectCommandResult',
          requestId: rid(150),
          ok: false,
        });
        // The next request still reaches Rust over the same pipe.
        const [settings] = await sock.ask({
          type: 'projectSettingsRequest',
          requestId: rid(151),
          nodeId: 'p-alpha',
        });
        expect(settings?.type).toBe('projectSettings');
      } finally {
        await impl.stop();
        destroyWorld(world);
      }
    }, 600_000);

    it('TC-CONF-PROJ-16 a request past the frame limit only in UTF-8 bytes gets its generic failure and the pipe stays up', async () => {
      const world = await createWorld();
      const impl = rustImplementation();
      try {
        const { seam } = await impl.start(world);
        const sock = socket(seam, 'sock-big-utf8');
        // 3 bytes each in UTF-8: about 5.6 Mi UTF-16 units, past 16 MiB on the pipe.
        const huge = 'ệ'.repeat(5_600_000);
        const [refused] = await sock.ask({
          type: 'projectComment',
          requestId: rid(152),
          checkout: world.feature,
          file: 'a.txt',
          line: 1,
          snippet: '',
          content: huge,
          receivingSessionId: AGENT_SESSION,
        });
        expect(refused).toMatchObject({
          type: 'projectCommandResult',
          requestId: rid(152),
          ok: false,
        });
        const [settings] = await sock.ask({
          type: 'projectSettingsRequest',
          requestId: rid(153),
          nodeId: 'p-alpha',
        });
        expect(settings?.type).toBe('projectSettings');
      } finally {
        await impl.stop();
        destroyWorld(world);
      }
    }, 600_000);

    it('TC-CONF-PROJ-14 after its generation closed, or without one, a frame is refused and runs nothing', async () => {
      const world = await createWorld();
      const serve = await startServe(rustEnv(world), SERVICES);
      try {
        const anonymous = await serve.client
          .call('projects.handle', handle('g-0', rid(140)))
          .catch((error: unknown) => error);
        expect((anonymous as RustRpcError).code).toBe('not_connected');
        serve.client.close();
        const old = await connectAgain(serve, 7);
        await old.call('serve.closeGeneration', [7]);
        const before = fs.readFileSync(
          path.join(world.home, '.pixel-agents', 'projects.json'),
          'utf8',
        );
        const late = await old
          .call('projects.handle', {
            callId: 'g-1',
            socketId: 'sock-gen',
            msg: { type: 'projectNodeCreate', requestId: rid(141), kind: 'project', name: 'Muộn' },
          })
          .catch((error: unknown) => error);
        expect((late as RustRpcError).code).toBe('not_connected');
        await new Promise((resolve) => setTimeout(resolve, 500));
        expect(
          fs.readFileSync(path.join(world.home, '.pixel-agents', 'projects.json'), 'utf8'),
        ).toBe(before);
        old.close();
      } finally {
        await stopServe(serve);
        destroyWorld(world);
      }
    }, 600_000);
  },
);

describe('TC-PROJECTS-FILES-01 projects.json: each side reads what the other wrote', () => {
  it.skipIf(!hasRust)(
    'Node reads the file Rust wrote, Rust reads the file Node wrote',
    async () => {
      const world = await createWorld();
      const restore = applyEnv(world);
      let rust: RustServe | undefined;
      try {
        // Node writes: a project with a folder.
        const store = new ProjectStore({
          filePath: path.join(world.home, '.pixel-agents', 'projects.json'),
          recentFolders: () => [],
        });
        const project = await store.createProject('Từ Node');
        const other = path.join(world.root, 'work', 'other');
        fs.mkdirSync(other, { recursive: true });
        await store.addFolder(project.id, other);
        const serve = await startServe(rustEnv(world), SERVICES);
        serve.client.close();
        const client = await connectAgain(serve, 1);
        rust = { ...serve, client };
        rustLedger(client, {});
        const factory = rustProjects;
        if (factory === undefined) throw new Error('rustProjects is still the placeholder');
        const seam = factory(client);
        seam.runtime({ company: world.company, agents: () => [] });
        const sock = socket(seam, 'files');
        const nodes = (
          await sock.ask({ type: 'projectTreeRequest', requestId: rid(130) }, isFullTree)
        ).at(-1)?.nodes as ProjectTreeNode[];
        expect(nodes.find((node) => node.id === project.id)?.name).toBe('Từ Node');
        // Rust writes: a rename and a group; Node's store reads both.
        await sock.ask(
          { type: 'projectNodeUpdate', requestId: rid(131), nodeId: project.id, name: 'Từ Rust' },
          isFullTree,
        );
        await sock.ask(
          {
            type: 'projectNodeCreate',
            requestId: rid(132),
            kind: 'group',
            parentId: project.id,
            name: 'Nhóm Rust',
          },
          isFullTree,
        );
        const state = await new ProjectStore({
          filePath: path.join(world.home, '.pixel-agents', 'projects.json'),
          recentFolders: () => [],
        }).load();
        const read = state.projects.find((candidate) => candidate.id === project.id);
        expect(read?.name).toBe('Từ Rust');
        expect(read?.children.map((child) => child.name)).toEqual(['other', 'Nhóm Rust']);
      } finally {
        await stopServe(rust);
        restore();
        destroyWorld(world);
      }
    },
    600_000,
  );
});

describe('TC-CONF-PROJ-NORM-01 normalization', () => {
  it('a pid is replaced only as a whole number, never inside a sha that holds its digits', () => {
    const world = {
      root: path.join(os.tmpdir(), 'pa-norm-root'),
      sleepers: [{ pid: 8172 }],
      seenMs: BASE,
    };
    const sha = 'caeb0d481cd8172c68239d3a72f29d7f7bce773f';
    expect(norm({ sha, text: 'pid 8172 ended' }, world as unknown as World)).toEqual({
      sha,
      text: 'pid <pid> ended',
    });
  });
});
