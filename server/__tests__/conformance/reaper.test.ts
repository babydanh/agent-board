/**
 * Conformance suite of the browser reaper (`BrowserReaper`, design §5.7, §5.8.1, §5.8.3; task
 * 2.8b): one set of cases run against every implementation of what `cli.ts` builds. Each runs
 * its real boundaries against the contract's fakes: the fake omp (`ps --all`, `ps info`,
 * `ps stop`), a fake DevTools endpoint on loopback and the fake process-memory probe
 * (powershell, ps) on a PATH that holds nothing else, so no real browser or process is touched.
 */
import * as fs from 'node:fs';
import * as http from 'node:http';
import type { AddressInfo } from 'node:net';
import * as os from 'node:os';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';

import { type Fakes, installFakes } from '../../../contract/src/fakes.js';
import type { BrowserReaperStatusMessage } from '../../../core/src/messages.js';
import { cliBrowserReaper } from '../../src/cli.js';
import { type BrowserReaper, createBrowserReaper } from '../../src/company/browserReaper.js';
import { createBrowserReaperHostDeps } from '../../src/company/browserReaperProbes.js';
import type { OmpRunnerCommand } from '../../src/company/ompRunner.js';
import { RustRpcClient } from '../../src/rust/rpcClient.js';
import { REAPER_SERVICE, rustBrowserReaper, type RustRpcEnv } from '../../src/rust/services.js';
import { hasRust, type RustServe, startServe, stopServe } from './rustServe.js';

// Passes through to Node's reaper; the swap test checks it is never built.
vi.mock('../../src/company/browserReaper.js', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../src/company/browserReaper.js')>();
  return { ...actual, createBrowserReaper: vi.fn(actual.createBrowserReaper) };
});

const CONTRACT_FAKES = fileURLToPath(new URL('../../../contract/fakes/bin', import.meta.url));
const FAKE_OMP = path.join(CONTRACT_FAKES, 'omp.cjs');
const FAKE_PID = 4_000_004;
const RSS_BYTES = 50 * 1024 * 1024;
const UPTIME_MS = 60_000;
const ISO = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z$/;

function pathKey(env: NodeJS.ProcessEnv): string {
  return Object.keys(env).find((key) => key.toUpperCase() === 'PATH') ?? 'PATH';
}

/** The fake world one implementation runs against. */
interface ReaperWorld {
  root: string;
  workspace: string;
  fakes: Fakes;
  /** Pages the fake DevTools endpoint lists. */
  pages: number;
  devtools: http.Server;
  /** The environment the implementation's programs run with: fakes only on PATH. */
  env: Record<string, string>;
  /** The listed daemon, as `omp ps` and `omp ps info` describe it. */
  daemon(host?: string): Record<string, unknown>;
  /** Lists the daemon (or nothing) in `omp ps --all` and answers `ps info` with it. */
  list(daemons: Record<string, unknown>[]): void;
  /** The fake omp's calls so far, joined. */
  ompCalls(): string[];
  close(): Promise<void>;
}

async function createWorld(): Promise<ReaperWorld> {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'pa-conformance-reaper-'));
  const workspace = path.join(root, 'workspace');
  fs.mkdirSync(workspace);
  const fakes = installFakes(root, ['powershell', 'ps']);
  const memory = { processes: [{ pid: FAKE_PID, ppid: 1, rssBytes: RSS_BYTES }] };
  fakes.configure('powershell', memory);
  fakes.configure('ps', memory);
  const startedAt = Date.now() - UPTIME_MS;
  const world: ReaperWorld = {
    root,
    workspace,
    fakes,
    pages: 0,
    devtools: http.createServer((_request, response) => {
      response.setHeader('content-type', 'application/json');
      response.end(JSON.stringify(Array.from({ length: world.pages }, () => ({ type: 'page' }))));
    }),
    env: {
      [pathKey(process.env)]: fakes.bin,
      CONTRACT_FAKES_DIR: CONTRACT_FAKES,
      CONTRACT_FAKES_NODE: process.execPath,
      CONTRACT_FAKES_STATE: fakes.state,
      // The Rust reaper runs the system powershell.exe unless pointed at an absolute fake.
      PIXEL_AGENTS_POWERSHELL_EXE: path.join(
        fakes.bin,
        process.platform === 'win32' ? 'powershell.exe' : 'powershell',
      ),
    },
    daemon: (host = '127.0.0.1') => ({
      name: 'omp.browser.headless',
      state: 'ready',
      persist: false,
      detached: false,
      id: 'fake-browser-1',
      pid: FAKE_PID,
      startedAt,
      readyMatch: `DevTools listening on ws://${host}:${(world.devtools.address() as AddressInfo).port}/devtools/browser/fake`,
    }),
    list: (daemons) =>
      fakes.configure('omp', {
        ps: daemons.length === 0 ? [] : [{ kind: 'project', projectDir: workspace, daemons }],
        psInfo: daemons[0] ?? {},
      }),
    ompCalls: () => fakes.calls('omp').map((call) => call.args.join(' ')),
    close: async () => {
      await new Promise((resolve) => world.devtools.close(resolve));
      fs.rmSync(root, { recursive: true, force: true });
    },
  };
  await new Promise<void>((resolve) => world.devtools.listen(0, '127.0.0.1', resolve));
  world.list([]);
  return world;
}

/** What `cli.ts` hands the reaper. */
interface ReaperOptions {
  enabled: boolean;
  resolveCommand: () => OmpRunnerCommand;
  publish: (message: BrowserReaperStatusMessage) => void;
  log: (message: string) => void;
  warn: (message: string) => void;
}

interface ReaperImplementation {
  name: string;
  start(world: ReaperWorld, options: ReaperOptions): Promise<BrowserReaper>;
  stop(): Promise<void>;
}

/** Node's reaper and real probes, with the fakes' environment laid over process.env. */
function nodeImplementation(): ReaperImplementation {
  let saved: NodeJS.ProcessEnv | undefined;
  return {
    name: 'Node (company/browserReaper.ts)',
    start: async (world, options) => {
      saved = { ...process.env };
      delete process.env[pathKey(process.env)];
      Object.assign(process.env, world.env);
      return createBrowserReaper({
        enabled: options.enabled,
        deps: createBrowserReaperHostDeps({
          resolveCommand: options.resolveCommand,
          cwd: world.workspace,
          publish: options.publish,
          log: options.log,
          warn: options.warn,
        }),
      });
    },
    stop: async () => {
      if (!saved) return;
      for (const key of Object.keys(process.env)) if (!(key in saved)) delete process.env[key];
      Object.assign(process.env, saved);
    },
  };
}

const FAKE_OMP_COMMAND: OmpRunnerCommand = { file: process.execPath, args: [FAKE_OMP] };
const STOP = (workspace: string) => `ps stop omp.browser.headless --dir ${workspace} --timeout 5`;
const INFO = (workspace: string) => `ps info omp.browser.headless --dir ${workspace} --json`;

/** The status with its clock-dependent fields checked and dropped, for comparing across runs. */
function steady(status: BrowserReaperStatusMessage | undefined): unknown {
  expect(status).toBeDefined();
  const message = status as BrowserReaperStatusMessage;
  return {
    ...message,
    browsers: message.browsers.map(({ uptimeMs, idleSince, ...rest }) => {
      expect(uptimeMs).toBeGreaterThanOrEqual(UPTIME_MS);
      expect(uptimeMs).toBeLessThan(UPTIME_MS + 120_000);
      if (idleSince !== null) expect(idleSince).toMatch(ISO);
      return { ...rest, idle: idleSince !== null };
    }),
  };
}

function reaperConformance(implementation: ReaperImplementation): void {
  describe(`reaper conformance: ${implementation.name}`, () => {
    let world: ReaperWorld;
    let reaper: BrowserReaper;
    const published: BrowserReaperStatusMessage[] = [];
    const logged: string[] = [];

    beforeAll(async () => {
      world = await createWorld();
      reaper = await implementation.start(world, {
        enabled: true,
        resolveCommand: () => FAKE_OMP_COMMAND,
        publish: (message) => published.push(message),
        log: (message) => logged.push(message),
        warn: () => undefined,
      });
    }, 600_000);

    afterAll(async () => {
      reaper?.stop();
      await implementation.stop();
      await world?.close();
    });

    it('TC-CONF-REAPER-01 start publishes the status without a check', async () => {
      reaper.start();
      await expect.poll(() => published.length).toBe(1);
      const initial = {
        type: 'browserReaperStatus',
        enabled: true,
        browsers: [],
        reapedCount: 0,
        freedMb: 0,
      };
      expect(published[0]).toEqual(initial);
      expect(reaper.snapshot()).toEqual(initial);
      expect(world.ompCalls()).toEqual([]);
    });

    it('TC-CONF-REAPER-02 a check lists a busy browser and keeps it', async () => {
      world.pages = 1;
      world.list([world.daemon()]);
      await reaper.check();
      const status = {
        type: 'browserReaperStatus',
        enabled: true,
        browsers: [{ projectDir: world.workspace, pages: 1, idle: false }],
        reapedCount: 0,
        freedMb: 0,
      };
      expect(steady(reaper.snapshot())).toEqual(status);
      expect(steady(published.at(-1))).toEqual(status);
      expect(world.ompCalls()).toEqual(['ps --all --json']);
    });

    it('TC-CONF-REAPER-03 an idle browser inside its grace period is kept', async () => {
      world.pages = 0;
      await reaper.check();
      const snapshot = reaper.snapshot();
      expect(steady(snapshot)).toMatchObject({
        browsers: [{ projectDir: world.workspace, pages: 0, idle: true }],
        reapedCount: 0,
      });
      expect(world.ompCalls()).toEqual(['ps --all --json', 'ps --all --json']);
    });

    it('TC-CONF-REAPER-04 snapshot recomputes uptimeMs on every read', async () => {
      const first = reaper.snapshot().browsers[0]?.uptimeMs ?? 0;
      await new Promise((resolve) => setTimeout(resolve, 60));
      const second = reaper.snapshot().browsers[0]?.uptimeMs ?? 0;
      expect(second - first).toBeGreaterThanOrEqual(50);
    });

    it('TC-CONF-REAPER-05 reapNow re-reads the idle browser, then stops it once', async () => {
      const before = world.ompCalls().length;
      await reaper.reapNow();
      expect(world.ompCalls().slice(before)).toEqual([
        'ps --all --json',
        INFO(world.workspace),
        STOP(world.workspace),
      ]);
      const probe = process.platform === 'win32' ? 'powershell' : 'ps';
      expect(world.fakes.calls(probe)).toHaveLength(1);
      expect(steady(reaper.snapshot())).toMatchObject({
        browsers: [{ pages: 0, idle: true }],
        reapedCount: 0,
        freedMb: 0,
      });
    });

    it('TC-CONF-REAPER-06 the next listing without the browser counts the reap', async () => {
      world.list([]);
      await reaper.check();
      const status = {
        type: 'browserReaperStatus',
        enabled: true,
        browsers: [],
        reapedCount: 1,
        freedMb: 50,
      };
      expect(reaper.snapshot()).toEqual(status);
      expect(published.at(-1)).toEqual(status);
      // The board log gets the stop line from either implementation.
      expect(logged).toEqual([
        `Stopped idle omp headless browser for ${world.workspace}: up 1 min, freed about 50 MB.`,
      ]);
    });

    it('TC-CONF-REAPER-07 a listing omp cannot give skips the check', async () => {
      world.fakes.configure('omp', { ps: 'not json' });
      const count = published.length;
      await reaper.check();
      expect(published).toHaveLength(count);
      expect(reaper.snapshot()).toMatchObject({ browsers: [], reapedCount: 1 });
    });

    it('TC-CONF-REAPER-08 a DevTools endpoint off loopback is never probed or stopped', async () => {
      world.list([world.daemon('192.0.2.1')]);
      const before = world.ompCalls().length;
      await reaper.reapNow();
      expect(world.ompCalls().slice(before)).toEqual(['ps --all --json']);
      expect(reaper.snapshot()).toMatchObject({ browsers: [], reapedCount: 1 });
    });
  });

  describe(`reaper conformance: ${implementation.name}, switched off`, () => {
    let world: ReaperWorld;
    let reaper: BrowserReaper;
    const published: BrowserReaperStatusMessage[] = [];

    beforeAll(async () => {
      world = await createWorld();
      world.list([world.daemon()]);
      reaper = await implementation.start(world, {
        enabled: false,
        resolveCommand: () => FAKE_OMP_COMMAND,
        publish: (message) => published.push(message),
        log: () => undefined,
        warn: () => undefined,
      });
    }, 600_000);

    afterAll(async () => {
      reaper?.stop();
      await implementation.stop();
      await world?.close();
    });

    it('TC-CONF-REAPER-09 off: start publishes enabled false and nothing is listed or stopped', async () => {
      reaper.start();
      await expect.poll(() => published.length).toBe(1);
      await reaper.check();
      await reaper.reapNow();
      const off = {
        type: 'browserReaperStatus',
        enabled: false,
        browsers: [],
        reapedCount: 0,
        freedMb: 0,
      };
      expect(published).toEqual([off]);
      expect(reaper.snapshot()).toEqual(off);
      expect(world.ompCalls()).toEqual([]);
    });
  });

  describe(`reaper conformance: ${implementation.name}, OMP command unavailable`, () => {
    let world: ReaperWorld;
    let reaper: BrowserReaper;
    const published: BrowserReaperStatusMessage[] = [];

    beforeAll(async () => {
      world = await createWorld();
      world.list([world.daemon()]);
      reaper = await implementation.start(world, {
        enabled: true,
        resolveCommand: () => {
          throw new Error('no bundled omp');
        },
        publish: (message) => published.push(message),
        log: () => undefined,
        warn: () => undefined,
      });
    }, 600_000);

    afterAll(async () => {
      reaper?.stop();
      await implementation.stop();
      await world?.close();
    });

    it('TC-CONF-REAPER-10 a command that cannot be resolved skips the check', async () => {
      reaper.start();
      await expect.poll(() => published.length).toBe(1);
      await reaper.reapNow();
      expect(published).toHaveLength(1);
      expect(reaper.snapshot()).toMatchObject({ browsers: [], reapedCount: 0 });
      expect(world.ompCalls()).toEqual([]);
    });
  });
}

/** The serve example with the fakes' environment, behind the stub `cli.ts` builds. */
function rustImplementation(): ReaperImplementation {
  let rust: RustServe | undefined;
  return {
    name: 'stub + Rust (pa-services reaper)',
    start: async (world, options) => {
      rust = await startServe(fakeOnlyEnv(world), REAPER_SERVICE);
      return rustBrowserReaper(rust.client, {
        ...options,
        cwd: world.workspace,
      });
    },
    stop: async () => {
      await stopServe(rust);
      rust = undefined;
    },
  };
}

/** process.env with the fakes' bin dir as the only PATH entry. */
function fakeOnlyEnv(world: ReaperWorld): NodeJS.ProcessEnv {
  const env = { ...process.env };
  delete env[pathKey(env)];
  return { ...env, ...world.env };
}

reaperConformance(nodeImplementation());
if (hasRust) reaperConformance(rustImplementation());

describe.runIf(hasRust)('swap: reaper listed', () => {
  let world: ReaperWorld;
  let rust: RustServe | undefined;
  const published: BrowserReaperStatusMessage[] = [];
  const options = () => ({
    enabled: true,
    resolveCommand: () => FAKE_OMP_COMMAND,
    cwd: world.workspace,
    publish: (message: BrowserReaperStatusMessage) => published.push(message),
    log: () => undefined,
    warn: () => undefined,
  });

  beforeAll(async () => {
    world = await createWorld();
    rust = await startServe(fakeOnlyEnv(world), REAPER_SERVICE);
  }, 600_000);

  afterAll(async () => {
    await stopServe(rust);
    await world?.close();
  });

  it('TC-CONF-REAPER-11 reaper listed: cli.ts serves it from Rust and never builds the Node reaper', async () => {
    vi.mocked(createBrowserReaper).mockClear();
    world.pages = 0;
    world.list([world.daemon()]);
    const reaper = cliBrowserReaper(
      listed([REAPER_SERVICE]),
      (rust as RustServe).client,
      options(),
    );
    reaper.start();
    await reaper.reapNow();
    expect(vi.mocked(createBrowserReaper)).not.toHaveBeenCalled();
    expect(world.ompCalls()).toEqual([
      'ps --all --json',
      INFO(world.workspace),
      STOP(world.workspace),
    ]);
    expect(steady(published.at(-1))).toMatchObject({ browsers: [{ pages: 0, idle: true }] });
    reaper.stop();
  });

  it('TC-CONF-REAPER-12 reaper not listed: cli.ts builds the Node reaper', () => {
    vi.mocked(createBrowserReaper).mockClear();
    cliBrowserReaper(listed(['usage']), (rust as RustServe).client, options()).stop();
    expect(vi.mocked(createBrowserReaper)).toHaveBeenCalledTimes(1);
  });

  it('TC-CONF-REAPER-13 stop detaches one Node only: the next connection starts and checks again', async () => {
    const serve = rust as RustServe;
    const first = rustBrowserReaper(serve.client, options());
    first.start();
    first.stop();
    serve.client.close();
    const client = await reconnect(serve);
    try {
      world.list([]);
      const before = world.ompCalls().length;
      const second = rustBrowserReaper(client, options());
      second.start();
      await second.check();
      expect(world.ompCalls().slice(before)).toEqual(['ps --all --json']);
      // The Rust reaper outlived the first connection: the stop it sent then is counted now.
      expect(second.snapshot()).toMatchObject({ browsers: [], reapedCount: 1, freedMb: 50 });
      second.stop();
    } finally {
      client.close();
    }
  });

  it('TC-CONF-REAPER-14 a check on a lost connection resolves and warns, as the Node reaper never rejects', async () => {
    // The swap suite's own client: closed by TC-13 already, closed here when run alone.
    const { client } = rust as RustServe;
    client.close();
    const warned: string[] = [];
    const reaper = rustBrowserReaper(client, {
      ...options(),
      warn: (message: string) => warned.push(message),
    });
    reaper.start();
    await expect(reaper.check()).resolves.toBeUndefined();
    await expect(reaper.reapNow()).resolves.toBeUndefined();
    expect(warned).toEqual([expect.stringContaining('Browser reaper check failed')]);
    reaper.stop();
  });

  it('TC-CONF-REAPER-15 the same client reconnecting sends start again, so the periodic check resumes', async () => {
    const serve = rust as RustServe;
    serve.client.close();
    const client = await reconnect(serve);
    const mine: BrowserReaperStatusMessage[] = [];
    try {
      const reaper = rustBrowserReaper(client, {
        ...options(),
        publish: (message: BrowserReaperStatusMessage) => mine.push(message),
      });
      reaper.start();
      await expect.poll(() => mine.length).toBe(1);
      // The pipe drops under the client; it reconnects by itself and resyncs.
      (client as unknown as { socket: { destroy(): void } }).socket.destroy();
      const answers = () =>
        client.call('reaper.$replica').then(
          () => true,
          () => false,
        );
      await expect.poll(answers, { timeout: 5_000 }).toBe(true);
      await expect.poll(() => mine.length, { timeout: 5_000 }).toBe(2);
      reaper.stop();
    } finally {
      client.close();
    }
  }, 20_000);
});

/** The host's RPC settings with `services` listed (the endpoint and secret are unused here). */
function listed(services: string[]): RustRpcEnv {
  return { endpoint: 'unused', secret: 'unused', services: new Set(services) };
}

/** A new connection to the serve example once it has let the closed one go. */
async function reconnect(serve: RustServe): Promise<RustRpcClient> {
  const deadline = Date.now() + 10_000;
  for (;;) {
    try {
      return await RustRpcClient.connect({ endpoint: serve.endpoint, secret: serve.secret });
    } catch (error) {
      if (Date.now() > deadline) throw error;
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
  }
}
