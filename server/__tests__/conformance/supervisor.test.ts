/**
 * Conformance suite of the process supervisor (slice 1, task 3.1(b), design §12b.4.1): one set of
 * cases run against Node's `ProcessSupervisor` and against the stub + Rust (`rustSupervisor` on the
 * `pa-services` serve example). The runs are real processes this suite spawns (a node child that
 * keeps a node grandchild), so lineage checks and tree kills run against the OS; nothing else on
 * the machine is touched.
 */
import { type ChildProcess, spawn } from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';

import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';

import type { CompanySupervisorPort } from '../../src/company/companyRuntime.js';
import { ProcessSupervisor, type SupervisedRunPorts } from '../../src/company/processSupervisor.js';
import { RustRpcClient, RustRpcError } from '../../src/rust/rpcClient.js';
import { setRustSlices } from '../../src/rust/slices.js';
import { rustSupervisor } from '../../src/rust/supervisor.js';
import { hasRust, type RustServe, startServe, stopServe } from './rustServe.js';

const tempHome = fs.mkdtempSync(path.join(os.tmpdir(), 'pa-conformance-supervisor-'));
vi.mock('os', async () => {
  const actual = await vi.importActual<typeof import('os')>('os');
  return { ...actual, homedir: () => tempHome };
});

/** How many Node `ProcessSupervisor`s were built; the swap test needs none. */
const built = vi.hoisted(() => ({ count: 0 }));
vi.mock('../../src/company/processSupervisor.js', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../src/company/processSupervisor.js')>();
  class CountedSupervisor extends actual.ProcessSupervisor {
    constructor(...args: ConstructorParameters<typeof actual.ProcessSupervisor>) {
      super(...args);
      built.count += 1;
    }
  }
  return { ...actual, ProcessSupervisor: CountedSupervisor };
});

const IMAGE = path.basename(process.execPath);
const TEST_MS = 60_000;
/** A node child that starts a node grandchild and prints its pid. */
const TREE_SCRIPT =
  "const c=require('child_process').spawn(process.execPath,['-e','setInterval(()=>{},1000)'],{stdio:'ignore'});" +
  'console.log(c.pid);setInterval(()=>{},1000)';

const spawned: number[] = [];
/** The generation the suite's Node client announces, as the host's Node child does. */
const GENERATION = 1;
const CONNECT_ATTEMPTS = 50;

/**
 * The serve example with its client connected again under a generation: the supervisor slice
 * builds instances only for a peer that announced one (as every Node child the host starts does).
 */
async function startSupervisorServe(): Promise<RustServe> {
  const serve = await startServe(process.env, 'supervisor');
  serve.client.close();
  for (let attempt = 1; ; attempt += 1) {
    try {
      const client = await RustRpcClient.connect({
        endpoint: serve.endpoint,
        secret: serve.secret,
        generation: GENERATION,
      });
      return { ...serve, client };
    } catch (error) {
      // The server may not have seen the first connection close yet.
      if (!(error instanceof RustRpcError) || error.code !== 'busy' || attempt >= CONNECT_ATTEMPTS)
        throw error;
      await new Promise((resolve) => setTimeout(resolve, 100));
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

interface Tree {
  pid: number;
  grandchild: number;
}

/** Starts a tree and waits for its grandchild's pid. */
function spawnTree(): Promise<Tree> {
  const child: ChildProcess = spawn(process.execPath, ['-e', TREE_SCRIPT], {
    stdio: ['ignore', 'pipe', 'ignore'],
    // A run is a PTY session, which leads its own process group on POSIX; the supervisor signals
    // that group, never a group it was not proven to lead (processSupervisor.ts signalTree).
    detached: process.platform !== 'win32',
  });
  return new Promise((resolve, reject) => {
    child.stdout?.once('data', (chunk: Buffer) => {
      const tree = { pid: child.pid ?? 0, grandchild: Number(chunk.toString().trim()) };
      spawned.push(tree.pid, tree.grandchild);
      resolve(tree);
    });
    child.once('error', reject);
  });
}

function alive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

/** Ports that record what reached Node; `quiet` answers isQuiescent. */
function recordingPorts(quiet = true): { ports: SupervisedRunPorts; calls: string[] } {
  const calls: string[] = [];
  return {
    calls,
    ports: {
      shutdownBridge: async () => void calls.push('shutdownBridge'),
      abort: async () => void calls.push('abort'),
      closePty: async () => void calls.push('closePty'),
      isQuiescent: async () => {
        calls.push('isQuiescent');
        return quiet;
      },
    },
  };
}

interface SupervisorImplementation {
  name: string;
  start(): Promise<() => CompanySupervisorPort>;
  stop(): Promise<void>;
}

function nodeImplementation(): SupervisorImplementation {
  return {
    name: 'Node (company/processSupervisor.ts)',
    start: async () => () => new ProcessSupervisor(),
    stop: async () => undefined,
  };
}

let rust: RustServe | undefined;
const hostOutput: string[] = [];

function rustImplementation(): SupervisorImplementation {
  return {
    name: 'stub + Rust (pa-services supervisor)',
    start: async () => {
      rust = await startSupervisorServe();
      rust.child.stdout?.on('data', (chunk: Buffer) => hostOutput.push(chunk.toString()));
      if (rustSupervisor === undefined) throw new Error('rustSupervisor is still a placeholder');
      return rustSupervisor(rust.client);
    },
    stop: async () => {
      await stopServe(rust);
    },
  };
}

let runIds = 0;
const nextRun = () => `run-${(runIds += 1)}`;

function supervisorConformance(implementation: SupervisorImplementation): void {
  describe(`supervisor conformance: ${implementation.name}`, () => {
    let create: () => CompanySupervisorPort;

    beforeAll(async () => {
      create = await implementation.start();
    }, 600_000);

    afterAll(async () => {
      await implementation.stop();
    });

    it(
      'TC-CONF-SUP-01 registerRun answers the starting record, getRun reads it, a second one is refused',
      async () => {
        const supervisor = create();
        const tree = await spawnTree();
        const runId = nextRun();
        const record = supervisor.registerRun({
          runId,
          sessionId: 's1',
          runEpoch: 1,
          pid: tree.pid,
          imageName: process.execPath,
        });
        expect(record).toMatchObject({
          runId,
          sessionId: 's1',
          runEpoch: 1,
          state: 'starting',
          pid: tree.pid,
          imageName: IMAGE,
          blockedReason: null,
          interrupted: false,
          interruptionReason: null,
        });
        expect(supervisor.getRun(runId)).toEqual(record);
        expect(() =>
          supervisor.registerRun({
            runId,
            sessionId: 's1',
            runEpoch: 1,
            pid: tree.pid,
            imageName: IMAGE,
          }),
        ).toThrowError(expect.objectContaining({ code: 'company_run_already_registered' }));
        await supervisor.dispose();
      },
      TEST_MS,
    );

    it(
      'TC-CONF-SUP-02 pause reaches abort and isQuiescent in Node and kills nothing',
      async () => {
        const supervisor = create();
        const tree = await spawnTree();
        const runId = nextRun();
        const { ports, calls } = recordingPorts();
        supervisor.registerRun({
          runId,
          sessionId: 's1',
          runEpoch: 1,
          pid: tree.pid,
          imageName: IMAGE,
          ports,
        });
        const paused = await supervisor.pause(runId, 1);
        expect({
          state: paused.state,
          calls,
          alive: alive(tree.pid),
          read: supervisor.getRun(runId)?.state,
        }).toEqual({
          state: 'paused',
          calls: ['abort', 'isQuiescent'],
          alive: true,
          read: 'paused',
        });
        await supervisor.dispose();
      },
      TEST_MS,
    );

    it(
      'TC-CONF-SUP-03 kill ends the owned tree, closes the PTY in Node and bumps the epoch',
      async () => {
        const supervisor = create();
        const tree = await spawnTree();
        const runId = nextRun();
        const { ports, calls } = recordingPorts();
        supervisor.registerRun({
          runId,
          sessionId: 's1',
          runEpoch: 1,
          pid: tree.pid,
          imageName: IMAGE,
          ports,
        });
        const killed = await supervisor.kill(runId, 1);
        await expect
          .poll(() => [alive(tree.pid), alive(tree.grandchild)], { timeout: 15_000 })
          .toEqual([false, false]);
        expect({
          state: killed.state,
          epoch: killed.runEpoch,
          pid: killed.pid,
          reason: killed.interruptionReason,
          calls,
          read: supervisor.getRun(runId)?.state,
        }).toEqual({
          state: 'stopped',
          epoch: 2,
          pid: null,
          reason: 'killed',
          calls: ['closePty'],
          read: 'stopped',
        });
        expect(await supervisor.verifyRunOwnership(runId, 2)).toBe('unproven');
        await supervisor.dispose();
      },
      TEST_MS,
    );

    it(
      'TC-CONF-SUP-04 verifyRunOwnership calls a recycled pid (other start time) a conflict',
      async () => {
        const supervisor = create();
        const tree = await spawnTree();
        const runId = nextRun();
        supervisor.registerRun({
          runId,
          sessionId: 's1',
          runEpoch: 1,
          pid: tree.pid,
          imageName: IMAGE,
          startTime: Date.now() - 3_600_000,
        });
        expect(await supervisor.verifyRunOwnership(runId, 1)).toBe('conflict');
        await expect(supervisor.kill(runId, 1)).rejects.toMatchObject({
          code: 'ownership_conflict',
        });
        expect({ alive: alive(tree.pid), state: supervisor.getRun(runId)?.state }).toEqual({
          alive: true,
          state: 'blocked',
        });
        await expect(supervisor.verifyRunOwnership(runId, 7)).rejects.toMatchObject({
          code: 'stale_run_epoch',
        });
        await supervisor.dispose();
      },
      TEST_MS,
    );

    it(
      'TC-CONF-SUP-05 notifyExit releases the run: stopped record, getRun undefined, later calls refused',
      async () => {
        const supervisor = create();
        const tree = await spawnTree();
        const runId = nextRun();
        supervisor.registerRun({
          runId,
          sessionId: 's1',
          runEpoch: 1,
          pid: tree.pid,
          imageName: IMAGE,
        });
        const exited = supervisor.notifyExit(runId, { exitCode: 3 });
        expect(exited).toMatchObject({
          state: 'stopped',
          pid: null,
          interrupted: true,
          interruptionReason: 'exit 3',
        });
        expect(supervisor.getRun(runId)).toBeUndefined();
        expect(supervisor.notifyExit(runId)).toBeUndefined();
        await expect(supervisor.pause(runId, 1)).rejects.toMatchObject({
          code: 'company_run_not_found',
        });
        expect(alive(tree.pid)).toBe(true);
        await supervisor.dispose();
      },
      TEST_MS,
    );

    it(
      'TC-CONF-SUP-ORDER-01 notifyExit sent while pause waits for quiescence ends the pause at once',
      async () => {
        const supervisor = create();
        const tree = await spawnTree();
        const runId = nextRun();
        const { ports } = recordingPorts(false);
        supervisor.registerRun({
          runId,
          sessionId: 's1',
          runEpoch: 1,
          pid: tree.pid,
          imageName: IMAGE,
          ports,
        });
        const started = Date.now();
        const pausing = supervisor.pause(runId, 1);
        supervisor.notifyExit(runId, { exitCode: 1 });
        const paused = await pausing;
        expect({
          state: paused.state,
          code: paused.blockedReason?.code,
          fast: Date.now() - started < 10_000,
        }).toEqual({
          state: 'blocked',
          code: 'quiesce_timeout',
          fast: true,
        });
        await supervisor.dispose();
      },
      TEST_MS,
    );

    it(
      'TC-CONF-SUP-06 dispose shuts the bridge, closes the PTY in Node and ends the owned tree',
      async () => {
        const supervisor = create();
        const tree = await spawnTree();
        const runId = nextRun();
        const { ports, calls } = recordingPorts();
        supervisor.registerRun({
          runId,
          sessionId: 's1',
          runEpoch: 1,
          pid: tree.pid,
          imageName: IMAGE,
          ports,
        });
        const report = await supervisor.dispose();
        await expect.poll(() => alive(tree.pid), { timeout: 15_000 }).toBe(false);
        expect({ report, calls, read: supervisor.getRun(runId) }).toEqual({
          report: {
            role: 'owner',
            runsInspected: 1,
            terminated: [runId],
            blocked: [],
            skipped: [],
            handlesReleased: expect.any(Number),
          },
          calls: ['shutdownBridge', 'closePty'],
          read: undefined,
        });
        expect(await supervisor.dispose()).toEqual(report);
      },
      TEST_MS,
    );

    it(
      "TC-CONF-SUP-TWO-01 disposing one supervisor leaves the other supervisor's runs alive",
      async () => {
        const first = create();
        const second = create();
        const [a, b] = await Promise.all([spawnTree(), spawnTree()]);
        const [runA, runB] = [nextRun(), nextRun()];
        first.registerRun({
          runId: runA,
          sessionId: 's1',
          runEpoch: 1,
          pid: a.pid,
          imageName: IMAGE,
        });
        second.registerRun({
          runId: runB,
          sessionId: 's2',
          runEpoch: 1,
          pid: b.pid,
          imageName: IMAGE,
        });
        await first.dispose();
        await expect.poll(() => alive(a.pid), { timeout: 15_000 }).toBe(false);
        expect({
          b: alive(b.pid),
          run: second.getRun(runB)?.state,
          verdict: await second.verifyRunOwnership(runB, 1),
        }).toEqual({
          b: true,
          run: 'starting',
          verdict: 'owned',
        });
        await second.dispose();
        await expect.poll(() => alive(b.pid), { timeout: 15_000 }).toBe(false);
      },
      TEST_MS,
    );
  });
}

afterAll(() => {
  for (const pid of spawned) {
    try {
      process.kill(pid, 'SIGKILL');
    } catch {
      // Already gone.
    }
  }
  fs.rmSync(tempHome, { recursive: true, force: true });
});

supervisorConformance(nodeImplementation());

describe.skipIf(!hasRust)('stub + Rust only', () => {
  supervisorConformance(rustImplementation());

  it('TC-CONF-SUP-MARKER-01 the Rust process printed the attached line', () => {
    expect(hostOutput.join('')).toContain('pa-services: supervisor attached');
  });

  it(
    "TC-CONF-SUP-SWAP-01 with supervisor listed a company runtime never builds Node's ProcessSupervisor",
    async () => {
      const serve = await startSupervisorServe();
      try {
        setRustSlices(
          { endpoint: 'unused', secret: 'unused', services: new Set(['supervisor']) },
          serve.client,
        );
        const { createCompanyRuntime } = await import('../../src/company/companyRuntime.js');
        const { UsageLedger } = await import('../../src/company/usageService.js');
        const workspace = fs.mkdtempSync(path.join(tempHome, 'ws-'));
        built.count = 0;
        const runtime = await createCompanyRuntime({
          store: { namespaceDir: workspace, workspacePath: workspace } as never,
          usageLedger: new UsageLedger(),
          getCoordinator: () => ({}) as never,
          onMessage: () => undefined,
          deps: {
            resolveLaunch: () => ({ helperPath: 'unused' }) as never,
            startPtyClient: async () =>
              ({
                onEvent: () => () => undefined,
                dispose: async () => undefined,
                kill: async () => undefined,
              }) as never,
            setInterval: (() => 0) as never,
            clearInterval: () => undefined,
          },
        });
        await runtime.dispose();
        expect(built.count).toBe(0);
      } finally {
        setRustSlices(null, null);
        await stopServe(serve);
      }
    },
    TEST_MS,
  );

  it(
    'TC-CONF-SUP-NOTIFY-01 void calls never reject once the pipe dropped',
    async () => {
      const serve = await startSupervisorServe();
      const create = rustSupervisor?.(serve.client);
      const supervisor = create?.();
      serve.client.close();
      const unhandled: unknown[] = [];
      const onUnhandled = (reason: unknown) => unhandled.push(reason);
      process.on('unhandledRejection', onUnhandled);
      try {
        const record = supervisor?.registerRun({
          runId: 'late',
          sessionId: 's1',
          runEpoch: 1,
          pid: process.pid,
          imageName: IMAGE,
        });
        const exited = supervisor?.notifyExit('late', { exitCode: 0, expected: true });
        await new Promise((resolve) => setTimeout(resolve, 200));
        expect({
          record: record?.state,
          exited: exited?.state,
          interrupted: exited?.interrupted,
          unhandled,
        }).toEqual({
          record: 'starting',
          exited: 'stopped',
          interrupted: false,
          unhandled: [],
        });
      } finally {
        process.off('unhandledRejection', onUnhandled);
        await stopServe(serve);
      }
    },
    TEST_MS,
  );

  it(
    'TC-CONF-SUP-RESYNC-01 a run registered while the pipe was down is registered after the reconnect, and kill ends its tree',
    async () => {
      const serve = await startSupervisorServe();
      try {
        const supervisor = rustSupervisor!(serve.client)();
        const tree = await spawnTree();
        const runId = nextRun();
        const { ports, calls } = recordingPorts();
        const resynced = dropPipe(serve.client);
        supervisor.registerRun({
          runId,
          sessionId: 's1',
          runEpoch: 1,
          pid: tree.pid,
          imageName: IMAGE,
          ports,
        });
        await resynced;
        const killed = await supervisor.kill(runId, 1);
        await expect
          .poll(() => [alive(tree.pid), alive(tree.grandchild)], { timeout: 15_000 })
          .toEqual([false, false]);
        expect({ state: killed.state, calls }).toEqual({ state: 'stopped', calls: ['closePty'] });
      } finally {
        await stopServe(serve);
      }
    },
    TEST_MS,
  );

  it(
    'TC-CONF-SUP-RESYNC-02 a dispose sent while the pipe was down is sent again after the reconnect and ends the tree',
    async () => {
      const serve = await startSupervisorServe();
      try {
        const supervisor = rustSupervisor!(serve.client)();
        const tree = await spawnTree();
        const runId = nextRun();
        supervisor.registerRun({
          runId,
          sessionId: 's1',
          runEpoch: 1,
          pid: tree.pid,
          imageName: IMAGE,
        });
        expect(await supervisor.verifyRunOwnership(runId, 1)).toBe('owned');
        const resynced = dropPipe(serve.client);
        const disposing = supervisor.dispose();
        await resynced;
        const report = await disposing;
        await expect.poll(() => alive(tree.pid), { timeout: 15_000 }).toBe(false);
        expect({ terminated: report.terminated, blocked: report.blocked }).toEqual({
          terminated: [runId],
          blocked: [],
        });
      } finally {
        await stopServe(serve);
      }
    },
    TEST_MS,
  );

  it(
    'TC-CONF-SUP-DISPOSE-02 a dispose that cannot reach Rust reports its runs blocked and never rejects',
    async () => {
      const serve = await startSupervisorServe();
      try {
        const supervisor = rustSupervisor!(serve.client)();
        const runId = nextRun();
        supervisor.registerRun({
          runId,
          sessionId: 's1',
          runEpoch: 1,
          pid: process.pid,
          imageName: IMAGE,
        });
        serve.client.close();
        const report = await supervisor.dispose();
        expect(report).toMatchObject({
          terminated: [],
          blocked: [{ runId, code: 'supervisor_unreachable' }],
        });
      } finally {
        await stopServe(serve);
      }
    },
    TEST_MS,
  );
});

describe('supervisor stub over a fake client', () => {
  interface FakeCall {
    method: string;
    params: Record<string, unknown>;
  }

  function fakeClient(answer: (method: string) => Promise<unknown>) {
    const calls: FakeCall[] = [];
    const resyncs: (() => void)[] = [];
    const client = {
      connected: true,
      call: (method: string, params: Record<string, unknown>) => {
        calls.push({ method, params });
        return answer(method);
      },
      handle: () => () => undefined,
      onResync: (listener: () => void) => {
        resyncs.push(listener);
        return () => undefined;
      },
    } as unknown as RustRpcClient;
    return { client, calls, resync: () => resyncs.forEach((listener) => listener()) };
  }

  const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
  const input = (runId: string, pid: number) => ({
    runId,
    sessionId: 's1',
    runEpoch: 1,
    pid,
    imageName: IMAGE,
  });

  it('TC-CONF-SUP-RESYNC-03 a registration sent again carries the start time Rust recorded', async () => {
    const fake = fakeClient(async (method) =>
      method === 'supervisor.registerRun' ? { startTime: 4242 } : null,
    );
    const supervisor = rustSupervisor!(fake.client)();
    supervisor.registerRun(input('r1', 77));
    await settle();
    fake.resync();
    expect(
      fake.calls
        .filter((call) => call.method === 'supervisor.registerRun')
        .map((call) => call.params.startTime),
    ).toEqual([null, 4242]);
  });

  it('TC-CONF-SUP-RESYNC-04 a notifyExit the pipe lost is sent again, before the registrations', async () => {
    let down = true;
    const fake = fakeClient(async () => {
      if (down) throw new RustRpcError('disconnected', 'rust rpc is not connected');
      return null;
    });
    const errors = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    try {
      const supervisor = rustSupervisor!(fake.client)();
      supervisor.registerRun(input('gone', 1));
      supervisor.registerRun(input('live', 2));
      supervisor.notifyExit('gone', { exitCode: 0 });
      await settle();
      down = false;
      fake.calls.length = 0;
      fake.resync();
      expect(fake.calls.map((call) => `${call.method} ${String(call.params.runId)}`)).toEqual([
        'supervisor.notifyExit gone',
        'supervisor.registerRun live',
      ]);
    } finally {
      errors.mockRestore();
    }
  });
});
