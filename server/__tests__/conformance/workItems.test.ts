/**
 * Conformance suite of the work items (task 3.7, design §12b.4.8): one set of cases run against
 * Node's \`startWorkItems\` and against the stub over the Rust \`workItems\` service. The coordinator,
 * the judge runner and the runtime limits are fakes on the Node side in both arms (Rust reaches them
 * by reverse calls); every case uses sessions only, so no herdr, claude or agy process runs. HOME and
 * USERPROFILE point at a temp folder and PATH holds only the contract's fake CLIs.
 */
import { spawnSync } from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { type Fakes, installFakes } from '../../../contract/src/fakes.js';
import type { CompanyWorkItemsMessage, WorkItem } from '../../../core/src/messages.js';
import { CompanyError } from '../../src/company/companyError.js';
import type { LeaderRunner } from '../../src/company/squad/squadRunner.js';
import { parseWorkItemsFile } from '../../src/company/workItems/workItemModel.js';
import {
  NO_LEDGER,
  startWorkItems,
  type WorkItemCoordinator,
  type WorkItemWiring,
  type WorkItemWiringOptions,
} from '../../src/company/workItems/workItemWiring.js';
import { RustRpcClient, RustRpcError } from '../../src/rust/rpcClient.js';
import { rustWorkItems } from '../../src/rust/workItems.js';
import { hasRust, type RustServe, startServe, stopServe } from './rustServe.js';

const CONTRACT_FAKES = fileURLToPath(new URL('../../../contract/fakes/bin', import.meta.url));
const SERVICES = 'herdr,ledger,runners,workItems';
const GENERATION = 1;
const WAIT_MS = 15_000;

// Every Rust case starts a serve process (and cargo checks its build first).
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

/** A promise the test settles. */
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
  role: 'worker' | 'chat' | 'director' | 'advisor' | 'qa' | 'judge';
  cwd?: string;
}

/** The folder's coordinator as far as work items reach it: sessions, prompts, chats, parks. */
class FakeCoordinator {
  readonly sessions: FakeSession[] = [];
  readonly submits: { sessionId: string; text: string; mode: string }[] = [];
  /** While set, a submit waits on it (a slow prompt), after it was recorded. */
  submitGate: Promise<void> | null = null;
  chats = 0;
  /** Session id -> transcript file. */
  readonly files = new Map<string, string>();

  constructor(private readonly root: string) {}

  add(session: Partial<FakeSession> & { id: string }): FakeSession {
    const full: FakeSession = {
      code: session.id.slice(0, 4),
      name: 'Phiên ' + session.id,
      status: 'idle',
      role: 'worker',
      ...session,
    };
    this.sessions.push(full);
    return full;
  }

  set(id: string, status: string): void {
    const session = this.sessions.find((entry) => entry.id === id);
    if (session === undefined) throw new Error('no session ' + id);
    session.status = status;
  }

  /** The session's transcript ends with this assistant reply. */
  reply(id: string, text: string): void {
    const file = path.join(this.root, id + '.jsonl');
    const line = {
      type: 'message',
      message: { role: 'assistant', content: [{ type: 'text', text }] },
    };
    fs.appendFileSync(file, JSON.stringify(line) + '\n');
    this.files.set(id, file);
  }

  port(): WorkItemCoordinator {
    return {
      snapshot: () => ({ sessions: this.sessions.map((session) => ({ ...session })) }),
      submitPrompt: async (input: { targetSessionId?: string; text: string; mode?: string }) => {
        this.submits.push({
          sessionId: input.targetSessionId ?? '',
          text: input.text,
          mode: input.mode ?? '',
        });
        if (this.submitGate !== null) await this.submitGate;
        return {};
      },
      openNewChat: async (input: { cwd?: string; role?: FakeSession['role'] }) => {
        this.chats += 1;
        const id = 'chat-' + this.chats;
        this.add({ id, role: input.role ?? 'chat', ...(input.cwd ? { cwd: input.cwd } : {}) });
        return id;
      },
      parkSquadSession: async (id: string) => {
        const session = this.sessions.find((entry) => entry.id === id);
        if (session?.status !== 'idle') return false;
        session.status = 'parked';
        return true;
      },
      sessionFile: (id: string) => this.files.get(id),
    } as unknown as WorkItemCoordinator;
  }
}

/** The judge runner: each turn waits for the test's answer. */
class FakeJudge implements LeaderRunner {
  readonly turns: { prompt: string; signal: AbortSignal; answer: Gate<string> }[] = [];

  run(prompt: string, signal: AbortSignal): Promise<string> {
    const answer = gate<string>();
    signal.addEventListener('abort', () => answer.reject(new Error('Giám khảo đã bị dừng.')));
    this.turns.push({ prompt, signal, answer });
    return answer.promise;
  }
}

/** What one case runs against. */
interface World {
  root: string;
  home: string;
  workspace: string;
  namespaceDir: string;
  fakes: Fakes;
  coordinator: FakeCoordinator;
  judge: FakeJudge;
  published: CompanyWorkItemsMessage[];
  options(): WorkItemWiringOptions;
  /** The folder's work-items.json, or null before the first save. */
  file(): string | null;
}

function createWorld(): World {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'pa-conformance-wi-'));
  const home = path.join(root, 'home');
  const workspace = path.join(root, 'workspace');
  const namespaceDir = path.join(root, 'ns');
  for (const dir of [home, workspace, namespaceDir]) fs.mkdirSync(dir);
  const world: World = {
    root,
    home,
    workspace,
    namespaceDir,
    fakes: installFakes(root, ['claude', 'agy']),
    coordinator: new FakeCoordinator(root),
    judge: new FakeJudge(),
    published: [],
    options: () => ({
      workspacePath: workspace,
      namespaceDir,
      herdr: undefined,
      coordinator: world.coordinator.port(),
      publish: (message) => void world.published.push(message),
      judge: world.judge,
      ledger: NO_LEDGER,
    }),
    file: () => {
      try {
        return fs.readFileSync(path.join(namespaceDir, 'work-items.json'), 'utf8');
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

/** The folder of the machine's git: an item's own worktree is tried with it (a temp folder is no repo). */
function gitDir(): string {
  const found = spawnSync(process.platform === 'win32' ? 'where' : 'which', ['git'], {
    encoding: 'utf8',
  });
  const first = (found.stdout ?? '').split(/\r?\n/)[0]?.trim() ?? '';
  return first === '' ? '' : path.dirname(first);
}

const GIT_DIR = gitDir();

const SYSTEM_PATH =
  process.platform === 'win32'
    ? path.join(process.env.SystemRoot ?? 'C:\\Windows', 'System32')
    : '/usr/bin:/bin';

interface Implementation {
  name: string;
  rust: boolean;
  start(world: World): Promise<WorkItemWiring>;
  /** Rust only: the client the stub runs on. */
  client(): RustRpcClient;
  stop(): Promise<void>;
}

/** HOME, USERPROFILE and PATH of this process, set for Node's catalog and runners and restored after. */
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
      put(
        pathKey(process.env),
        [world.fakes.bin, GIT_DIR, SYSTEM_PATH].filter(Boolean).join(path.delimiter),
      );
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

function nodeImplementation(): Implementation {
  const env = processEnv();
  return {
    name: 'Node (startWorkItems)',
    rust: false,
    start(world) {
      env.set(world);
      return startWorkItems(world.options());
    },
    client() {
      throw new Error('Node has no client');
    },
    stop() {
      env.restore();
      return Promise.resolve();
    },
  };
}

function rustImplementation(): Implementation {
  const env = processEnv();
  let rust: RustServe | undefined;
  return {
    name: 'stub + Rust (pa-services workItems)',
    rust: true,
    async start(world) {
      env.set(world);
      const base = { ...process.env };
      rust = await startServe(base, SERVICES);
      rust.client.close();
      rust.client = await connectWithGeneration(rust);
      return rustWorkItems(rust.client)(world.options());
    },
    client() {
      if (rust === undefined) throw new Error('not started');
      return rust.client;
    },
    async stop() {
      await stopServe(rust);
      rust = undefined;
      env.restore();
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

/** Hands a `workItems.itemSettled` frame to the stub as if Rust had sent it. */
function settleDelivery(
  client: RustRpcClient,
  world: World,
): (seq: number, item: WorkItem) => void {
  const listeners = (
    client as unknown as { listeners: Map<string, Set<(params: unknown) => void>> }
  ).listeners;
  return (seq, item) => {
    for (const listener of [...(listeners.get('workItems.itemSettled') ?? [])]) {
      listener({ namespaceDir: world.namespaceDir, seq, item });
    }
  };
}

function itemOf(wiring: WorkItemWiring, id: string): WorkItem {
  const item = wiring.service.get(id);
  if (item === undefined) throw new Error('no work item ' + id);
  return item;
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

/** An item for a worker session that took it and went busy: running, seen at work. */
async function busyItem(world: World, wiring: WorkItemWiring, text: string): Promise<string> {
  world.coordinator.add({ id: 's-worker' });
  const id = await wiring.service.create({
    requestId: rid(),
    text,
    assignee: { kind: 'session', sessionId: 's-worker' },
  });
  world.coordinator.set('s-worker', 'busy');
  await wiring.service.reconcileNow();
  return id;
}

/** The file with ids, times and paths replaced, so two runs compare. */
function normalizedFile(world: World, text = world.file() ?? ''): string {
  return text
    .replace(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/g, '<uuid>')
    .replace(/\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z/g, '<time>')
    .split(JSON.stringify(world.workspace).slice(1, -1))
    .join('<workspace>');
}

/**
 * The file as Node writes it once it has read it back: `parseWorkItemsFile` rebuilds every object in
 * one key order, while a file written straight from memory keeps the order its fields were first set
 * in. Rust always writes the read-back form, so that is the form both sides are compared in.
 */
function readBackFile(world: World): string {
  const raw = world.file();
  if (raw === null) return '';
  return normalizedFile(world, JSON.stringify(parseWorkItemsFile(JSON.parse(raw)).file, null, 2));
}

const formats = new Map<string, string>();

const implementations: Implementation[] = [nodeImplementation()];
if (hasRust) implementations.push(rustImplementation());

for (const implementation of implementations) {
  describe('work items: ' + implementation.name, () => {
    let world: World;
    let wiring: WorkItemWiring | undefined;

    beforeEach(async () => {
      world = createWorld();
      wiring = await implementation.start(world);
    });

    afterEach(async () => {
      try {
        await wiring?.dispose();
      } catch {
        // A case that closed the folder itself.
      }
      wiring = undefined;
      await implementation.stop();
      fs.rmSync(world.root, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
    });

    const w = (): WorkItemWiring => {
      if (wiring === undefined) throw new Error('not started');
      return wiring;
    };

    it('TC-CONF-WI-01 TC-RR-ORDER-01 a new-session item opens a chat, is sent there once, and is read right after', async () => {
      const id = await w().service.create({
        requestId: rid(),
        text: 'Việc mới',
        assignee: { kind: 'new-session' },
      });
      // Replica read right after the command.
      expect(itemOf(w(), id)).toMatchObject({
        status: 'running',
        assignee: { kind: 'session', sessionId: 'chat-1' },
      });
      expect(world.coordinator.submits.map((s) => [s.sessionId, s.mode])).toEqual([
        ['chat-1', 'chat'],
      ]);
      // The chat opened mid-pass is in the next pass's list: not failed, not sent again.
      await w().service.reconcileNow();
      expect(itemOf(w(), id).status).toBe('running');
      expect(world.coordinator.submits).toHaveLength(1);
      expect(world.published.at(-1)?.items.map((item) => item.id)).toEqual([id]);
    });

    it('TC-CONF-WI-02 a session the coordinator lists reaches the item through the reverse replica', async () => {
      world.coordinator.add({ id: 's-worker' });
      const id = await w().service.create({
        requestId: rid(),
        text: 'Cho worker',
        assignee: { kind: 'session', sessionId: 's-worker' },
      });
      expect(itemOf(w(), id).status).toBe('running');
      expect(world.coordinator.submits.map((s) => [s.sessionId, s.mode])).toEqual([
        ['s-worker', 'company'],
      ]);
      expect(w().service.findOpen(itemOf(w(), id).sequence)?.id).toBe(id);
    });

    it('TC-CONF-WI-03 every command answers as Node does', async () => {
      const service = w().service;
      expect(
        await refusal(
          service.create({ requestId: rid(), text: '  ', assignee: { kind: 'new-session' } }),
        ),
      ).toBe('empty_text');
      expect(
        await refusal(
          service.create({
            requestId: rid(),
            text: 'x',
            assignee: { kind: 'session', sessionId: 'nope' },
          }),
        ),
      ).toBe('assignee_unknown');
      world.coordinator.add({ id: 's-worker', status: 'busy' });
      const again = rid();
      const first = await service.create({
        requestId: again,
        text: 'Việc A',
        assignee: { kind: 'session', sessionId: 's-worker' },
      });
      // A resent create answers with the first item and creates nothing.
      expect(
        await service.create({
          requestId: again,
          text: 'Việc A',
          assignee: { kind: 'session', sessionId: 's-worker' },
        }),
      ).toBe(first);
      expect(service.snapshot().items.map((item) => item.status)).toEqual(['queued']);
      const second = await service.create({
        requestId: rid(),
        text: 'Việc B',
        assignee: { kind: 'session', sessionId: 's-worker' },
        dependsOn: [first],
      });
      expect(await refusal(service.cancel({ requestId: rid(), id: first }))).toBe(
        'work_item_awaited',
      );
      expect(
        await refusal(
          service.setDependencies({ requestId: rid(), id: second, dependsOn: [second] }),
        ),
      ).toBe('dependency_invalid');
      await service.setDependencies({ requestId: rid(), id: second, dependsOn: [] });
      expect(itemOf(w(), second).dependsOn).toEqual([]);
      expect(await refusal(service.followUp({ requestId: rid(), id: first, text: 'tiếp' }))).toBe(
        'work_item_status',
      );
      expect(await refusal(service.judgeAgain({ requestId: rid(), id: first }))).toBe(
        'work_item_status',
      );
      expect(await refusal(service.cleanWorktree({ requestId: rid(), id: first }))).toBe(
        'work_item_status',
      );
      expect(await refusal(service.pullCloud({ requestId: rid(), id: first }))).toBe(
        'cloud_pull_unavailable',
      );
      expect(await refusal(service.closeCloudIssue({ requestId: rid(), issue: 7 }))).toBe(
        'cloud_issue_unknown',
      );
      expect(await refusal(service.restore('nope'))).toBe('work_item_not_found');
      expect(
        await refusal(
          service.createWorkItems([{ text: 'x', assignee: { kind: 'new-session' } }], {
            squadRunId: 'not-a-uuid',
          }),
        ),
      ).toBe('invalid_request');
      await service.note({ requestId: rid(), id: first, text: 'Ghi chú' });
      expect(itemOf(w(), first).history.at(-1)?.message).toContain('Ghi chú');
      await service.setRole({
        requestId: rid(),
        agent: { kind: 'session', sessionId: 's-worker' },
        description: 'Người soát lỗi',
      });
      expect(service.snapshot().roles).toMatchObject([
        { agent: { kind: 'session', sessionId: 's-worker' }, description: 'Người soát lỗi' },
      ]);
      await service.setSettings({
        requestId: rid(),
        settings: { ...service.currentSettings(), maxParallel: 3 },
      });
      expect(service.currentSettings().maxParallel).toBe(3);
      await service.cancel({ requestId: rid(), id: second });
      await service.mark({ requestId: rid(), id: first, verdict: 'failed' });
      expect(itemOf(w(), first).status).toBe('failed');
      await service.checkClaude();
      await service.refreshDeliveries();
      await service.reconcileNow();
      expect(service.archivedItems()).toEqual([]);
    });

    it('TC-RR-ORDER-02 a session freed outside any call is seen by the next scheduleReconcile pass', async () => {
      world.coordinator.add({ id: 's-worker', status: 'busy' });
      const id = await w().service.create({
        requestId: rid(),
        text: 'Chờ phiên rảnh',
        assignee: { kind: 'session', sessionId: 's-worker' },
      });
      expect(itemOf(w(), id).status).toBe('queued');
      // Node frees the session (no call to work items), then publishes companyStateChanged.
      world.coordinator.set('s-worker', 'idle');
      w().service.scheduleReconcile();
      await until('the item sent', () => world.coordinator.submits.length === 1);
      await until('the item running', () => itemOf(w(), id).status === 'running');
    });

    it('TC-CONF-WI-JUDGE-01 a finished session item goes to review, the judge passes it, and settle listeners hear it', async () => {
      const settled: WorkItem[] = [];
      w().service.onItemSettled((item) => settled.push(item));
      const id = await busyItem(world, w(), 'Sửa lỗi đăng nhập');
      world.coordinator.reply('s-worker', 'Đã sửa xong, test xanh.');
      world.coordinator.set('s-worker', 'idle');
      await w().service.reconcileNow();
      expect(itemOf(w(), id)).toMatchObject({
        status: 'review',
        result: 'Đã sửa xong, test xanh.',
      });
      await until('a judge turn', () => world.judge.turns.length === 1);
      expect(world.judge.turns[0]?.prompt).toContain('Sửa lỗi đăng nhập');
      world.judge.turns[0]?.answer.resolve(
        JSON.stringify({ verdict: 'pass', reason: 'Đã có bằng chứng', followUp: '' }),
      );
      await until('the item done', () => itemOf(w(), id).status === 'done');
      expect(itemOf(w(), id).judge).toMatchObject({ status: 'verdict', verdict: 'pass' });
      await until('a settled item', () => settled.at(-1)?.status === 'done');
    });

    it('TC-CONF-WI-CLOSE-01 closing a folder stops its timers and nothing writes its work-items.json after', async () => {
      world.coordinator.add({ id: 's-worker', status: 'busy' });
      await w().service.create({
        requestId: rid(),
        text: 'Chờ',
        assignee: { kind: 'session', sessionId: 's-worker' },
      });
      await until('the first save', () => world.file() !== null);
      const service = w().service;
      await w().dispose();
      const closed = world.file();
      world.coordinator.set('s-worker', 'idle');
      service.scheduleReconcile();
      await sleep(500);
      expect(world.file()).toBe(closed);
      expect(world.coordinator.submits).toEqual([]);
    });

    it('TC-CONF-WI-CLOSE-02 a dispose after commit(running) still sends the prompt once, and the file says running', async () => {
      world.coordinator.add({ id: 's-worker' });
      const slow = gate<void>();
      world.coordinator.submitGate = slow.promise;
      const created = w().service.create({
        requestId: rid(),
        text: 'Gửi chậm',
        assignee: { kind: 'session', sessionId: 's-worker' },
      });
      await until('the prompt sent', () => world.coordinator.submits.length === 1);
      const closing = Promise.resolve(w().dispose());
      slow.resolve();
      await closing;
      await created.catch(() => undefined);
      expect(world.coordinator.submits).toHaveLength(1);
      const file = JSON.parse(world.file() ?? '{}') as { items?: { status: string }[] };
      expect(file.items?.map((item) => item.status)).toEqual(['running']);
    });

    it('TC-CONF-WI-CLOSE-02 a dispose while a judge turn runs aborts the turn', async () => {
      const id = await busyItem(world, w(), 'Việc cần chấm');
      world.coordinator.reply('s-worker', 'Xong.');
      world.coordinator.set('s-worker', 'idle');
      await w().service.reconcileNow();
      expect(itemOf(w(), id).status).toBe('review');
      await until('a judge turn', () => world.judge.turns.length === 1);
      await w().dispose();
      await until('the judge aborted', () => world.judge.turns[0]?.signal.aborted === true);
    });

    it('TC-WORKITEMS-FILES-01 work-items.json is written in one format by Node and by Rust', async () => {
      world.coordinator.add({ id: 's-worker', status: 'busy' });
      const id = await w().service.create({
        requestId: rid(),
        text: 'Định dạng tệp',
        assignee: { kind: 'session', sessionId: 's-worker' },
        priority: 1,
        acceptance: 'Có test',
        areas: ['server/a'],
      });
      await w().service.note({ requestId: rid(), id, text: 'Ghi chú' });
      await w().service.setRole({
        requestId: rid(),
        agent: { kind: 'session', sessionId: 's-worker' },
        description: 'Vai',
      });
      await w().dispose();
      wiring = undefined;
      expect(normalizedFile(world)).toContain('"status": "queued"');
      // Rust's bytes are Node's read-back bytes; Node's in-memory key order is not a format.
      if (implementation.rust) expect(normalizedFile(world)).toBe(readBackFile(world));
      formats.set(implementation.name, readBackFile(world));
      const all = [...formats.values()];
      if (all.length === 2) expect(all[1]).toBe(all[0]);
    });

    it.runIf(implementation.rust)(
      'TC-CONF-WI-DISPOSED-01 a command after dispose is refused with work_items_disposed',
      async () => {
        const service = w().service;
        await w().dispose();
        wiring = undefined;
        expect(await refusal(service.reconcileNow())).toBe('accepted');
        expect(
          await refusal(
            service.create({ requestId: rid(), text: 'Muộn', assignee: { kind: 'new-session' } }),
          ),
        ).toBe('work_items_disposed');
      },
    );

    it.runIf(implementation.rust)(
      'TC-CONF-WI-START-01 a second start of a live folder is refused with work_items_already_open',
      async () => {
        const client = implementation.client();
        const error = await client
          .call('workItems.start', {
            namespaceDir: world.namespaceDir,
            workspacePath: world.workspace,
            herdr: false,
            prepareWorktree: false,
            replica: { version: 1, sessions: [], compactProposals: [] },
          })
          .then(
            () => null,
            (failed: unknown) => failed,
          );
        expect(error).toBeInstanceOf(CompanyError);
        expect((error as CompanyError).code).toBe('work_items_already_open');
      },
    );

    it.runIf(implementation.rust)(
      'TC-CONF-WI-PIPE-01 scheduleReconcile after the pipe dropped does not reject, and passes run after the reconnect',
      async () => {
        world.coordinator.add({ id: 's-worker', status: 'busy' });
        const id = await w().service.create({
          requestId: rid(),
          text: 'Qua lúc đứt ống',
          assignee: { kind: 'session', sessionId: 's-worker' },
        });
        const client = implementation.client();
        const resynced = dropPipe(client);
        world.coordinator.set('s-worker', 'idle');
        expect(() => w().service.scheduleReconcile()).not.toThrow();
        await resynced;
        await until(
          'the item sent after the reconnect',
          () => world.coordinator.submits.length === 1,
        );
        await until('the item running', () => itemOf(w(), id).status === 'running');
      },
    );

    it.runIf(implementation.rust)(
      'TC-CONF-WI-SETTLE-01 a settle frame the pipe lost is heard again after the reconnect',
      async () => {
        world.coordinator.add({ id: 's-worker', status: 'busy' });
        const id = await w().service.create({
          requestId: rid(),
          text: 'Chốt qua lúc đứt ống',
          assignee: { kind: 'session', sessionId: 's-worker' },
        });
        const heard: WorkItem[] = [];
        w().service.onItemSettled((item) => heard.push(item));
        // The itemSettled frame is lost, as one queued on a connection that then drops.
        const client = implementation.client();
        const listeners = (client as unknown as { listeners: Map<string, unknown> }).listeners;
        const settled = listeners.get('workItems.itemSettled');
        listeners.set('workItems.itemSettled', new Set());
        try {
          await w().service.mark({ requestId: rid(), id, verdict: 'done' });
        } finally {
          listeners.set('workItems.itemSettled', settled);
        }
        expect(heard).toEqual([]);
        await dropPipe(client);
        await until('the settle heard again', () => heard.length > 0);
        expect(heard.map((item) => [item.id, item.status])).toEqual([[id, 'done']]);
      },
    );

    it('TC-CONF-WI-SETTLE-04 two items settled back to back are both heard', async () => {
      world.coordinator.add({ id: 's-worker', status: 'busy' });
      const ids = [
        await w().service.create({
          requestId: rid(),
          text: 'Chốt một',
          assignee: { kind: 'session', sessionId: 's-worker' },
        }),
        await w().service.create({
          requestId: rid(),
          text: 'Chốt hai',
          assignee: { kind: 'session', sessionId: 's-worker' },
        }),
      ];
      const heard: string[] = [];
      w().service.onItemSettled((item) => heard.push(item.id));
      await Promise.all(
        ids.map((id) => w().service.mark({ requestId: rid(), id, verdict: 'done' })),
      );
      await until('both settles heard', () => heard.length >= 2);
      await sleep(200);
      expect([...heard].sort()).toEqual([...ids].sort());
    });

    it.runIf(implementation.rust)(
      'TC-CONF-WI-SETTLE-02 settle frames heard out of seq order are each heard once',
      async () => {
        world.coordinator.add({ id: 's-worker', status: 'busy' });
        const first = await w().service.create({
          requestId: rid(),
          text: 'Khung một',
          assignee: { kind: 'session', sessionId: 's-worker' },
        });
        const second = await w().service.create({
          requestId: rid(),
          text: 'Khung hai',
          assignee: { kind: 'session', sessionId: 's-worker' },
        });
        const heard: string[] = [];
        w().service.onItemSettled((item) => heard.push(item.id));
        const deliver = settleDelivery(implementation.client(), world);
        deliver(1002, itemOf(w(), second));
        deliver(1001, itemOf(w(), first));
        deliver(1002, itemOf(w(), second));
        expect(heard).toEqual([second, first]);
      },
    );

    it.runIf(implementation.rust)(
      'TC-CONF-WI-SETTLE-03 a direct settle frame that arrives before the resync answer hides none of its frames',
      async () => {
        world.coordinator.add({ id: 's-worker', status: 'busy' });
        const id = await w().service.create({
          requestId: rid(),
          text: 'Chốt chen giữa resync',
          assignee: { kind: 'session', sessionId: 's-worker' },
        });
        const other = await w().service.create({
          requestId: rid(),
          text: 'Khung trực tiếp',
          assignee: { kind: 'session', sessionId: 's-worker' },
        });
        const heard: WorkItem[] = [];
        w().service.onItemSettled((item) => heard.push(item));
        const client = implementation.client();
        const listeners = (client as unknown as { listeners: Map<string, unknown> }).listeners;
        const settled = listeners.get('workItems.itemSettled');
        listeners.set('workItems.itemSettled', new Set());
        try {
          await w().service.mark({ requestId: rid(), id, verdict: 'done' });
        } finally {
          listeners.set('workItems.itemSettled', settled);
        }
        // The resync answer is held back while a newer frame comes straight from Rust.
        const held = gate<void>();
        const patched = client as unknown as { call: RustRpcClient['call'] };
        const call = client.call.bind(client);
        patched.call = (async (method: string, params?: unknown, deadline?: number | null) => {
          const answer: unknown = await call(method, params, deadline);
          if (method === 'workItems.$nodeReplica') await held.promise;
          return answer;
        }) as RustRpcClient['call'];
        try {
          await dropPipe(client);
          settleDelivery(client, world)(1_000_000, itemOf(w(), other));
          held.resolve();
          await until('the lost settle heard', () =>
            heard.some((item) => item.id === id && item.status === 'done'),
          );
        } finally {
          delete (patched as { call?: unknown }).call;
        }
      },
    );

    it.runIf(implementation.rust)(
      'TC-CONF-WI-PIPE-02 a pipe drop while a prompt is being submitted keeps the item running and submits it once',
      async () => {
        world.coordinator.add({ id: 's-worker' });
        const slow = gate<void>();
        world.coordinator.submitGate = slow.promise;
        const created = w()
          .service.create({
            requestId: rid(),
            text: 'Gửi qua lúc đứt ống',
            assignee: { kind: 'session', sessionId: 's-worker' },
          })
          .catch(() => undefined);
        await until('the prompt sent', () => world.coordinator.submits.length === 1);
        await dropPipe(implementation.client());
        slow.resolve();
        await created;
        await w().service.reconcileNow();
        await sleep(300);
        expect(
          w()
            .service.snapshot()
            .items.map((item) => item.status),
        ).toEqual(['running']);
        expect(world.coordinator.submits).toHaveLength(1);
      },
    );

    it.runIf(implementation.rust)(
      'TC-CONF-WI-PIPE-03 a pipe drop while the judge runs keeps the turn and applies its verdict once',
      async () => {
        const id = await busyItem(world, w(), 'Chấm qua lúc đứt ống');
        world.coordinator.reply('s-worker', 'Xong, có test.');
        world.coordinator.set('s-worker', 'idle');
        await w().service.reconcileNow();
        await until('a judge turn', () => world.judge.turns.length === 1);
        await dropPipe(implementation.client());
        world.judge.turns[0]?.answer.resolve(
          JSON.stringify({ verdict: 'pass', reason: 'Đủ bằng chứng', followUp: '' }),
        );
        await until('the item done', () => itemOf(w(), id).status === 'done');
        expect(world.judge.turns).toHaveLength(1);
        expect(itemOf(w(), id).judge).toMatchObject({ status: 'verdict', verdict: 'pass' });
      },
    );

    it.runIf(implementation.rust)(
      'TC-CONF-WI-CLOSE-02 a dispose the pipe lost is sent again after the reconnect and joins the same close',
      async () => {
        world.coordinator.add({ id: 's-worker' });
        const slow = gate<void>();
        world.coordinator.submitGate = slow.promise;
        void w()
          .service.create({
            requestId: rid(),
            text: 'Gửi chậm',
            assignee: { kind: 'session', sessionId: 's-worker' },
          })
          .catch(() => undefined);
        await until('the prompt sent', () => world.coordinator.submits.length === 1);
        const closing = Promise.resolve(w().dispose());
        wiring = undefined;
        await dropPipe(implementation.client());
        slow.resolve();
        await closing;
        expect(world.coordinator.submits).toHaveLength(1);
        expect(fs.existsSync(path.join(world.namespaceDir, 'rust-instance.lock'))).toBe(false);
        // Node ran the prompt: the item is not failed for an answer the close cut off.
        const file = JSON.parse(world.file() ?? '{}') as { items?: { status: string }[] };
        expect(file.items?.map((item) => item.status)).toEqual(['running']);
      },
    );

    it.runIf(implementation.rust)(
      'TC-CONF-WI-CLOSE-02 a dispose sent again after the close ended gets the answer that close gave',
      async () => {
        // The last save fails: Rust's temp file name is taken by a folder.
        fs.mkdirSync(path.join(world.namespaceDir, 'work-items.json.rust.tmp'));
        await w()
          .service.setRole({
            requestId: rid(),
            agent: { kind: 'session', sessionId: 's-any' },
            description: 'Vai',
          })
          .catch(() => undefined);
        await w().dispose();
        wiring = undefined;
        // As the answer a pipe drop lost: the tombstone answers, not the unknown-folder default.
        const again = await implementation
          .client()
          .call<{ flushed: boolean }>('workItems.dispose', { namespaceDir: world.namespaceDir });
        expect(again).toEqual({ flushed: false });
      },
    );

    it.runIf(implementation.rust)(
      'TC-CONF-WI-CLOSE-02 a close past CLOSE_WAIT rejects with settled, holds the lock, and a new start gets work_items_closing',
      async () => {
        world.coordinator.add({ id: 's-worker' });
        const slow = gate<void>();
        world.coordinator.submitGate = slow.promise;
        void w()
          .service.create({
            requestId: rid(),
            text: 'Gửi rất chậm',
            assignee: { kind: 'session', sessionId: 's-worker' },
          })
          .catch(() => undefined);
        await until('the prompt sent', () => world.coordinator.submits.length === 1);
        const failure = await Promise.resolve(w().dispose()).then(
          () => null,
          (error: { settled?: Promise<void> }) => error,
        );
        wiring = undefined;
        expect(failure?.settled).toBeInstanceOf(Promise);
        expect(fs.existsSync(path.join(world.namespaceDir, 'rust-instance.lock'))).toBe(true);
        const restart = await rustWorkItems(implementation.client())(world.options()).then(
          () => 'started',
          (error: unknown) => (error instanceof CompanyError ? error.code : String(error)),
        );
        expect(restart).toBe('work_items_closing');
        slow.resolve();
        await failure?.settled;
        await until(
          'the lock released',
          () => !fs.existsSync(path.join(world.namespaceDir, 'rust-instance.lock')),
        );
      },
    );
  });
}

describe('work items stub over a scripted Rust peer', () => {
  type Reverse = (params: unknown) => Promise<unknown>;
  /** A reverse call's resend window in Rust (`SESSION_CALL`). */
  const KEEP_MS = 15 * 60_000;
  let world: World;
  let now = 1_000_000_000;

  beforeEach(() => {
    world = createWorld();
    vi.spyOn(Date, 'now').mockImplementation(() => now);
  });

  afterEach(() => {
    vi.restoreAllMocks();
    fs.rmSync(world.root, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  });

  const folderState = () => ({
    version: 1,
    message: { items: [] },
    archived: [],
    settings: {},
  });

  const scripted = () => {
    const handlers = new Map<string, Reverse>();
    const resyncs: (() => void)[] = [];
    const sent: { method: string; params: unknown }[] = [];
    const answers = new Map<string, unknown>([['workItems.start', folderState()]]);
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
      call: (method: string, params: unknown) => {
        sent.push({ method, params });
        return Promise.resolve(answers.get(method) ?? null);
      },
    } as unknown as RustRpcClient;
    return {
      client,
      sent,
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

  /** `workItems.submit` as Rust sends it, with its key and how long Rust may send that key again. */
  const prompt = (key: string, keepMs: number) => ({
    namespaceDir: world.namespaceDir,
    sessionId: 's-worker',
    text: 'Việc ' + key,
    mode: 'company',
    requestId: rid(),
    key,
    keepMs,
  });

  const submitter = async (): Promise<Reverse> => {
    const peer = scripted();
    await rustWorkItems(peer.client)(world.options());
    world.coordinator.add({ id: 's-worker' });
    return peer.reverse('workItems.submit');
  };

  it('TC-CONF-WI-ONCE-01 an answer is kept as long as Rust may send its key again', async () => {
    const submit = await submitter();
    await submit(prompt('submit-1', KEEP_MS));
    // The machine slept past the old 10 minutes; Rust's window for the key is still open.
    now += 11 * 60_000;
    await submit(prompt('submit-2', KEEP_MS));
    await submit(prompt('submit-1', 4 * 60_000));
    expect(world.coordinator.submits).toHaveLength(2);
  });

  it('TC-CONF-WI-ONCE-02 a full answer memory never drops a call that is still running', async () => {
    const submit = await submitter();
    const slow = gate<void>();
    world.coordinator.submitGate = slow.promise;
    const running = submit(prompt('submit-run', KEEP_MS));
    world.coordinator.submitGate = null;
    for (let n = 0; n < 256; n += 1) await submit(prompt('submit-fill-' + n, KEEP_MS));
    const again = submit(prompt('submit-run', KEEP_MS));
    slow.resolve();
    await Promise.all([running, again]);
    expect(world.coordinator.submits).toHaveLength(257);
  });

  it('TC-CONF-WI-ONCE-03 a full answer memory drops the expired answers first', async () => {
    const submit = await submitter();
    await submit(prompt('submit-kept', KEEP_MS));
    await submit(prompt('submit-short', 1_000));
    now += 2 * 60_000;
    for (let n = 0; n < 255; n += 1) await submit(prompt('submit-fill-' + n, KEEP_MS));
    await submit(prompt('submit-kept', KEEP_MS));
    expect(world.coordinator.submits).toHaveLength(257);
  });

  it('TC-CONF-WI-SETTLE-05 frames Rust no longer keeps do not hold the resync mark back', async () => {
    const peer = scripted();
    const wiring = await rustWorkItems(peer.client)(world.options());
    const heard: string[] = [];
    wiring.service.onItemSettled((item) => heard.push(item.id));
    peer.answer('workItems.$nodeReplica', {
      ...folderState(),
      settled: [{ seq: 300, item: { id: 'w-300' } }],
      settledMore: false,
      settledOldest: 300,
    });
    peer.resync();
    await until('the frame heard', () => heard.length === 1);
    peer.resync();
    const asked = peer.sent
      .filter((call) => call.method === 'workItems.$nodeReplica')
      .map((call) => (call.params as { settledAfter: number }).settledAfter);
    expect(asked).toEqual([0, 300]);
    expect(heard).toEqual(['w-300']);
  });
});
