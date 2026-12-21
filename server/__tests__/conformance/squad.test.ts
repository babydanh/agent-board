/**
 * Conformance suite of the squad (task 3.8, design §12b.4.9): one set of cases run against Node's
 * `startSquad` and against the stub over the Rust `squad` service. Each arm runs the folder's work
 * items the same way (Node's `startWorkItems`, or the Rust `workItems` slice the Rust squad reaches
 * in process). The coordinator and the leader runner are fakes on the Node side in both arms (Rust
 * reaches the leader by a reverse call); every case uses sessions only, so no herdr, omp, claude or
 * agy process runs. HOME and USERPROFILE point at a temp folder, PATH holds only the contract's fake
 * CLIs, and the folder's namespace dir is the one `CompanyOwnership` reads under that temp HOME.
 */
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { type Fakes, installFakes } from '../../../contract/src/fakes.js';
import type { CompanySquadMessage, ServerMessage } from '../../../core/src/messages.js';
import { CompanyError } from '../../src/company/companyError.js';
import { CompanyOwnership } from '../../src/company/companyOwnership.js';
import { companyNamespaceDir, resolveWorkspaceKey } from '../../src/company/companyStore.js';
import { parseSquadFile } from '../../src/company/squad/squadModel.js';
import type { LeaderLive, LeaderRunner } from '../../src/company/squad/squadRunner.js';
import { SquadLeaderError } from '../../src/company/squad/squadRunner.js';
import {
  type SquadWiring,
  type SquadWiringOptions,
  startSquad,
} from '../../src/company/squad/squadWiring.js';
import {
  NO_LEDGER,
  startWorkItems,
  type WorkItemCoordinator,
  type WorkItemWiring,
  type WorkItemWiringOptions,
} from '../../src/company/workItems/workItemWiring.js';
import { RustRpcClient, RustRpcError } from '../../src/rust/rpcClient.js';
import { rustSquad } from '../../src/rust/squad.js';
import { rustWorkItems } from '../../src/rust/workItems.js';
import { hasRust, type RustServe, startServe, stopServe } from './rustServe.js';

const CONTRACT_FAKES = fileURLToPath(new URL('../../../contract/fakes/bin', import.meta.url));
const SERVICES = 'herdr,ledger,runners,workItems,squad';
const GENERATION = 1;
const WAIT_MS = 15_000;
const SQUAD_FILE = 'squad-runs.json';
const LOCK_FILE = 'rust-instance.lock';

vi.setConfig({ testTimeout: 90_000 });

const sleep = (ms: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms));

async function until<T>(what: string, read: () => T | undefined | false, ms = WAIT_MS): Promise<T> {
  const deadline = Date.now() + ms;
  for (;;) {
    const value = read();
    if (value !== undefined && value !== false) return value;
    if (Date.now() > deadline) throw new Error('timed out waiting for ' + what);
    await sleep(25);
  }
}

interface Gate<T> {
  promise: Promise<T>;
  resolve(value: T): void;
  reject(error: Error): void;
}

function gate<T>(): Gate<T> {
  let resolve!: (value: T) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<T>((ok, fail) => {
    resolve = ok;
    reject = fail;
  });
  return { promise, resolve, reject };
}

interface FakeSession {
  id: string;
  code: string;
  name: string;
  status: string;
  role: 'worker' | 'chat';
}

/** The folder's coordinator as far as work items and the squad reach it. */
class FakeCoordinator {
  readonly sessions: FakeSession[] = [];
  readonly submits: { sessionId: string; text: string }[] = [];

  add(id: string): void {
    this.sessions.push({
      id,
      code: id.slice(0, 4),
      name: 'Phiên ' + id,
      status: 'busy',
      role: 'worker',
    });
  }

  port(): WorkItemCoordinator {
    return {
      snapshot: () => ({ sessions: this.sessions.map((session) => ({ ...session })) }),
      submitPrompt: async (input: { targetSessionId?: string; text: string }) => {
        this.submits.push({ sessionId: input.targetSessionId ?? '', text: input.text });
        return {};
      },
      openNewChat: async () => 'chat-1',
      parkSquadSession: async () => false,
      sessionFile: () => undefined,
    } as unknown as WorkItemCoordinator;
  }
}

/** The leader runner: each turn waits for the test's answer and stops on its signal. */
class FakeLeader implements LeaderRunner {
  readonly turns: {
    prompt: string;
    signal: AbortSignal;
    answer: Gate<string>;
    onLive?: (live: LeaderLive) => void;
  }[] = [];

  run(prompt: string, signal: AbortSignal, onLive?: (live: LeaderLive) => void): Promise<string> {
    const answer = gate<string>();
    signal.addEventListener('abort', () => answer.reject(new Error('Đội trưởng đã bị dừng.')));
    this.turns.push({ prompt, signal, answer, ...(onLive === undefined ? {} : { onLive }) });
    return answer.promise;
  }
}

interface World {
  root: string;
  home: string;
  workspace: string;
  /** Set by `start`: the namespace dir under the temp HOME. */
  namespaceDir: string;
  fakes: Fakes;
  coordinator: FakeCoordinator;
  leader: FakeLeader;
  published: ServerMessage[];
  workItemOptions(): WorkItemWiringOptions;
  squadOptions(workItems: WorkItemWiring): SquadWiringOptions;
  file(): string | null;
}

function createWorld(): World {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'pa-conformance-sq-'));
  const home = path.join(root, 'home');
  const workspace = path.join(root, 'workspace');
  for (const dir of [home, workspace]) fs.mkdirSync(dir);
  const world: World = {
    root,
    home,
    workspace,
    namespaceDir: '',
    fakes: installFakes(root, ['claude', 'agy']),
    coordinator: new FakeCoordinator(),
    leader: new FakeLeader(),
    published: [],
    workItemOptions: () => ({
      workspacePath: workspace,
      namespaceDir: world.namespaceDir,
      herdr: undefined,
      coordinator: world.coordinator.port(),
      publish: (message) => void world.published.push(message),
      judge: { run: () => new Promise<string>(() => undefined) },
      ledger: NO_LEDGER,
    }),
    squadOptions: (workItems) => ({
      workspacePath: workspace,
      namespaceDir: world.namespaceDir,
      herdr: undefined,
      coordinator: world.coordinator.port(),
      workItems: workItems.service,
      leader: world.leader,
      publish: (message) => void world.published.push(message),
    }),
    file: () => {
      try {
        return fs.readFileSync(path.join(world.namespaceDir, SQUAD_FILE), 'utf8');
      } catch {
        return null;
      }
    },
  };
  return world;
}

function pathKey(env: NodeJS.ProcessEnv): string {
  return Object.keys(env).find((key) => key.toUpperCase() === 'PATH') ?? 'PATH';
}

const SYSTEM_PATH =
  process.platform === 'win32'
    ? path.join(process.env.SystemRoot ?? 'C:\\Windows', 'System32')
    : '/usr/bin:/bin';

/** HOME, USERPROFILE and PATH of this process for the case, restored after. */
function processEnv(): { set(world: World): void; restore(): void } {
  const saved = new Map<string, string | undefined>();
  const put = (key: string, value: string) => {
    if (!saved.has(key)) saved.set(key, process.env[key]);
    process.env[key] = value;
  };
  return {
    set(world) {
      put('HOME', world.home);
      put('USERPROFILE', world.home);
      put(pathKey(process.env), [world.fakes.bin, SYSTEM_PATH].join(path.delimiter));
      put('PIXEL_AGENTS_GIT_GUARD_ROOTS', '');
      put('CONTRACT_FAKES_DIR', CONTRACT_FAKES);
      put('CONTRACT_FAKES_NODE', process.execPath);
      put('CONTRACT_FAKES_STATE', world.fakes.state);
    },
    restore() {
      for (const [key, value] of saved) {
        if (value === undefined) delete process.env[key];
        else process.env[key] = value;
      }
      saved.clear();
    },
  };
}

/** The folder's namespace dir as `CompanyOwnership` reads it, only ever under the temp HOME. */
async function namespaceUnderHome(world: World): Promise<string> {
  const dir = companyNamespaceDir(await resolveWorkspaceKey(world.workspace));
  if (!dir.startsWith(world.home)) throw new Error('the namespace dir left the temp HOME: ' + dir);
  fs.mkdirSync(dir, { recursive: true });
  return dir;
}

/** Both slices of one folder. */
interface Opened {
  workItems: WorkItemWiring;
  squad: SquadWiring;
}

interface Implementation {
  name: string;
  rust: boolean;
  start(world: World): Promise<Opened>;
  /** Opens the squad again on the same work items (a file written before start). */
  startSquad(world: World, workItems: WorkItemWiring): Promise<SquadWiring>;
  client(): RustRpcClient;
  stop(): Promise<void>;
}

function nodeImplementation(): Implementation {
  const env = processEnv();
  return {
    name: 'Node (startSquad)',
    rust: false,
    async start(world) {
      env.set(world);
      world.namespaceDir = await namespaceUnderHome(world);
      const workItems = await startWorkItems(world.workItemOptions());
      return { workItems, squad: await startSquad(world.squadOptions(workItems)) };
    },
    startSquad: (world, workItems) => startSquad(world.squadOptions(workItems)),
    client() {
      throw new Error('Node has no client');
    },
    stop() {
      env.restore();
      return Promise.resolve();
    },
  };
}

/** The host always tells Node its generation; the first connection may not have closed yet. */
async function connectWithGeneration(rust: RustServe): Promise<RustRpcClient> {
  for (let attempt = 1; ; attempt += 1) {
    try {
      return await RustRpcClient.connect({
        endpoint: rust.endpoint,
        secret: rust.secret,
        generation: GENERATION,
      });
    } catch (error) {
      if (!(error instanceof RustRpcError) || error.code !== 'busy' || attempt >= 50) throw error;
      await sleep(100);
    }
  }
}

function rustImplementation(): Implementation {
  const env = processEnv();
  let rust: RustServe | undefined;
  const client = (): RustRpcClient => {
    if (rust === undefined) throw new Error('not started');
    return rust.client;
  };
  return {
    name: 'stub + Rust (pa-services squad)',
    rust: true,
    async start(world) {
      env.set(world);
      world.namespaceDir = await namespaceUnderHome(world);
      rust = await startServe({ ...process.env }, SERVICES);
      rust.client.close();
      rust.client = await connectWithGeneration(rust);
      const workItems = await rustWorkItems(rust.client)(world.workItemOptions());
      const start = rustSquad;
      if (start === undefined) throw new Error('rustSquad is not ported');
      return { workItems, squad: await start(rust.client)(world.squadOptions(workItems)) };
    },
    startSquad: (world, workItems) => {
      const start = rustSquad;
      if (start === undefined) throw new Error('rustSquad is not ported');
      return start(client())(world.squadOptions(workItems));
    },
    client,
    async stop() {
      await stopServe(rust);
      rust = undefined;
      env.restore();
    },
  };
}

/** Drops the client's pipe as a blip would; resolves once it reconnected and resynced. */
function dropPipe(client: RustRpcClient): Promise<void> {
  const resynced = new Promise<void>((resolve) => {
    const off = client.onResync(() => {
      off();
      resolve();
    });
  });
  (client as unknown as { socket: { destroy(): void } | null }).socket?.destroy();
  return resynced;
}

async function refusal(promise: Promise<unknown>): Promise<string> {
  try {
    await promise;
  } catch (error) {
    if (error instanceof CompanyError) return error.code;
    throw error;
  }
  return 'accepted';
}

let requestCounter = 0;
function rid(): string {
  requestCounter += 1;
  return '00000000-0000-4000-8000-' + requestCounter.toString().padStart(12, '0');
}

/** One row for session s1, as the leader writes it. */
function proposal(note = 'Giao một việc.'): string {
  return JSON.stringify({
    assignments: [
      { assignee: 'session:s1', text: 'Sửa nút lưu', acceptance: 'Nút lưu chạy', priority: 1 },
    ],
    note,
    done: false,
  });
}

/** Rust's bound on one squad state frame (`squad/wire.rs` `STATE_MAX_BYTES`). */
const STATE_MAX_BYTES = 8 * 1024 * 1024;

/**
 * A squad file past that bound: 30 finished runs and one working run, each with 60 history events
 * of 2,000 three-byte characters (about 11 MB).
 */
function bigSquadFile(): { text: string; workingId: string } {
  const at = (n: number): string => new Date(Date.UTC(2026, 4, 1, 8, 0, n)).toISOString();
  const tail = (n: number): string => n.toString().padStart(12, '0');
  const stored = (n: number, status: string) => ({
    id: '33333333-3333-4333-8333-' + tail(n),
    request: 'Việc ' + n,
    status,
    turns: 1,
    proposals: [
      {
        id: '44444444-4444-4444-8444-' + tail(n),
        turn: 1,
        note: 'Ghi chú',
        rows: [
          {
            text: 'Làm',
            assignee: { kind: 'session', sessionId: 's1' },
            priority: 2,
            dependsOn: [],
          },
        ],
        warnings: [],
        status: 'approved',
        createdAt: at(n),
      },
    ],
    pendingReviews: [],
    history: Array.from({ length: 60 }, () => ({
      at: at(n),
      kind: 'turn',
      message: 'ữ'.repeat(2000),
    })),
    createdAt: at(n),
    updatedAt: at(n),
    compact: false,
  });
  const runs = Array.from({ length: 30 }, (_, n) => stored(n, 'done'));
  runs.push(stored(30, 'working'));
  return {
    text: JSON.stringify({ version: 1, revision: 7, runs }, null, 2),
    workingId: '33333333-3333-4333-8333-' + tail(30),
  };
}

/** The file with ids and times replaced, so two runs compare. */
function normalized(text: string): string {
  return text
    .replace(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/g, '<uuid>')
    .replace(/\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z/g, '<time>');
}

/** The file as Node writes it once it has read it back (one key order); Rust always writes that. */
function readBack(text: string): string {
  return JSON.stringify(parseSquadFile(JSON.parse(text)).file, null, 2);
}

function squadMessages(world: World): CompanySquadMessage[] {
  return world.published.filter(
    (message): message is CompanySquadMessage => message.type === 'companySquad',
  );
}

function liveMessages(
  world: World,
): { runId: string; live?: { phase: string; startedAt: string } }[] {
  return world.published.filter((message) => message.type === 'companySquadLive') as never;
}

const formats = new Map<string, string>();
const readings = new Map<string, unknown>();

const implementations: Implementation[] = [nodeImplementation()];
if (hasRust) implementations.push(rustImplementation());

for (const implementation of implementations) {
  describe('squad: ' + implementation.name, () => {
    let world: World;
    let opened: Opened | undefined;

    beforeEach(async () => {
      world = createWorld();
      world.coordinator.add('s1');
      opened = await implementation.start(world);
    });

    afterEach(async () => {
      for (const close of [() => opened?.squad.dispose(), () => opened?.workItems.dispose()]) {
        try {
          await close();
        } catch {
          // A case that closed the folder itself.
        }
      }
      opened = undefined;
      await implementation.stop();
      fs.rmSync(world.root, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
    });

    const o = (): Opened => {
      if (opened === undefined) throw new Error('not started');
      return opened;
    };

    /** Regular (not compact) runs from now on: the user's squad setting. */
    const regular = async (): Promise<void> => {
      const service = o().workItems.service;
      await service.setSettings({
        requestId: rid(),
        settings: { ...service.currentSettings(), compactSquad: false },
      });
    };

    /** A regular run with one pending proposal. */
    const proposed = async (): Promise<{ runId: string; proposalId: string }> => {
      await regular();
      const runId = await o().squad.service.request({ requestId: rid(), text: 'Sửa nút lưu' });
      await until('a leader turn', () => world.leader.turns.length === 1);
      world.leader.turns[0]?.answer.resolve(proposal());
      const run = await until('the proposal', () =>
        o()
          .squad.service.snapshot()
          .runs.find((entry) => entry.status === 'proposed'),
      );
      return { runId, proposalId: run.proposal?.id ?? '' };
    };

    it('TC-CONF-SQ-01 a request asks the leader once, shows its progress, and keeps its proposal', async () => {
      const { runId } = await proposed();
      const run = o()
        .squad.service.snapshot()
        .runs.find((entry) => entry.id === runId);
      expect(run).toMatchObject({
        status: 'proposed',
        turns: 1,
        maxTurns: 10,
        compact: false,
        note: 'Giao một việc.',
        proposal: {
          turn: 1,
          status: 'pending',
          rows: [
            {
              text: 'Sửa nút lưu',
              assignee: { kind: 'session', sessionId: 's1' },
              priority: 1,
              acceptance: 'Nút lưu chạy',
              dependsOn: [],
            },
          ],
        },
      });
      const prompt = world.leader.turns[0]?.prompt ?? '';
      expect(prompt).toContain('Sửa nút lưu');
      expect(prompt).toContain('session:s1');
      expect(prompt).toContain('This is turn 1 of 10.');
      const lives = liveMessages(world).filter((message) => message.runId === runId);
      expect(lives[0]?.live).toMatchObject({ phase: 'thinking', chars: 0 });
      await until('the live line cleared', () => liveMessages(world).at(-1)?.live === undefined);
      expect(
        squadMessages(world)
          .at(-1)
          ?.runs.map((entry) => entry.status),
      ).toEqual(['proposed']);
    });

    it('TC-CONF-SQ-02 approving creates the rows as work items of the proposal, once', async () => {
      const { runId, proposalId } = await proposed();
      const rows = o().squad.service.snapshot().runs[0]?.proposal?.rows;
      const command = { requestId: rid(), runId, proposalId, rows };
      await Promise.all([o().squad.service.approve(command), o().squad.service.approve(command)]);
      const items = o().workItems.service.snapshot().items;
      expect(items.map((item) => [item.text, item.squadRunId, item.priority])).toEqual([
        ['Sửa nút lưu', proposalId, 1],
      ]);
      const run = o().squad.service.snapshot().runs[0];
      expect(run).toMatchObject({ status: 'working', progress: { done: 0, total: 1 } });
      expect(run?.history.map((event) => event.message ?? event.kind)).toContain('Đã giao 1 việc.');
      expect(o().squad.service.isCompactProposal(proposalId)).toBe(false);
    });

    it('TC-CONF-SQ-03 every command refuses as Node does', async () => {
      const service = o().squad.service;
      expect(await refusal(service.request({ requestId: rid() }))).toBe('invalid_request');
      expect(await refusal(service.request({ requestId: rid(), text: '   ' }))).toBe('empty_text');
      expect(await refusal(service.retry({ requestId: rid(), runId: 'nope' }))).toBe(
        'squad_run_not_found',
      );
      expect(await refusal(service.request({ requestId: rid(), fromWorkItemId: rid() }))).toBe(
        'work_item_not_found',
      );
      const { runId, proposalId } = await proposed();
      expect(await refusal(service.retry({ requestId: rid(), runId }))).toBe('squad_status');
      expect(
        await refusal(service.approve({ requestId: rid(), runId, proposalId, rows: [] })),
      ).toBe('squad_rows_invalid');
      expect(await refusal(service.reply({ requestId: rid(), runId, text: 'Ừ' }))).toBe(
        'squad_status',
      );
      expect(await refusal(service.remove({ requestId: rid(), runId }))).toBe('squad_status');
      await service.dismiss({ requestId: rid(), runId, proposalId });
      expect(service.snapshot().runs[0]?.status).toBe('dismissed');
      await service.remove({ requestId: rid(), runId });
      expect(service.snapshot().runs).toEqual([]);
      world.coordinator.sessions.length = 0;
      expect(await refusal(service.request({ requestId: rid(), text: 'Ai làm?' }))).toBe(
        'squad_no_members',
      );
    });

    it('TC-CONF-SQ-04 a leader error fails the run with Node words, and retry asks again', async () => {
      await regular();
      const runId = await o().squad.service.request({ requestId: rid(), text: 'Việc' });
      await until('a leader turn', () => world.leader.turns.length === 1);
      world.leader.turns[0]?.answer.reject(new SquadLeaderError('Đội trưởng trả lời quá lâu.'));
      const failed = await until('the run failed', () =>
        o()
          .squad.service.snapshot()
          .runs.find((run) => run.status === 'failed'),
      );
      expect(failed.error).toBe('Đội trưởng trả lời quá lâu.');
      await o().squad.service.retry({ requestId: rid(), runId });
      await until('a second turn', () => world.leader.turns.length === 2);
      world.leader.turns[1]?.answer.resolve('không phải JSON');
      await until('failed again', () => o().squad.service.snapshot().runs[0]?.status === 'failed');
      expect(o().squad.service.snapshot().runs[0]?.error).toBe(
        'Đội trưởng không trả lời đúng định dạng JSON. Thử lại.',
      );
      await o().squad.service.retry({ requestId: rid(), runId });
      await until('a third turn', () => world.leader.turns.length === 3);
      world.leader.turns[2]?.answer.reject(new Error('spawn omp ENOENT'));
      await until('failed a third time', () =>
        o().squad.service.snapshot().runs[0]?.error?.startsWith('Đội trưởng gặp lỗi:'),
      );
      expect(o().squad.service.snapshot().runs[0]?.error).toBe(
        'Đội trưởng gặp lỗi: spawn omp ENOENT. Thử lại.',
      );
    });

    it('TC-CONF-SQ-05 a work item that settles brings its result to the next leader turn', async () => {
      const { runId, proposalId } = await proposed();
      const rows = o().squad.service.snapshot().runs[0]?.proposal?.rows;
      await o().squad.service.approve({ requestId: rid(), runId, proposalId, rows });
      const item = o().workItems.service.snapshot().items[0];
      if (item === undefined) throw new Error('no item');
      await o().workItems.service.mark({ requestId: rid(), id: item.id, verdict: 'failed' });
      await until('a second turn', () => world.leader.turns.length === 2);
      expect(world.leader.turns[1]?.prompt).toContain('- [failed] Sửa nút lưu');
      world.leader.turns[1]?.answer.resolve(
        JSON.stringify({ assignments: [], note: 'Dừng ở đây.', done: true }),
      );
      await until('the run done', () => o().squad.service.snapshot().runs[0]?.status === 'done');
      expect(o().squad.service.snapshot().runs[0]?.progress).toEqual({ done: 0, total: 1 });
    });

    it('TC-CONF-SQ-06 a compact run approves its own plan and ends done', async () => {
      expect(o().workItems.service.currentSettings().compactSquad).toBe(true);
      await o().squad.service.request({ requestId: rid(), text: 'Làm cả hai repo' });
      await until('a leader turn', () => world.leader.turns.length === 1);
      expect(world.leader.turns[0]?.prompt).toContain('Chế độ gọn:');
      world.leader.turns[0]?.answer.resolve(
        JSON.stringify({
          assignments: [{ assignee: 'new-session', text: 'Làm A', acceptance: 'A xong' }],
          note: 'Đã chia.',
          done: false,
        }),
      );
      const run = await until('the run done', () =>
        o()
          .squad.service.snapshot()
          .runs.find((entry) => entry.status === 'done'),
      );
      const proposalId = run.proposal?.id ?? '';
      expect(run.proposalIds).toEqual([proposalId]);
      expect(o().squad.service.isCompactProposal(proposalId)).toBe(true);
      expect(
        o()
          .workItems.service.snapshot()
          .items.map((item) => item.squadRunId),
      ).toEqual([proposalId]);
      await o().squad.service.close({ requestId: rid(), runId: run.id });
      expect(o().squad.service.snapshot().runs[0]?.closed).toBe(true);
    });

    it('TC-CONF-SQ-CLOSE-01 a leader turn in flight is aborted at dispose and not saved', async () => {
      await regular();
      await o().squad.service.request({ requestId: rid(), text: 'Việc dài' });
      await until('a leader turn', () => world.leader.turns.length === 1);
      await until('the request saved', () => world.file()?.includes('"planning"'));
      const before = world.file();
      await o().squad.dispose();
      await until('the turn aborted', () => world.leader.turns[0]?.signal.aborted === true);
      world.leader.turns[0]?.answer.resolve(proposal());
      await sleep(300);
      expect(world.file()).toBe(before);
      expect(JSON.parse(world.file() ?? '{}').runs[0].status).toBe('planning');
    });

    it('TC-SQUAD-FILES-01 squad-runs.json is written in one format by Node and by Rust', async () => {
      const { runId, proposalId } = await proposed();
      const rows = o().squad.service.snapshot().runs[0]?.proposal?.rows;
      await o().squad.service.approve({ requestId: rid(), runId, proposalId, rows });
      await o().squad.dispose();
      const text = world.file() ?? '';
      const parsed = parseSquadFile(JSON.parse(text));
      expect({ dropped: parsed.dropped, corrupt: parsed.corrupt }).toEqual({
        dropped: 0,
        corrupt: false,
      });
      // Rust's bytes are Node's read-back bytes; Node's in-memory key order is not a format.
      if (implementation.rust) expect(text).toBe(readBack(text));
      formats.set(implementation.name, normalized(readBack(text)));
      const all = [...formats.values()];
      if (all.length === 2) expect(all[1]).toBe(all[0]);
    });

    it('TC-SQUAD-FILES-01 a file the other side wrote is read the same', async () => {
      await o().squad.dispose();
      const run = {
        // Node's in-memory key order, as Node writes it before any read-back.
        id: '33333333-3333-4333-8333-333333333333',
        request: 'Việc cũ',
        status: 'working',
        turns: 2,
        proposals: [
          {
            id: '44444444-4444-4444-8444-444444444444',
            turn: 1,
            note: 'Ghi chú',
            rows: [
              {
                text: 'Làm',
                assignee: { kind: 'session', sessionId: 's1' },
                reason: 'Vì',
                priority: 2,
                dependsOn: [],
              },
            ],
            warnings: ['Thiếu bước review cho #1'],
            status: 'approved',
            createdAt: '2026-05-01T08:00:00.000Z',
          },
        ],
        pendingReviews: [],
        history: [{ at: '2026-05-01T08:00:00.000Z', kind: 'request' }],
        createdAt: '2026-05-01T08:00:00.000Z',
        updatedAt: '2026-05-01T08:01:00.000Z',
        compact: false,
      };
      fs.writeFileSync(
        path.join(world.namespaceDir, SQUAD_FILE),
        JSON.stringify({ version: 1, revision: 7, runs: [run] }, null, 2),
      );
      const squad = await implementation.startSquad(world, o().workItems);
      opened = { ...o(), squad };
      const snapshot = squad.service.snapshot();
      expect(snapshot.revision).toBe(7);
      // Each case has its own temp workspace; the rest must match.
      readings.set(implementation.name, { ...snapshot, workspacePath: '<workspace>' });
      const all = [...readings.values()];
      if (all.length === 2) expect(all[1]).toEqual(all[0]);
    });

    it('TC-SQUAD-FILES-01 a file with bytes that are not UTF-8 is moved aside and the folder opens', async () => {
      await o().squad.dispose();
      const file = path.join(world.namespaceDir, SQUAD_FILE);
      fs.writeFileSync(file, Buffer.from([0x7b, 0xff, 0xfe, 0x7d]));
      const squad = await implementation.startSquad(world, o().workItems);
      opened = { ...o(), squad };
      expect(squad.service.snapshot().runs).toEqual([]);
      expect(fs.existsSync(file)).toBe(false);
      const aside = fs.readdirSync(world.namespaceDir).filter((name) => name.includes('corrupt'));
      expect(aside).toHaveLength(1);
    });

    /** Opens the squad again on a file past Rust's 8 MiB state frame bound. */
    const openBig = async (): Promise<{ text: string; workingId: string }> => {
      await o().squad.dispose();
      const big = bigSquadFile();
      fs.writeFileSync(path.join(world.namespaceDir, SQUAD_FILE), big.text);
      const squad = await implementation.startSquad(world, o().workItems);
      opened = { ...o(), squad };
      return big;
    };

    it('TC-CONF-SQ-BIG-01 a squad file past the frame bound opens and the board gets its runs', async () => {
      const { workingId } = await openBig();
      const snapshot = o().squad.service.snapshot();
      const working = snapshot.runs.find((run) => run.id === workingId);
      expect(working?.history).toHaveLength(60);
      if (implementation.rust) {
        expect(Buffer.byteLength(JSON.stringify(snapshot))).toBeLessThanOrEqual(STATE_MAX_BYTES);
      }
      // The file keeps every run whole: only the wire is shortened.
      const kept = JSON.parse(world.file() ?? '{}') as { runs: { history: unknown[] }[] };
      expect(kept.runs).toHaveLength(31);
      expect(kept.runs.every((run) => run.history.length === 60)).toBe(true);
    });

    it('TC-CONF-SQ-BIG-02 commands and leader turns on a squad past the frame bound reach the board', async () => {
      await openBig();
      await regular();
      const runId = await o().squad.service.request({ requestId: rid(), text: 'Việc mới' });
      expect(
        o()
          .squad.service.snapshot()
          .runs.some((run) => run.id === runId),
      ).toBe(true);
      await until('the board told of the run', () =>
        squadMessages(world)
          .at(-1)
          ?.runs.some((run) => run.id === runId),
      );
      await until('a leader turn', () => world.leader.turns.length === 1);
      world.leader.turns[0]?.answer.resolve(proposal());
      await until('the proposal on the board', () =>
        squadMessages(world)
          .at(-1)
          ?.runs.some((run) => run.id === runId && run.status === 'proposed'),
      );
    });

    // A folder closed right after a background commit (here the leader's proposal, which no command
    // awaits) must not leave that save running: a reopen would read the state before it.
    it('TC-CONF-SQ-CLOSE-02 dispose returns once the last commit of a big squad is on disk', async () => {
      await openBig();
      await regular();
      const runId = await o().squad.service.request({ requestId: rid(), text: 'Việc mới' });
      await until('a leader turn', () => world.leader.turns.length === 1);
      world.leader.turns[0]?.answer.resolve(proposal());
      await until('the proposal on the board', () =>
        squadMessages(world)
          .at(-1)
          ?.runs.some((run) => run.id === runId && run.status === 'proposed'),
      );
      await o().squad.dispose();
      const saved = JSON.parse(world.file() ?? '{}') as { runs: { id: string; status: string }[] };
      expect(saved.runs.find((run) => run.id === runId)?.status).toBe('proposed');
    });

    it.runIf(implementation.rust)(
      'TC-CONF-SQ-CLOSE-01 the squad close outlasts the work items close: the lock stays and acquire is a follower',
      async () => {
        await regular();
        await o().squad.service.request({ requestId: rid(), text: 'Việc' });
        await until('a leader turn', () => world.leader.turns.length === 1);
        const lock = path.join(world.namespaceDir, LOCK_FILE);
        expect(fs.existsSync(lock)).toBe(true);
        await o().workItems.dispose();
        // The squad's share still holds the folder: another process stays a follower.
        expect(fs.existsSync(lock)).toBe(true);
        const other = new CompanyOwnership({ rustHost: null });
        expect(await other.acquire(world.workspace)).toBe('follower');
        await o().squad.dispose();
        opened = undefined;
        await until('the lock released', () => !fs.existsSync(lock));
        expect(world.leader.turns[0]?.signal.aborted).toBe(true);
      },
    );

    it.runIf(implementation.rust)(
      'TC-CONF-SQ-PIPE-01 a leader answer the pipe lost is read again by its key, and the turn runs once',
      async () => {
        await regular();
        await o().squad.service.request({ requestId: rid(), text: 'Qua lúc đứt ống' });
        await until('a leader turn', () => world.leader.turns.length === 1);
        const resynced = dropPipe(implementation.client());
        world.leader.turns[0]?.answer.resolve(proposal());
        await resynced;
        await until(
          'the proposal',
          () => o().squad.service.snapshot().runs[0]?.status === 'proposed',
        );
        expect(world.leader.turns).toHaveLength(1);
        await until('the live line cleared', () => liveMessages(world).at(-1)?.live === undefined);
      },
    );

    it.runIf(implementation.rust)(
      'TC-CONF-SQ-DISPOSED-01 a command after dispose is refused, and a second start of a live folder too',
      async () => {
        const client = implementation.client();
        const again = await client
          .call('squad.start', { namespaceDir: world.namespaceDir, workspacePath: world.workspace })
          .then(
            () => null,
            (failed: unknown) => failed,
          );
        expect((again as CompanyError).code).toBe('squad_already_open');
        const service = o().squad.service;
        await o().squad.dispose();
        expect(await refusal(service.request({ requestId: rid(), text: 'Muộn' }))).toBe(
          'squad_disposed',
        );
        const late = await client.call<{ flushed: boolean }>('squad.dispose', {
          namespaceDir: world.namespaceDir,
        });
        expect(late).toEqual({ flushed: true });
      },
    );
  });
}

describe('squad stub over a scripted Rust peer', () => {
  type Reverse = (params: unknown) => Promise<unknown>;
  /** A leader call's resend window in Rust (`LEADER_CALL`). */
  const KEEP_MS = 30 * 60_000;
  let world: World;

  beforeEach(() => {
    world = createWorld();
    world.namespaceDir = path.join(world.root, 'ns');
  });

  afterEach(() => {
    fs.rmSync(world.root, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  });

  const folderState = (version: number) => ({
    version,
    message: { type: 'companySquad', workspacePath: world.workspace, revision: 0, runs: [] },
  });

  const scripted = () => {
    const handlers = new Map<string, Reverse>();
    const resyncs: (() => void)[] = [];
    const answers = new Map<string, unknown>([['squad.start', folderState(1)]]);
    const client = {
      closeWaitMs: 1_000,
      handle: (method: string, handler: Reverse) => {
        handlers.set(method, handler);
        return () => handlers.delete(method);
      },
      onNotification: () => () => undefined,
      onResync: (listener: () => void) => {
        resyncs.push(listener);
        return () => undefined;
      },
      call: (method: string) => Promise.resolve(answers.get(method) ?? null),
    } as unknown as RustRpcClient;
    return {
      client,
      answer(method: string, value: unknown): void {
        answers.set(method, value);
      },
      reverse(method: string): Reverse {
        const handler = handlers.get(method);
        if (handler === undefined) throw new Error('no handler ' + method);
        return handler;
      },
      resync(): void {
        for (const listener of resyncs) listener();
      },
    };
  };

  const started = async () => {
    const peer = scripted();
    const start = rustSquad;
    if (start === undefined) throw new Error('rustSquad is not ported');
    const options = {
      ...world.squadOptions({ service: {} } as unknown as WorkItemWiring),
      workItems: {} as SquadWiringOptions['workItems'],
    };
    await start(peer.client)(options);
    return peer;
  };

  const turn = (id: string) => ({
    namespaceDir: world.namespaceDir,
    id,
    runId: 'run-1',
    startedAt: '2026-05-01T08:00:00.000Z',
    prompt: 'Lời nhắc',
    keepMs: KEEP_MS,
  });

  it('TC-CONF-SQ-ONCE-01 a leader turn sent again with its key runs once and both get its answer', async () => {
    const peer = await started();
    const leader = peer.reverse('squad.leader');
    const first = leader(turn('turn-1'));
    // The pipe dropped before the answer: Rust sends the same key again while the turn runs.
    const again = leader(turn('turn-1'));
    await until('a leader turn', () => world.leader.turns.length === 1);
    world.leader.turns[0]?.answer.resolve('{"assignments":[]}');
    const answers = await Promise.all([first, again, leader(turn('turn-1'))]);
    expect(answers).toEqual(Array(3).fill({ result: { output: '{"assignments":[]}' } }));
    expect(world.leader.turns).toHaveLength(1);
  });

  it('TC-CONF-SQ-ONCE-02 a leader error answers with whether Node would show it as is', async () => {
    const peer = await started();
    const leader = peer.reverse('squad.leader');
    const shown = leader(turn('turn-shown'));
    const other = leader(turn('turn-other'));
    await until('two leader turns', () => world.leader.turns.length === 2);
    world.leader.turns[0]?.answer.reject(new SquadLeaderError('Đội trưởng trả lời quá lâu.'));
    world.leader.turns[1]?.answer.reject(new Error('spawn omp ENOENT'));
    expect(await Promise.all([shown, other])).toEqual([
      { result: { error: { shown: true, message: 'Đội trưởng trả lời quá lâu.' } } },
      { result: { error: { shown: false, message: 'spawn omp ENOENT' } } },
    ]);
  });

  it('TC-CONF-SQ-RESYNC-01 a resync stops a leader turn Rust no longer waits for and clears its live line', async () => {
    const peer = await started();
    const running = peer.reverse('squad.leader')(turn('turn-1'));
    await until('a leader turn', () => world.leader.turns.length === 1);
    world.leader.turns[0]?.onLive?.({ phase: 'thinking', chars: 3 });
    expect(liveMessages(world).at(-1)).toMatchObject({
      runId: 'run-1',
      live: { phase: 'thinking' },
    });
    peer.answer('squad.$nodeReplica', { ...folderState(2), turns: [] });
    peer.resync();
    await until('the turn aborted', () => world.leader.turns[0]?.signal.aborted === true);
    await until('the live line cleared', () => liveMessages(world).at(-1)?.live === undefined);
    await running;
  });

  it('TC-CONF-SQ-RESYNC-01 a resync keeps a leader turn Rust still waits for', async () => {
    const peer = await started();
    const running = peer.reverse('squad.leader')(turn('turn-1'));
    await until('a leader turn', () => world.leader.turns.length === 1);
    peer.answer('squad.$nodeReplica', { ...folderState(2), turns: ['run-1'] });
    peer.resync();
    await sleep(50);
    expect(world.leader.turns[0]?.signal.aborted).toBe(false);
    world.leader.turns[0]?.answer.resolve('xong');
    expect(await running).toEqual({ result: { output: 'xong' } });
  });
});
