/**
 * Conformance suite of the legacy terminal (design §12b.4.5, task 3.5a): one set of cases run
 * against every implementation of `PtySessionManagerPort`: Node's `PtySessionManager` on node-pty,
 * and the `rustTerminal` stub over the `pa-services` serve example with `terminal` listed. Every
 * consumer attaches the way `/terminal` and the share route do (`onData`, then `snapshot()`, then
 * live), so the cases check what a browser would end up with. The stub-only cases cover the pipe:
 * input typed during a blink, the per-terminal input cap, the offset hand-off across a re-fetch and
 * the end of a Node generation.
 */
import { spawn } from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { pathToFileURL } from 'node:url';

import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';
import { WebSocket } from 'ws';

import { RustRpcClient, RustRpcError } from '../../src/rust/rpcClient.js';
import { rustSlice, setRustSlices } from '../../src/rust/slices.js';
import {
  type PtySessionManagerPort,
  type PtySessionPort,
  rustTerminal,
} from '../../src/rust/terminal.js';
import { PtySessionManager } from '../../src/terminal/ptySessionManager.js';
import {
  connectAgain,
  hasRust,
  type RustServe,
  spawnServe,
  startServe,
  stopServe,
} from './rustServe.js';

// Compile-time check: Node's classes satisfy the ports the stub implements.
const nodeManagerIsAPort: (manager: PtySessionManager) => PtySessionManagerPort = (m) => m;
void nodeManagerIsAPort;

const REPO_ROOT = path.resolve(__dirname, '..', '..', '..');
const RECORD = path.join(REPO_ROOT, 'contract', 'terminal', 'record.mjs');
const COMPARE = path.join(REPO_ROOT, 'contract', 'terminal', 'compare.mjs');
const GATE = { chars: 1, attrs: 0.99 };
const WAIT = { timeout: 15_000, interval: 25 };
const BLINK_MS = 1_000;

interface Model {
  readonly type: string;
}
interface Score {
  cells: number;
  charsOk: number;
  attrsOk: number;
  cursorOk: boolean;
}
interface Comparator {
  liveModel(bytes: Buffer, cols: number, rows: number): Promise<Model>;
  replayModel(bytes: Buffer, cols: number, rows: number): Promise<Model>;
  nodeSnapshot(bytes: Buffer, cols: number, rows: number): Promise<string>;
  scoreModels(ref: Model, cand: Model): Score;
}

/** What a socket attached to a session received, as `/terminal` frames it. */
type Frame =
  | { type: 'replay'; data: string; cols: number; rows: number }
  | { type: 'output'; data: string }
  | { type: 'exit'; exitCode: number };

/** Attaches the way `terminalRoutes.ts` does: output held until the snapshot went out first. */
function attach(session: PtySessionPort) {
  const frames: Frame[] = [];
  let replaySent = false;
  const pre: Frame[] = [];
  const forward = (frame: Frame) => (replaySent ? frames.push(frame) : pre.push(frame));
  const offData = session.onData((data) => forward({ type: 'output', data }));
  const offExit = session.onExit((exit) => forward({ type: 'exit', exitCode: exit.exitCode }));
  void session.snapshot().then((data) => {
    frames.push({ type: 'replay', data, cols: session.cols, rows: session.rows });
    replaySent = true;
    frames.push(...pre);
    pre.length = 0;
  });
  const offReplay = session.onReplay?.((snapshot) => forward({ type: 'replay', ...snapshot }));
  return {
    frames,
    /** The screen text a browser holds: the last replay and every output after it. */
    text(): string {
      const last = frames.map((frame) => frame.type).lastIndexOf('replay');
      return frames
        .slice(Math.max(0, last))
        .map((frame) => (frame.type === 'exit' ? '' : frame.data))
        .join('');
    },
    exit: () => frames.find((frame) => frame.type === 'exit'),
    detach() {
      offData();
      offExit();
      offReplay?.();
    },
  };
}

function strip(text: string, separator = ''): string {
  return text.replace(
    /\x1b\[[0-?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(\x07|\x1b\\)|\x1b[()][0-9A-Za-z]|\x1b[=>78]/g,
    separator,
  );
}

/** A Node program in a PTY: `node -e <code>`. */
function program(agentId: number, code: string, extra: string[] = []) {
  return {
    agentId,
    command: process.execPath,
    args: ['-e', code, ...extra],
    cwd: os.tmpdir(),
  };
}

const HELLO_EXIT_3 =
  "process.stdout.write('tc-conf-hello\\r\\n'); setTimeout(() => process.exit(3), 1500);";
const ECHO =
  "process.stdin.on('data', (d) => { for (const line of d.toString().split(/\\r|\\n/)) if (line) process.stdout.write('got:' + line + '\\r\\n'); }); setInterval(() => {}, 60000);";
const LONG = "process.stdout.write('tc-long\\r\\n'); setInterval(() => {}, 60000);";
/**
 * Prints 1..count, one per line every few ms, then 'tc-count-done'. Paced by the clock: a Windows
 * timer fires every ~15 ms at best, so each tick prints the lines due by then,
 * a few at most: a stalled process must not jump to the end in one burst.
 */
function counter(count: number, everyMs: number): string {
  return `let n = 0; const start = Date.now(); const t = setInterval(() => { const due = Math.min(${count}, n + 8, Math.floor((Date.now() - start) / ${everyMs})); while (n < due) { n++; process.stdout.write(n + '\\r\\n'); } if (n === ${count}) { clearInterval(t); process.stdout.write('tc-count-done\\r\\n'); setInterval(() => {}, 60000); } }, ${everyMs});`;
}

/** Numbers in the screen text, in order (an escape sequence, a cursor move say, separates two). */
function numbers(text: string): number[] {
  return strip(text, '\n')
    .split(/[^0-9]+/)
    .filter(Boolean)
    .map(Number);
}

function contiguous(values: number[], last: number): boolean {
  const tail = values.slice(values.lastIndexOf(1));
  return tail.length === last && tail.every((value, index) => value === index + 1);
}

const EXIT_ALT = Buffer.from('\x1b[?1049l');

/** The 2.1 rule (compare.mjs bestOf): the better of "vs Node" and "vs live" counts. */
function bestOf(vsNode: Score, vsLive: Score): Score {
  const ratio = (s: Score) => (s.cells === 0 ? 2 : (s.charsOk + s.attrsOk) / s.cells);
  const best = ratio(vsLive) >= ratio(vsNode) ? vsLive : vsNode;
  return { ...best, cursorOk: vsNode.cursorOk || vsLive.cursorOk };
}

/** Scores a replay as companyTerminalSnapshot.test.ts does (an alternate screen also after it ends). */
async function scoreSnapshot(
  compare: Comparator,
  stream: Buffer,
  snapshot: Buffer,
  cols: number,
  rows: number,
): Promise<Score[]> {
  const nodeSnap = Buffer.from(await compare.nodeSnapshot(stream, cols, rows), 'utf-8');
  const alt = (await compare.liveModel(stream, cols, rows)).type === 'alternate';
  const scores: Score[] = [];
  for (const phase of alt ? [Buffer.alloc(0), EXIT_ALT] : [Buffer.alloc(0)]) {
    const cand = await compare.replayModel(Buffer.concat([snapshot, phase]), cols, rows);
    const vsNode = compare.scoreModels(
      await compare.replayModel(Buffer.concat([nodeSnap, phase]), cols, rows),
      cand,
    );
    const vsLive = compare.scoreModels(
      await compare.liveModel(Buffer.concat([stream, phase]), cols, rows),
      cand,
    );
    scores.push(bestOf(vsNode, vsLive));
  }
  return scores;
}

interface TerminalImplementation {
  name: string;
  start(): Promise<PtySessionManagerPort>;
  stop(): Promise<void>;
}

let rust: RustServe | undefined;

/** Connects as Node generation `generation`; serve takes one connection, so its own goes first. */
async function connectAs(serve: RustServe, generation: number): Promise<RustRpcClient> {
  serve.client.close();
  return connectAgain(serve, generation);
}

const implementations: TerminalImplementation[] = [
  (() => {
    let manager: PtySessionManager | undefined;
    return {
      name: 'node',
      start: async () => (manager = new PtySessionManager()),
      stop: async () => manager?.disposeAll(),
    };
  })(),
];
if (hasRust) {
  let client: RustRpcClient | undefined;
  let manager: PtySessionManagerPort | undefined;
  implementations.push({
    name: 'stub + rust',
    async start() {
      rust ??= await startServe(process.env, 'terminal');
      client = await connectAs(rust, 1);
      if (rustTerminal === undefined) throw new Error('rustTerminal is not ported');
      manager = rustTerminal(client);
      return manager;
    },
    async stop() {
      await manager?.disposeAll();
      client?.close();
    },
  });
}

afterAll(async () => {
  await stopServe(rust);
});

for (const implementation of implementations) {
  describe(`terminal conformance: ${implementation.name}`, () => {
    let manager: PtySessionManagerPort;
    beforeAll(async () => {
      manager = await implementation.start();
    }, 600_000);
    afterAll(async () => {
      await implementation.stop();
    });

    it('TC-CONF-TERM-01 create, then output, then the exit with its code', async () => {
      const session = manager.create(program(101, HELLO_EXIT_3));
      const socket = attach(session);
      await vi.waitFor(() => expect(socket.exit()).toBeDefined(), WAIT);
      expect(socket.text()).toContain('tc-conf-hello');
      expect(socket.exit()).toEqual({ type: 'exit', exitCode: 3 });
      expect(session.exitStatus?.exitCode).toBe(3);
      expect(manager.has(101)).toBe(false);
    });

    it('TC-CONF-TERM-02 has, get and size answer right after create, before any reply', () => {
      const before = manager.size;
      const session = manager.create(program(102, LONG));
      expect(manager.has(102)).toBe(true);
      expect(manager.get(102)).toBe(session);
      expect(manager.size).toBe(before + 1);
      expect([session.agentId, session.cols, session.rows, session.hasExited]).toEqual([
        102,
        80,
        24,
        false,
      ]);
      manager.dispose(102);
      expect(manager.has(102)).toBe(false);
    });

    it('TC-CONF-TERM-03 typed input reaches the program, in order', async () => {
      const session = manager.create(program(103, ECHO));
      const socket = attach(session);
      session.write('alpha\r');
      session.write('bravo\r');
      await vi.waitFor(() => expect(strip(socket.text())).toContain('got:bravo'), WAIT);
      const text = strip(socket.text());
      expect(text.indexOf('got:alpha')).toBeGreaterThanOrEqual(0);
      expect(text.indexOf('got:alpha')).toBeLessThan(text.indexOf('got:bravo'));
      manager.dispose(103);
    });

    it('TC-CONF-TERM-04 resize changes the size at once and ignores a bad one', () => {
      const session = manager.create(program(104, LONG));
      session.resize(100, 30);
      session.resize(0, 30);
      session.resize(100.5, 30);
      expect([session.cols, session.rows]).toEqual([100, 30]);
      manager.dispose(104);
    });

    it('TC-CONF-TERM-05 dispose ends the terminal: gone from the manager at once, then its exit', async () => {
      const session = manager.create(program(105, LONG));
      const socket = attach(session);
      await vi.waitFor(() => expect(strip(socket.text())).toContain('tc-long'), WAIT);
      manager.dispose(105);
      expect(manager.has(105)).toBe(false);
      await vi.waitFor(() => expect(session.hasExited).toBe(true), WAIT);
    });

    it('TC-CONF-TERM-06 disposeAll kills every terminal and resolves once they exited', async () => {
      const sessions = [manager.create(program(106, LONG)), manager.create(program(107, LONG))];
      await new Promise((resolve) => setTimeout(resolve, 500));
      await manager.disposeAll();
      expect(sessions.map((session) => session.hasExited)).toEqual([true, true]);
      expect(manager.size).toBe(0);
    });

    it('TC-CONF-TERM-07 a program that cannot start: create throws or the terminal exits at once', async () => {
      let session: PtySessionPort | undefined;
      let threw = false;
      try {
        session = manager.create({
          agentId: 108,
          command: path.join(os.tmpdir(), 'pa-no-such-program-tc-conf'),
          args: [],
          cwd: os.tmpdir(),
        });
      } catch {
        threw = true;
      }
      if (!threw) await vi.waitFor(() => expect(session?.hasExited).toBe(true), WAIT);
      expect(manager.has(108)).toBe(false);
    });

    it('TC-CONF-TERM-HANDOFF-01 output keeps flowing while a socket attaches: no line doubled or lost', async () => {
      const session = manager.create(program(109, counter(400, 3)));
      await new Promise((resolve) => setTimeout(resolve, 200));
      const socket = attach(session);
      await vi.waitFor(() => expect(socket.text()).toContain('tc-count-done'), WAIT);
      expect(contiguous(numbers(socket.text()), 400)).toBe(true);
      manager.dispose(109);
    });
  });
}

describe.skipIf(!hasRust)('terminal stub + rust: the pipe, the cap and the generation', () => {
  let client: RustRpcClient;
  let manager: PtySessionManagerPort;
  const blink = async (during: () => void) => {
    const internals = client as unknown as {
      reconnectDelay: number;
      socket: { destroy(): void } | null;
    };
    const resynced = new Promise<void>((resolve) => {
      const off = client.onResync(() => {
        off();
        resolve();
      });
    });
    internals.reconnectDelay = BLINK_MS;
    internals.socket?.destroy();
    await vi.waitFor(() => expect(client.connected).toBe(false), WAIT);
    during();
    await resynced;
  };

  beforeAll(async () => {
    rust ??= await startServe(process.env, 'terminal');
    client = await connectAs(rust, 2);
    if (rustTerminal === undefined) throw new Error('rustTerminal is not ported');
    manager = rustTerminal(client);
  }, 600_000);
  afterAll(async () => {
    await manager?.disposeAll();
    client?.close();
  });

  it('TC-CONF-TERM-BLINK-01 input typed while the pipe is down arrives in order after the reconnect', async () => {
    const session = manager.create(program(201, ECHO));
    const socket = attach(session);
    await vi.waitFor(() => expect(session.pid).toBeGreaterThan(0), WAIT);
    await blink(() => {
      expect(() => session.write('alpha\r')).not.toThrow();
      session.resize(90, 20);
      session.write('bravo\r');
    });
    await vi.waitFor(() => expect(strip(socket.text())).toContain('got:bravo'), WAIT);
    const text = strip(socket.text());
    expect(text.indexOf('got:alpha')).toBeLessThan(text.indexOf('got:bravo'));
    manager.dispose(201);
  });

  it('TC-CONF-TERM-BLINK-02 past 64 KiB typed during a blink, the input is dropped with one warning', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    const session = manager.create(program(202, ECHO));
    const socket = attach(session);
    await vi.waitFor(() => expect(session.pid).toBeGreaterThan(0), WAIT);
    await blink(() => {
      for (let i = 0; i < 10; i++) session.write('x'.repeat(7 * 1024));
      session.write('charlie\r');
    });
    session.write('delta\r');
    await vi.waitFor(() => expect(strip(socket.text())).toContain('got:delta'), WAIT);
    expect(strip(socket.text())).not.toContain('got:charlie');
    const blinkWarnings = warn.mock.calls.filter((call) => String(call[0]).includes('64 KiB'));
    warn.mockRestore();
    expect(blinkWarnings).toHaveLength(1);
    manager.dispose(202);
  });

  it('TC-CONF-TERM-BLINK-03 write, resize and dispose while the pipe is down never reject; the dispose is sent after the reconnect', async () => {
    const rejections: unknown[] = [];
    const onRejection = (reason: unknown) => rejections.push(reason);
    process.on('unhandledRejection', onRejection);
    const session = manager.create(program(203, LONG));
    await vi.waitFor(() => expect(session.pid).toBeGreaterThan(0), WAIT);
    await blink(() => {
      session.write('lost?\r');
      session.resize(70, 20);
      manager.dispose(203);
    });
    await vi.waitFor(() => expect(session.hasExited).toBe(true), WAIT);
    process.off('unhandledRejection', onRejection);
    expect(rejections).toEqual([]);
  });

  it('TC-CONF-TERM-HANDOFF-01 output lost with the pipe: the re-fetched replay and only the bytes past it', async () => {
    const session = manager.create(program(204, counter(600, 4)));
    const socket = attach(session);
    await vi.waitFor(() => expect(numbers(socket.text()).length).toBeGreaterThan(100), WAIT);
    await blink(() => undefined);
    await vi.waitFor(() => expect(socket.text()).toContain('tc-count-done'), WAIT);
    const replays = socket.frames.filter((frame) => frame.type === 'replay');
    expect(replays.length).toBeGreaterThanOrEqual(2);
    expect(contiguous(numbers(socket.text()), 600)).toBe(true);
    manager.dispose(204);
  });

  it('TC-CONF-TERM-SNAP-01 the replay equals the Node snapshot of the same stream (2.1 comparator)', async () => {
    const compare = (await import(pathToFileURL(COMPARE).href)) as Comparator;
    const { SCENARIOS } = (await import(pathToFileURL(RECORD).href)) as {
      SCENARIOS: Record<string, { cols: number; rows: number }>;
    };
    const emit = [
      'const [name, file] = process.argv.slice(1);',
      "import(require('node:url').pathToFileURL(file).href).then(({ SCENARIOS }) => {",
      "  process.stdout.write(Buffer.from(SCENARIOS[name].build(), 'utf-8'));",
      "  process.stdout.write('\\x1b]0;tc-snap-done\\x07');",
      '  setInterval(() => {}, 60_000);',
      '});',
    ].join('\n');
    const total = { cells: 0, attrsOk: 0 };
    const misses: string[] = [];
    for (const [index, [name, { cols, rows }]] of Object.entries(SCENARIOS).entries()) {
      const session = manager.create({ ...program(210 + index, emit, [name, RECORD]), cols, rows });
      const socket = attach(session);
      await vi.waitFor(() => expect(socket.text()).toContain('tc-snap-done'), WAIT);
      // What the socket received is the live stream (its first replay came before any output).
      const stream = Buffer.from(socket.text(), 'utf-8');
      const snapshot = Buffer.from(await session.snapshot(), 'utf-8');
      manager.dispose(210 + index);
      for (const score of await scoreSnapshot(compare, stream, snapshot, cols, rows)) {
        total.cells += score.cells;
        total.attrsOk += score.attrsOk;
        if (score.charsOk !== score.cells || !score.cursorOk)
          misses.push(`${name}: ${JSON.stringify(score)}`);
      }
    }
    expect(misses).toEqual([]);
    expect(total.attrsOk / total.cells).toBeGreaterThanOrEqual(GATE.attrs);
  }, 120_000);

  it('TC-CONF-TERM-SWAP-01 with terminal listed the stub serves and no PtySessionManager is built', () => {
    const node = vi.fn(() => new PtySessionManager());
    setRustSlices({ services: new Set(['terminal']) } as never, client);
    const chosen = rustSlice('terminal', rustTerminal, node);
    setRustSlices(null, null);
    expect(node).not.toHaveBeenCalled();
    expect(chosen.moduleId()).toBe('pa-services');
  });
});

describe.skipIf(!hasRust)('terminal stub + rust: the end of a Node generation', () => {
  it('TC-CONF-TERM-GEN-01 the terminals of a Node generation that ended are killed, and it spawns nothing more', async () => {
    rust ??= await startServe(process.env, 'terminal');
    const old = await connectAs(rust, 9);
    const ended = (rustTerminal as NonNullable<typeof rustTerminal>)(old);
    const session = ended.create(program(220, LONG));
    await vi.waitFor(() => expect(session.pid).toBeGreaterThan(0), WAIT);
    const pid = session.pid;
    await old.call('serve.closeGeneration', [9]);
    await vi.waitFor(() => expect(() => process.kill(pid, 0)).toThrow(), WAIT);
    const late = ended.create(program(221, LONG));
    await vi.waitFor(() => expect(late.hasExited).toBe(true), WAIT);
    expect(late.pid).toBe(0);
    old.close();
  });
});

describe.skipIf(!hasRust)('terminal stub + rust: the input cap of one terminal', () => {
  let serve: RustServe | undefined;
  afterAll(async () => {
    await stopServe(serve);
  });

  it('TC-CONF-TERM-OVERFLOW-01 input past the per-terminal cap ends the terminal with terminal_input_overflow', async () => {
    serve = await startServe({ ...process.env, PA_SERVE_ORDERED_KEY_CAP: '8192' }, 'terminal');
    const client = await connectAs(serve, 3);
    const manager = (rustTerminal as NonNullable<typeof rustTerminal>)(client);
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    const session = manager.create(program(301, LONG));
    await vi.waitFor(() => expect(session.pid).toBeGreaterThan(0), WAIT);
    for (let i = 0; i < 400; i++) session.write('y'.repeat(4096));
    await vi.waitFor(() => expect(session.hasExited).toBe(true), WAIT);
    const overflow = warn.mock.calls.some((call) =>
      String(call[0]).includes('terminal_input_overflow'),
    );
    warn.mockRestore();
    expect(overflow).toBe(true);
    client.close();
  });
});

describe.skipIf(!hasRust)('terminal stub + rust: --no-terminal', () => {
  it('TC-CONF-TERM-NOFLAG-01 --no-terminal disables the terminal even with terminal listed', async () => {
    const cli = path.join(REPO_ROOT, 'dist', 'cli.js');
    const home = fs.mkdtempSync(path.join(os.tmpdir(), 'pa-term-noflag-'));
    // The board is the only client: one closed just before could still hold the connection.
    const serve = await spawnServe(process.env, 'terminal');
    const env: NodeJS.ProcessEnv = {};
    for (const [key, value] of Object.entries(process.env)) {
      if (!key.startsWith('PIXEL_AGENTS_')) env[key] = value;
    }
    // Dropped with the other PIXEL_AGENTS_* above: the board's git guard scans an empty folder.
    const guardRoots = path.join(home, 'git-guard-roots');
    fs.mkdirSync(guardRoots);
    Object.assign(env, {
      HOME: home,
      USERPROFILE: home,
      PIXEL_AGENTS_GIT_GUARD_ROOTS: guardRoots,
      PIXEL_AGENTS_RPC: serve.endpoint,
      PIXEL_AGENTS_RPC_SECRET: serve.secret,
      PIXEL_AGENTS_RPC_GENERATION: '1',
      PIXEL_AGENTS_RUST_SERVICES: 'terminal',
    });
    // Its own workspace: the default one is a real project on a developer's machine.
    const args = [cli, '--no-terminal', '--workspace', home];
    const board = spawn(process.execPath, args, { env, cwd: home });
    const exited = new Promise((resolve) => board.once('exit', resolve));
    let output = '';
    board.stdout.on('data', (chunk: Buffer) => (output += chunk.toString()));
    board.stderr.on('data', (chunk: Buffer) => (output += chunk.toString()));
    try {
      // What a browser with the token is told: the + Agent button stays off.
      const discovery = path.join(home, '.pixel-agents', 'server.json');
      await vi.waitFor(() => {
        expect(board.exitCode, output).toBeNull();
        expect(fs.existsSync(discovery), output).toBe(true);
      }, WAIT);
      const { port, token } = JSON.parse(fs.readFileSync(discovery, 'utf-8')) as {
        port: number;
        token: string;
      };
      const availability = await new Promise<Record<string, unknown>>((resolve, reject) => {
        const socket = new WebSocket(
          `ws://127.0.0.1:${port}/ws?token=${encodeURIComponent(token)}`,
        );
        socket.on('message', (data: Buffer) => {
          const message = JSON.parse(String(data)) as Record<string, unknown>;
          if (message.type !== 'terminalAvailability') return;
          socket.close();
          resolve(message);
        });
        socket.on('open', () => socket.send(JSON.stringify({ type: 'webviewReady' })));
        socket.on('error', reject);
      });
      expect(availability.available).toBe(false);
      expect(output).toContain('Terminal disabled (--no-terminal)');
    } finally {
      board.kill();
      await exited;
      await stopServe(serve);
      try {
        fs.rmSync(home, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
      } catch {
        // A just-killed process can keep a file locked on Windows; the OS temp cleanup takes it.
      }
    }
  }, 60_000);
});

describe.skipIf(!hasRust)('terminal stub + rust: a resync while a create waits in Rust', () => {
  let serve: RustServe | undefined;
  afterAll(async () => {
    await stopServe(serve);
  });

  it('TC-CONF-TERM-RESYNC-01 a create still queued in Rust when the resync lists the terminals is not ended; its pid arrives', async () => {
    // One in-flight permit, held by serve.hold: the create waits for it while the list is admitted.
    serve = await startServe({ ...process.env, PA_SERVE_IN_FLIGHT: '1' }, 'terminal');
    const client = await connectAs(serve, 5);
    const manager = (rustTerminal as NonNullable<typeof rustTerminal>)(client);
    const held = client.call('serve.hold', [1_500], null);
    const session = manager.create(program(401, LONG));
    const resynced = new Promise<void>((resolve) => {
      const off = client.onResync(() => {
        off();
        resolve();
      });
    });
    const resyncAnswered = client.call('serve.resync', [], null);
    await resynced;
    await held;
    await resyncAnswered;
    // Answered after the stub's list (one permit, first come first served): the list is in.
    await client.call('terminal.list', {}, null);
    await vi.waitFor(() => expect(session.pid).toBeGreaterThan(0), WAIT);
    expect(session.hasExited).toBe(false);
    expect(manager.has(401)).toBe(true);
    manager.dispose(401);
    await vi.waitFor(() => expect(session.hasExited).toBe(true), WAIT);
    client.close();
  });
});

describe.skipIf(!hasRust)('terminal stub + rust: an exit lost with the pipe', () => {
  it('TC-CONF-TERM-TAIL-01 output and exit lost in a blink: the resync delivers the last bytes before the exit', async () => {
    rust ??= await startServe(process.env, 'terminal');
    const client = await connectAs(rust, 6);
    const manager = (rustTerminal as NonNullable<typeof rustTerminal>)(client);
    const trigger = path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'pa-term-tail-')), 'go');
    const code = [
      "process.stdout.write('tc-tail-start\\r\\n');",
      "const fs = require('node:fs');",
      'const timer = setInterval(() => {',
      '  if (!fs.existsSync(process.argv[1])) return;',
      '  clearInterval(timer);',
      "  process.stdout.write('tc-tail-final\\r\\n');",
      '  setTimeout(() => process.exit(5), 100);',
      '}, 20);',
    ].join(' ');
    const session = manager.create(program(402, code, [trigger]));
    const socket = attach(session);
    await vi.waitFor(() => expect(strip(socket.text())).toContain('tc-tail-start'), WAIT);
    const internals = client as unknown as {
      reconnectDelay: number;
      socket: { destroy(): void } | null;
    };
    internals.reconnectDelay = BLINK_MS;
    internals.socket?.destroy();
    await vi.waitFor(() => expect(client.connected).toBe(false), WAIT);
    fs.writeFileSync(trigger, '');
    await vi.waitFor(() => expect(session.hasExited).toBe(true), WAIT);
    expect(session.exitStatus?.exitCode).toBe(5);
    expect(strip(socket.text())).toContain('tc-tail-final');
    client.close();
  });
});

/** A client whose every call waits until the test answers it (the stub alone, no Rust). */
function scriptedClient() {
  interface Call {
    method: string;
    params: Record<string, unknown>;
    resolve(value: unknown): void;
    reject(error: unknown): void;
  }
  const calls: Call[] = [];
  const notifications = new Map<string, (params: unknown) => void>();
  const resyncs = new Set<() => void>();
  const fake = {
    connected: true,
    call: (method: string, params: Record<string, unknown>) =>
      new Promise((resolve, reject) => calls.push({ method, params, resolve, reject })),
    onNotification(method: string, listener: (params: unknown) => void) {
      notifications.set(method, listener);
      return () => notifications.delete(method);
    },
    onResync(listener: () => void) {
      resyncs.add(listener);
      return () => resyncs.delete(listener);
    },
  };
  return {
    client: fake as unknown as RustRpcClient,
    /** Takes the oldest unanswered call of `method`. */
    take(method: string): Call {
      const index = calls.findIndex((call) => call.method === method);
      if (index < 0) throw new Error(`no ${method} call`);
      return calls.splice(index, 1)[0];
    },
    has: (method: string) => calls.some((call) => call.method === method),
    notify: (method: string, params: unknown) => notifications.get(method)?.(params),
    resync: () => [...resyncs].forEach((listener) => listener()),
  };
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
const SCRIPTED = { agentId: 1, command: 'x', args: [], cwd: '.' };

describe('terminal stub on a scripted client: hand-offs the timing of Rust cannot force', () => {
  const live = async () => {
    const script = scriptedClient();
    const manager = (rustTerminal as NonNullable<typeof rustTerminal>)(script.client);
    const session = manager.create(SCRIPTED);
    script.take('terminal.create').resolve({ pid: 42 });
    await settle();
    return { script, manager, session };
  };
  const data = (data: string, offset: number) => ({ id: 1, serial: 'n1', data, offset });

  it('TC-CONF-TERM-ATTACH-02 two sockets whose snapshots answer in reverse order each get every byte once', async () => {
    const { script, session } = await live();
    const first = attach(session);
    const askedFirst = script.take('terminal.snapshot');
    script.notify('terminal.data', data('hello', 5));
    const second = attach(session);
    const askedSecond = script.take('terminal.snapshot');
    script.notify('terminal.data', data('world', 10));
    askedSecond.resolve({ data: 'helloworld', offset: 10 });
    await settle();
    askedFirst.resolve({ data: '', offset: 0 });
    await settle();
    expect(first.text()).toBe('helloworld');
    expect(second.text()).toBe('helloworld');
  });

  it('TC-CONF-TERM-ATTACH-03 an exit while a socket waits for its snapshot doubles no output', async () => {
    const { script, session } = await live();
    const socket = attach(session);
    const asked = script.take('terminal.snapshot');
    script.notify('terminal.data', data('hello', 5));
    script.notify('terminal.exit', { id: 1, serial: 'n1', exitCode: 0 });
    asked.resolve({ data: 'hello', offset: 5 });
    await settle();
    expect(socket.text()).toBe('hello');
    expect(socket.exit()).toEqual({ type: 'exit', exitCode: 0 });
  });

  it('TC-CONF-TERM-ATTACH-04 an exit while a socket waits for its snapshot, with no output held, keeps the screen', async () => {
    const { script, session } = await live();
    script.notify('terminal.data', data('before', 6));
    const socket = attach(session);
    const asked = script.take('terminal.snapshot');
    script.notify('terminal.exit', { id: 1, serial: 'n1', exitCode: 0 });
    asked.resolve({ data: 'before', offset: 6 });
    await settle();
    expect(socket.text()).toBe('before');
  });

  it('TC-CONF-TERM-RESYNC-02 a create lost with the pipe and not listed is refused in Rust before the proxy ends', async () => {
    const script = scriptedClient();
    const manager = (rustTerminal as NonNullable<typeof rustTerminal>)(script.client);
    const session = manager.create(SCRIPTED);
    script.take('terminal.create').reject(new RustRpcError('disconnected', 'lost'));
    await settle();
    script.resync();
    script.take('terminal.list').resolve({ live: [], exited: [] });
    await settle();
    expect(session.hasExited).toBe(false);
    const dispose = script.take('terminal.dispose');
    expect(dispose.params).toEqual({ id: 1, serial: 'n1' });
    dispose.resolve(null);
    await settle();
    expect(session.hasExited).toBe(true);
  });
});
