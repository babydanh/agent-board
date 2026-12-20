/**
 * Seams for the P3 slices (task 3.0b, design §12b.6): TC-SLICE-01..09.
 *
 * Every slice placeholder that a test needs is mocked with a fake Rust factory, so a listed token
 * routes to the fake and an unlisted one to Node. Nothing here touches the real board, the real
 * ~/.pixel-agents or a real Rust host: HOME is a temp dir and the RPC peer is a scripted server.
 */

import { spawnSync } from 'node:child_process';
import { createHmac, randomUUID } from 'node:crypto';
import * as fs from 'node:fs';
import * as net from 'node:net';
import * as os from 'node:os';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';

import fastifyWebsocket from '@fastify/websocket';
import Fastify, { type FastifyInstance } from 'fastify';
import { afterAll, afterEach, describe, expect, it, vi } from 'vitest';
import { WebSocket } from 'ws';

import type { CompanyDiagnostics } from '../../core/src/company.js';
import { parseServerFrame, type TerminalServerFrame } from '../../core/src/terminalFrames.js';
import type {
  CompanyCommandServices,
  CompanyTerminalGateway,
} from '../src/company/clientCommands.js';
import type { WorkspaceCompanyCoordinatorEffects } from '../src/company/companyCoordinatorRuntime.js';
import type { CompanyRuntime } from '../src/company/companyRuntime.js';
import type { WorkspaceCompanyHost } from '../src/company/workspaceCompanyHost.js';
import type { RustRpcClient as RustRpcClientType } from '../src/rust/rpcClient.js';
import type { RustRpcEnv } from '../src/rust/services.js';
import type { PtySessionManagerPort } from '../src/rust/terminal.js';

const tempHome = fs.mkdtempSync(path.join(os.tmpdir(), 'pa-slices-'));

vi.mock('os', async () => {
  const actual = await vi.importActual<typeof import('os')>('os');
  return { ...actual, homedir: () => tempHome };
});

/** What the fake Rust slices saw; reset after each test. */
const fakes = vi.hoisted(() => ({
  handled: [] as string[],
  closed: { library: [] as string[], fleet: [] as string[], projects: [] as string[] },
  workItems: null as null | ((options: unknown) => Promise<unknown>),
  squad: null as null | ((options: unknown) => Promise<unknown>),
}));

vi.mock('../src/rust/library.js', () => ({
  rustLibrary: vi.fn(() => ({
    handle: (msg: Record<string, unknown>, _send: unknown, context: { socketId: string }) => {
      if (msg.type !== 'sliceProbe') return false;
      fakes.handled.push(context.socketId);
      return true;
    },
    resolveProofPath: () => Promise.reject(new Error('no proof')),
    socketClosed: (socketId: string) => fakes.closed.library.push(socketId),
  })),
}));
vi.mock('../src/rust/fleet.js', () => ({
  rustFleet: vi.fn(() => ({
    handle: () => false,
    socketClosed: (socketId: string) => fakes.closed.fleet.push(socketId),
    guardRiskCounts: () => Promise.resolve({ red: 0, yellow: 0 }),
    branchCollisions: () => Promise.reject(new Error('unused')),
    cloud: () => {
      throw new Error('unused');
    },
    localGuard: () => null,
  })),
}));
vi.mock('../src/rust/projects.js', () => ({
  rustProjects: vi.fn(() => ({
    handle: () => false,
    socketClosed: (socketId: string) => fakes.closed.projects.push(socketId),
    runtime: () => {
      throw new Error('unused');
    },
  })),
}));
vi.mock('../src/rust/terminal.js', () => ({ rustTerminal: vi.fn(() => ({})) }));
vi.mock('../src/rust/runners.js', () => {
  const runner = { run: () => Promise.reject(new Error('unused')) };
  return {
    rustRunners: vi.fn(() => ({
      claudeRuns: () => ({}),
      agyRuns: () => ({}),
      claudeAuth: () => ({}),
      claudeMcp: () => ({}),
      ompLeader: () => runner,
      claudeTurn: () => runner,
      agyTurn: () => runner,
    })),
  };
});
vi.mock('../src/rust/workItems.js', () => ({
  rustWorkItems: vi.fn(() => (options: unknown) => fakes.workItems!(options)),
}));
vi.mock('../src/rust/squad.js', () => ({
  rustSquad: vi.fn(() => (options: unknown) => fakes.squad!(options)),
}));

// Imported after the mocks, so every consumer sees the fake factories and the temp HOME.
const slices = await import('../src/rust/slices.js');
const { RustRpcClient } = await import('../src/rust/rpcClient.js');
const { takeRustRpcEnv } = await import('../src/rust/services.js');
const { PixelAgentsServer } = await import('../src/server.js');
const { AgentStateStore } = await import('../src/agentStateStore.js');
const { registerTerminalRoutes } = await import('../src/terminal/terminalRoutes.js');
const { registerShareRoutes } = await import('../src/share/shareRoutes.js');
const { ShareStore } = await import('../src/share/shareStore.js');
const { CompanyOwnership, RUST_INSTANCE_LOCK_FILE } =
  await import('../src/company/companyOwnership.js');
const { companyNamespaceDir, resolveWorkspaceKey } = await import('../src/company/companyStore.js');
const { COMPANY_OWNER_DESCRIPTOR_FILE } = await import('../src/company/constants.js');
const { openWorkspaceCompany } = await import('../src/company/workspaceCompanyHost.js');
const { CompanyWorkspaceRegistry } = await import('../src/company/workspaceRegistry.js');
const placeholders = {
  library: (await import('../src/rust/library.js')).rustLibrary,
  fleet: (await import('../src/rust/fleet.js')).rustFleet,
  projects: (await import('../src/rust/projects.js')).rustProjects,
};

const SERVER_SRC = fileURLToPath(new URL('../src/', import.meta.url));
const CLI = fileURLToPath(new URL('../../dist/cli.js', import.meta.url));
const NO_CLIENT = {} as RustRpcClientType;

function envListing(...tokens: string[]): RustRpcEnv {
  return {
    endpoint: 'unused',
    secret: 'unused',
    services: new Set(tokens.map((token) => token.toLowerCase())),
  };
}

function deferred(): { promise: Promise<void>; resolve: () => void } {
  let resolve: () => void = () => undefined;
  const promise = new Promise<void>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

afterEach(() => {
  slices.setRustSlices(null, null);
  fakes.handled.length = 0;
  for (const list of Object.values(fakes.closed)) list.length = 0;
  fakes.workItems = null;
  fakes.squad = null;
  vi.clearAllMocks();
});

afterAll(() => {
  fs.rmSync(tempHome, { recursive: true, force: true });
});

/** Runs the built board with a token list; it must refuse before touching anything. */
function runBoard(services: string): { status: number | null; output: string } {
  const env: NodeJS.ProcessEnv = {};
  for (const [key, value] of Object.entries(process.env)) {
    if (!key.startsWith('PIXEL_AGENTS_')) env[key] = value;
  }
  // Dropped with the other PIXEL_AGENTS_* above: the board's git guard scans an empty folder.
  const guardRoots = path.join(tempHome, 'git-guard-roots');
  fs.mkdirSync(guardRoots, { recursive: true });
  Object.assign(env, {
    HOME: tempHome,
    USERPROFILE: tempHome,
    PIXEL_AGENTS_GIT_GUARD_ROOTS: guardRoots,
    // A pipe nobody serves: the check must refuse before any connect.
    PIXEL_AGENTS_RPC:
      process.platform === 'win32'
        ? '\\\\.\\pipe\\pa-slices-' + randomUUID()
        : path.join(tempHome, 'none.sock'),
    PIXEL_AGENTS_RPC_SECRET: 'x'.repeat(64),
    PIXEL_AGENTS_RUST_SERVICES: services,
  });
  const result = spawnSync(process.execPath, [CLI, '--port', '0'], {
    env,
    encoding: 'utf8',
    timeout: 60_000,
  });
  return { status: result.status, output: (result.stdout ?? '') + (result.stderr ?? '') };
}

describe('startup check of the slice tokens', () => {
  it('TC-SLICE-01: a listed token whose stub is a placeholder exits 78 with rust_service_not_ported', () => {
    // `workItems` (its Requires listed too) stays a placeholder until its lane ports it.
    const run = runBoard('herdr,ledger,runners,workItems');
    expect({
      status: run.status,
      refused: run.output.includes('rust_service_not_ported: workItems'),
    }).toEqual({ status: 78, refused: true });
  });

  it('TC-SLICE-02: workItems without runners exits 78 with rust_service_requires', () => {
    const run = runBoard('herdr,ledger,workItems');
    expect({
      status: run.status,
      refused: run.output.includes('rust_service_requires: workItems needs runners'),
    }).toEqual({ status: 78, refused: true });
  });

  it('TC-SLICE-02: in process, Requires is checked before the placeholder and P2 tokens count', () => {
    const ported = { ...slices.portedRustSlices(), workItems: false };
    expect(() =>
      slices.checkRustSlices(envListing('herdr', 'ledger', 'workItems'), ported),
    ).toThrow('rust_service_requires: workItems needs runners');
    expect(() =>
      slices.checkRustSlices(envListing('herdr', 'ledger', 'runners', 'workItems'), ported),
    ).toThrow('rust_service_not_ported: workItems');
    expect(() =>
      slices.checkRustSlices(envListing('fleet', 'terminal'), slices.portedRustSlices()),
    ).toThrow('rust_service_requires: fleet needs ledger');
  });
});

function openWs(port: number, token: string): Promise<WebSocket> {
  const socket = new WebSocket('ws://127.0.0.1:' + port + '/ws?token=' + encodeURIComponent(token));
  return new Promise((resolve, reject) => {
    socket.once('open', () => resolve(socket));
    socket.once('error', reject);
  });
}

describe('seams with nothing listed', () => {
  it('TC-SLICE-03: every slice builds the Node object and never calls its Rust factory', () => {
    slices.setRustSlices(null, null);
    const names = Object.keys(slices.SLICE_REQUIRES) as (keyof typeof slices.SLICE_REQUIRES)[];
    const picked = names.map((name) => {
      const rust = vi.fn(() => 'rust');
      const node = vi.fn(() => 'node');
      const value = slices.rustSlice(name, rust, node);
      return { name, value, rust: rust.mock.calls.length, node: node.mock.calls.length };
    });
    expect(picked).toEqual(names.map((name) => ({ name, value: 'node', rust: 0, node: 1 })));
  });

  it('TC-SLICE-03: a listed token without a connected client still builds the Node object', () => {
    slices.setRustSlices(envListing('library'), null);
    const node = vi.fn(() => 'node');
    expect(slices.rustSlice('library', () => 'rust', node)).toBe('node');
  });

  it('TC-SLICE-03: each placeholder factory is reached through rustSlice in a consumer', () => {
    const sources: string[] = [];
    const walk = (dir: string): void => {
      for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
        const full = path.join(dir, entry.name);
        if (entry.isDirectory()) {
          if (entry.name !== 'rust') walk(full);
        } else if (entry.name.endsWith('.ts')) {
          sources.push(fs.readFileSync(full, 'utf8'));
        }
      }
    };
    walk(SERVER_SRC);
    const all = sources.join('\n');
    const factories: Record<string, string> = {
      supervisor: 'rustSupervisor',
      ompBridge: 'rustOmpBridge',
      runners: 'rustRunners',
      library: 'rustLibrary',
      terminal: 'rustTerminal',
      fleet: 'rustFleet',
      projects: 'rustProjects',
      workItems: 'rustWorkItems',
      squad: 'rustSquad',
    };
    const missing = Object.entries(factories).filter(
      ([name, factory]) =>
        !new RegExp("rustSlice(<[^(]*>)?\\(\\s*'" + name + "',\\s*" + factory + '\\b').test(all),
    );
    expect(missing).toEqual([]);
  });

  it('TC-SLICE-03: the socket families run in Node with nothing listed', async () => {
    const server = new PixelAgentsServer();
    const config = await server.start({ embedded: false, store: new AgentStateStore() });
    try {
      const socket = await openWs(config.port, config.token);
      socket.send(JSON.stringify({ type: 'sliceProbe' }));
      await new Promise((resolve) => setTimeout(resolve, 200));
      socket.close();
      await new Promise((resolve) => setTimeout(resolve, 200));
      expect({
        handled: fakes.handled.length,
        closed:
          fakes.closed.library.length + fakes.closed.fleet.length + fakes.closed.projects.length,
        factories: [placeholders.library, placeholders.fleet, placeholders.projects].map(
          (factory) => vi.mocked(factory!).mock.calls.length,
        ),
      }).toEqual({ handled: 0, closed: 0, factories: [0, 0, 0] });
    } finally {
      await server.stop();
    }
  });
});

describe('client sockets and the F seams', () => {
  it('TC-SLICE-04: each /ws socket gets its own socketId and its close reaches every F seam', async () => {
    slices.setRustSlices(
      envListing('library', 'fleet', 'projects', 'terminal', 'ledger', 'herdr'),
      NO_CLIENT,
    );
    const server = new PixelAgentsServer();
    const config = await server.start({ embedded: false, store: new AgentStateStore() });
    try {
      const first = await openWs(config.port, config.token);
      first.send(JSON.stringify({ type: 'sliceProbe' }));
      await expect.poll(() => fakes.handled.length).toBe(1);
      const second = await openWs(config.port, config.token);
      second.send(JSON.stringify({ type: 'sliceProbe' }));
      await expect.poll(() => fakes.handled.length).toBe(2);
      first.close();
      await expect.poll(() => fakes.closed.projects.length).toBe(1);
      second.close();
      await expect.poll(() => fakes.closed.projects.length).toBe(2);
      const [one, two] = fakes.handled;
      expect({
        distinct: one !== two && one.length > 0,
        library: fakes.closed.library,
        fleet: fakes.closed.fleet,
        projects: fakes.closed.projects,
      }).toEqual({
        distinct: true,
        library: [one, two],
        fleet: [one, two],
        projects: [one, two],
      });
    } finally {
      await server.stop();
    }
  });
});

/** A scripted Rust peer: answers the hello as pa-rpc does, close wait included. */
async function scriptedPeer(secret: string) {
  const endpoint =
    process.platform === 'win32'
      ? '\\\\.\\pipe\\pa-slices-rpc-' + randomUUID()
      : path.join(tempHome, 'rpc-' + randomUUID() + '.sock');
  const sockets: net.Socket[] = [];
  const hellos: Record<string, unknown>[] = [];
  const server = net.createServer((socket) => {
    sockets.push(socket);
    socket.setEncoding('utf8');
    socket.on('error', () => undefined);
    let buffer = '';
    socket.on('data', (chunk: string) => {
      const lines = (buffer + chunk).split('\n');
      buffer = lines.pop() ?? '';
      for (const line of lines) {
        const frame = JSON.parse(line) as { id?: number; params?: Record<string, unknown> };
        if (frame.id !== 0) continue;
        hellos.push(frame.params ?? {});
        const proof = createHmac('sha256', secret)
          .update(String(frame.params?.nonce))
          .digest('hex');
        const result = { protocol: 1, proof, closeWaitMs: 15_000 };
        socket.write(JSON.stringify({ jsonrpc: '2.0', id: 0, result }) + '\n');
      }
    });
  });
  await new Promise<void>((resolve) => server.listen(endpoint, resolve));
  return { endpoint, sockets, hellos, close: () => server.close() };
}

describe('terminal replay and the RPC client', () => {
  let app: FastifyInstance | undefined;
  afterEach(async () => {
    await app?.close();
    app = undefined;
  });

  /** A session whose port can redraw the whole screen. */
  function replayingSession() {
    const replays = new Set<(s: { data: string; cols: number; rows: number }) => void>();
    return {
      replays,
      session: {
        cols: 80,
        rows: 24,
        snapshot: () => Promise.resolve('FIRST'),
        onData: () => () => undefined,
        onExit: () => () => undefined,
        write: () => undefined,
        resize: () => undefined,
        onReplay(listener: (s: { data: string; cols: number; rows: number }) => void) {
          replays.add(listener);
          return () => replays.delete(listener);
        },
      },
    };
  }

  async function listen(register: (instance: FastifyInstance) => void): Promise<number> {
    app = Fastify();
    await app.register(fastifyWebsocket);
    register(app);
    await app.listen({ port: 0, host: '127.0.0.1' });
    const address = app.server.address();
    return typeof address === 'object' && address !== null ? address.port : 0;
  }

  function frames(url: string): { frames: TerminalServerFrame[]; socket: WebSocket } {
    const socket = new WebSocket(url);
    const received: TerminalServerFrame[] = [];
    socket.on('message', (data) => {
      const frame = parseServerFrame(data.toString());
      if (frame) received.push(frame);
    });
    socket.on('error', () => undefined);
    return { frames: received, socket };
  }

  it('TC-SLICE-06: an onReplay from the terminal port reaches /terminal as a replay frame', async () => {
    const { replays, session } = replayingSession();
    const ptyManager = { get: () => session } as unknown as PtySessionManagerPort;
    const port = await listen((instance) =>
      registerTerminalRoutes(instance, {
        token: 'tok',
        allowedHostnames: new Set(['127.0.0.1', 'localhost']),
        ptyManager,
      }),
    );
    const viewer = frames('ws://127.0.0.1:' + port + '/terminal/1?token=tok');
    await expect.poll(() => viewer.frames.length).toBe(1);
    for (const listener of replays) listener({ data: 'REDRAWN', cols: 90, rows: 30 });
    await expect.poll(() => viewer.frames.length).toBe(2);
    viewer.socket.terminate();
    expect(viewer.frames).toEqual([
      { type: 'replay', data: 'FIRST', cols: 80, rows: 24 },
      { type: 'replay', data: 'REDRAWN', cols: 90, rows: 30 },
    ]);
  });

  it('TC-SLICE-06: an onReplay reaches a share viewer as a replay frame', async () => {
    const { replays, session } = replayingSession();
    const shares = new ShareStore();
    const port = await listen((instance) =>
      registerShareRoutes(instance, { shares, feedFor: () => session }),
    );
    const { token } = shares.create({ target: { kind: 'cloud', terminalId: 1 }, label: 'label' });
    const viewer = frames('ws://127.0.0.1:' + port + '/share-ws/' + token);
    await expect.poll(() => viewer.frames.length).toBe(1);
    for (const listener of replays) listener({ data: 'REDRAWN', cols: 90, rows: 30 });
    await expect.poll(() => viewer.frames.length).toBe(2);
    viewer.socket.terminate();
    expect(viewer.frames[1]).toEqual({ type: 'replay', data: 'REDRAWN', cols: 90, rows: 30 });
  });

  it('TC-SLICE-06: connected is false while no socket is open and a call then rejects disconnected', async () => {
    const secret = 'slice-secret';
    const peer = await scriptedPeer(secret);
    const client = await RustRpcClient.connect({
      endpoint: peer.endpoint,
      secret,
      reconnect: false,
    });
    try {
      const before = client.connected;
      peer.sockets[0].destroy();
      await expect.poll(() => client.connected).toBe(false);
      await expect(client.call('echo.say', ['x'], 200)).rejects.toMatchObject({
        code: 'disconnected',
      });
      expect({ before, closeWaitMs: client.closeWaitMs }).toEqual({
        before: true,
        closeWaitMs: 15_000,
      });
    } finally {
      client.close();
      peer.close();
    }
  });

  it('TC-RPC-11: the hello carries the generation the host put in the environment', async () => {
    const secret = 'slice-secret';
    const peer = await scriptedPeer(secret);
    const env: NodeJS.ProcessEnv = {
      PIXEL_AGENTS_RPC: peer.endpoint,
      PIXEL_AGENTS_RPC_SECRET: secret,
      PIXEL_AGENTS_RPC_GENERATION: '7',
      PIXEL_AGENTS_RUST_SERVICES: 'library',
    };
    const rust = takeRustRpcEnv(env);
    const client = await RustRpcClient.connect({
      endpoint: rust!.endpoint,
      secret: rust!.secret,
      generation: rust!.generation,
      reconnect: false,
    });
    try {
      expect({ generation: peer.hellos[0]?.generation, leftover: Object.keys(env) }).toEqual({
        generation: 7,
        leftover: ['PIXEL_AGENTS_RUST_SERVICES'],
      });
    } finally {
      client.close();
      peer.close();
    }
  });
});

// ── Folder ownership and owner disposal (design §12b.4.8) ──────────────────────

const DIAGNOSTICS: CompanyDiagnostics = {
  liveRunners: 0,
  modelLeases: 0,
  nativeJobs: 0,
  queuedTasks: 0,
  pendingQuestions: 0,
  retainedSessions: 0,
  archivedSessions: 0,
  terminalBufferedBytes: 0,
  ownedHandleCount: 0,
  measuredAt: '2026-12-19T00:00:00.000Z',
};

/** A runtime that answers every coordinator effect with nothing. */
function quietRuntime(): CompanyRuntime {
  const effects = new Proxy(
    {},
    {
      get: (_target, property) => {
        if (property === 'then') return undefined;
        if (property === 'diagnostics') return () => DIAGNOSTICS;
        if (property === 'getModelCatalog') return () => Promise.resolve([]);
        return () => Promise.resolve(undefined);
      },
    },
  ) as WorkspaceCompanyCoordinatorEffects;
  return {
    effects,
    terminal: {} as CompanyTerminalGateway,
    setLiveRunnerLimits: () => undefined,
    modelCatalog: () => Promise.resolve([]),
    sessionInfo: () => Promise.reject(new Error('none')),
    checkPrerequisite: () => Promise.resolve({ satisfied: false, reason: 'test' }),
    isTerminalAttached: () => false,
    dispose: () => Promise.resolve(),
  } as unknown as CompanyRuntime;
}

/** A service object whose every method is a no-op (the fakes never run work). */
const quietService = new Proxy(
  {},
  { get: (_target, property) => (property === 'then' ? undefined : () => undefined) },
);

/** An error a stub's dispose or start rejects with while Rust still saves. */
function stillSaving(message: string, settled: Promise<void>): Error {
  return Object.assign(new Error(message), { settled });
}

async function freshWorkspace(): Promise<string> {
  const dir = path.join(tempHome, 'ws-' + randomUUID());
  await fs.promises.mkdir(dir, { recursive: true });
  return dir;
}

function openOwner(workspacePath: string, ownership: InstanceType<typeof CompanyOwnership>) {
  return openWorkspaceCompany({
    workspacePath,
    onMessage: () => undefined,
    runtimeFactory: () => Promise.resolve(quietRuntime()),
    runnerCommand: { file: '', args: [] },
    ownership,
    connectTimeoutMs: 2_000,
    requestTimeoutMs: 5_000,
  });
}

const WORK_ITEM_TOKENS = ['herdr', 'ledger', 'runners', 'workItems', 'squad'];

describe('owner dispose and the open path with Rust work items and squad', () => {
  it('TC-SLICE-05: release waits for the settled of every failed step; the other steps still run', async () => {
    slices.setRustSlices(envListing(...WORK_ITEM_TOKENS), NO_CLIENT);
    const workItemsSaved = deferred();
    const squadSaved = deferred();
    const workItemsDispose = vi.fn(() =>
      Promise.reject(stillSaving('work items still saving', workItemsSaved.promise)),
    );
    fakes.workItems = () => Promise.resolve({ service: quietService, dispose: workItemsDispose });
    fakes.squad = () =>
      Promise.resolve({
        service: quietService,
        dispose: () => Promise.reject(stillSaving('squad still saving', squadSaved.promise)),
      });
    const ownership = new CompanyOwnership();
    const release = vi.spyOn(ownership, 'release');
    const host: WorkspaceCompanyHost = await openOwner(await freshWorkspace(), ownership);
    await expect(host.dispose()).rejects.toThrow('squad still saving');
    const afterDispose = {
      release: release.mock.calls.length,
      workItems: workItemsDispose.mock.calls.length,
    };
    workItemsSaved.resolve();
    await new Promise((resolve) => setTimeout(resolve, 50));
    const afterOne = release.mock.calls.length;
    squadSaved.resolve();
    await expect.poll(() => release.mock.calls.length).toBe(1);
    expect({ afterDispose, afterOne }).toEqual({
      afterDispose: { release: 0, workItems: 1 },
      afterOne: 0,
    });
  });

  it('TC-SLICE-07: startSquad failing after startWorkItems disposes work items and releases after every settled', async () => {
    slices.setRustSlices(envListing(...WORK_ITEM_TOKENS), NO_CLIENT);
    const workItemsSaved = deferred();
    const squadSaved = deferred();
    const workItemsDispose = vi.fn(() =>
      Promise.reject(stillSaving('work items still saving', workItemsSaved.promise)),
    );
    fakes.workItems = () => Promise.resolve({ service: quietService, dispose: workItemsDispose });
    fakes.squad = () => Promise.reject(stillSaving('squad start timed out', squadSaved.promise));
    const ownership = new CompanyOwnership();
    const release = vi.spyOn(ownership, 'release');
    // The open's own error is thrown; the first cleanup failure (still saving) is its cause.
    const opened = await openOwner(await freshWorkspace(), ownership).then(
      () => null,
      (error: unknown) => error as Error & { cause?: Error & { settled?: unknown } },
    );
    expect({
      message: opened?.message,
      cause: opened?.cause?.message,
      causeStillSaving: opened?.cause?.settled instanceof Promise,
    }).toEqual({
      message: 'squad start timed out',
      cause: 'work items still saving',
      causeStillSaving: true,
    });
    const afterOpen = {
      release: release.mock.calls.length,
      workItems: workItemsDispose.mock.calls.length,
    };
    squadSaved.resolve();
    await new Promise((resolve) => setTimeout(resolve, 50));
    const afterOne = release.mock.calls.length;
    workItemsSaved.resolve();
    await expect.poll(() => release.mock.calls.length).toBe(1);
    expect({ afterOpen, afterOne }).toEqual({
      afterOpen: { release: 0, workItems: 1 },
      afterOne: 0,
    });
  });
});

describe('CompanyOwnership and the Rust folder lock', () => {
  async function namespaceOf(workspace: string): Promise<string> {
    const dir = companyNamespaceDir(await resolveWorkspaceKey(workspace));
    await fs.promises.mkdir(dir, { recursive: true });
    return dir;
  }

  function writeLock(namespaceDir: string, pid: number): string {
    const file = path.join(namespaceDir, RUST_INSTANCE_LOCK_FILE);
    const lock = { pid, processStartTime: 1, instanceNonce: 'rust-nonce' };
    fs.writeFileSync(file, JSON.stringify(lock));
    return file;
  }

  function deadPid(): number {
    return spawnSync(process.execPath, ['-e', '']).pid ?? 0;
  }

  it('TC-SLICE-08: a live pid in rust-instance.lock makes acquire a follower', async () => {
    const workspace = await freshWorkspace();
    const namespaceDir = await namespaceOf(workspace);
    writeLock(namespaceDir, process.pid);
    const ownership = new CompanyOwnership({ rustHost: null });
    expect({
      role: await ownership.acquire(workspace),
      descriptor: fs.existsSync(path.join(namespaceDir, COMPANY_OWNER_DESCRIPTOR_FILE)),
    }).toEqual({ role: 'follower', descriptor: false });
  });

  it('TC-SLICE-08: a lock that appears after its own create still makes it a follower', async () => {
    const workspace = await freshWorkspace();
    const namespaceDir = await namespaceOf(workspace);
    const ownership = new CompanyOwnership({ rustHost: null });
    const inner = ownership as unknown as { createDescriptor(file: string): Promise<boolean> };
    const create = inner.createDescriptor.bind(ownership);
    inner.createDescriptor = async (file) => {
      const created = await create(file);
      writeLock(namespaceDir, process.pid);
      return created;
    };
    expect({
      role: await ownership.acquire(workspace),
      descriptor: fs.existsSync(path.join(namespaceDir, COMPANY_OWNER_DESCRIPTOR_FILE)),
      isOwner: ownership.isOwner,
    }).toEqual({ role: 'follower', descriptor: false, isOwner: false });
  });

  it('TC-SLICE-08: a dead pid counts as no lock and acquire never deletes the file', async () => {
    const workspace = await freshWorkspace();
    const lock = writeLock(await namespaceOf(workspace), deadPid());
    const ownership = new CompanyOwnership({ rustHost: null });
    const role = await ownership.acquire(workspace);
    await ownership.release();
    expect({ role, lockKept: fs.existsSync(lock) }).toEqual({ role: 'owner', lockKept: true });
  });

  it('TC-SLICE-08: the connected host answers none, removes its stale file and the open goes on', async () => {
    const workspace = await freshWorkspace();
    const namespaceDir = await namespaceOf(workspace);
    const lock = writeLock(namespaceDir, process.pid);
    const asked: string[] = [];
    const ownership = new CompanyOwnership({
      rustHost: {
        pid: process.pid,
        folderState: (dir) => {
          asked.push(dir);
          fs.rmSync(lock, { force: true });
          return Promise.resolve('none');
        },
      },
    });
    const role = await ownership.acquire(workspace);
    await ownership.release();
    expect({ role, asked: asked.map((dir) => path.resolve(dir)) }).toEqual({
      role: 'owner',
      asked: [path.resolve(namespaceDir)],
    });
  });

  it('TC-SLICE-08: the connected host answers closing and the open fails with the still-saving message', async () => {
    const workspace = await freshWorkspace();
    writeLock(await namespaceOf(workspace), process.pid);
    const ownership = new CompanyOwnership({
      rustHost: { pid: process.pid, folderState: () => Promise.resolve('closing') },
    });
    await expect(ownership.acquire(workspace)).rejects.toMatchObject({
      code: 'work_items_closing',
    });
  });

  it('TC-SLICE-08: takeRustRpcEnv reads the host pid and removes it with the other RPC variables', () => {
    const env: NodeJS.ProcessEnv = {
      PIXEL_AGENTS_RPC: 'endpoint',
      PIXEL_AGENTS_RPC_SECRET: 'secret',
      PIXEL_AGENTS_RPC_HOST_PID: '4242',
    };
    const rust = takeRustRpcEnv(env);
    expect({ hostPid: rust?.hostPid, leftover: Object.keys(env) }).toEqual({
      hostPid: 4242,
      leftover: [],
    });
  });

  it('TC-SLICE-08: by default the host named by PIXEL_AGENTS_RPC_HOST_PID is asked, not the parent pid', async () => {
    const workspace = await freshWorkspace();
    const lock = writeLock(await namespaceOf(workspace), process.pid);
    const asked: string[] = [];
    const client = {
      call: (method: string) => {
        asked.push(method);
        fs.rmSync(lock, { force: true });
        return Promise.resolve('none');
      },
    } as unknown as RustRpcClientType;
    slices.setRustSlices({ ...envListing(), hostPid: process.pid }, client);
    const ownership = new CompanyOwnership();
    const role = await ownership.acquire(workspace);
    await ownership.release();
    expect({ role, asked }).toEqual({ role: 'owner', asked: ['slices.folderState'] });
  });

  it('TC-SLICE-08: the connected host answers live and acquire is a follower', async () => {
    const workspace = await freshWorkspace();
    writeLock(await namespaceOf(workspace), process.pid);
    const ownership = new CompanyOwnership({
      rustHost: { pid: process.pid, folderState: () => Promise.resolve('live') },
    });
    expect(await ownership.acquire(workspace)).toBe('follower');
  });
});

describe('forgetting a folder whose host is still saving', () => {
  it('TC-SLICE-09: forgetFolder reports the folder removed and still saving, not the raw step error', async () => {
    const workspace = await freshWorkspace();
    const saved = deferred();
    let recents: string[] = [];
    const registry = new CompanyWorkspaceRegistry({
      broadcast: () => undefined,
      openHost: (options) =>
        Promise.resolve({
          workspacePath: options.workspacePath,
          workspaceKey: options.workspacePath.toLowerCase(),
          role: 'owner',
          isOwner: true,
          services: {
            coordinator: {
              snapshot: () => ({ sessions: [], questions: [], contracts: [] }),
              holdsId: () => false,
            },
          } as unknown as CompanyCommandServices,
          dispose: () => Promise.reject(stillSaving('raw step error', saved.promise)),
        }),
      hostDefaults: {},
      recents: {
        read: () => [...recents],
        remember: (entry) => {
          recents = [entry, ...recents.filter((other) => other !== entry)];
        },
        forget: (entry) => {
          recents = recents.filter((other) => other !== entry);
          return true;
        },
      },
      names: { read: () => ({}), set: () => true },
      folderExists: () => true,
    });
    await registry.open(workspace);
    const outcome = await registry.forget(workspace).then(
      () => 'resolved',
      (error: unknown) => (error as Error).message,
    );
    saved.resolve();
    expect({
      stillSaving: outcome.includes('vẫn đang được lưu'),
      raw: outcome.includes('raw step error'),
      listed: registry.entries().some((entry) => entry.path === workspace),
    }).toEqual({ stillSaving: true, raw: false, listed: false });
  });
});
