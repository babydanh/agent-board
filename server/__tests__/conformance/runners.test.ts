/**
 * Conformance suite of the runners (task 3.3, design §12b.3): one set of cases run against Node's
 * factories and against the stub over the Rust `runners` service. Every case runs its real
 * boundaries against the contract's fake claude, agy and omp print mode (`contract/fakes`): argv,
 * stdin, files and process trees are the real ones, and no real CLI, account or ~/.claude.json is
 * touched. HOME and USERPROFILE point at a temp folder.
 */
import { randomUUID } from 'node:crypto';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { type Fakes, installFakes } from '../../../contract/src/fakes.js';
import { agyWorkerArgs } from '../../src/company/agyCode/agyCli.js';
import { createAgyRuns } from '../../src/company/agyCode/agyRuns.js';
import { createAgyTurnRunner } from '../../src/company/agyCode/agyTurnRunner.js';
import { createClaudeAuthProbe } from '../../src/company/claudeCode/claudeAuth.js';
import { claudeRunArgs, claudeTurnArgs } from '../../src/company/claudeCode/claudeCli.js';
import { createClaudeMcpSource } from '../../src/company/claudeCode/claudeMcpSource.js';
import {
  type ClaudeRunStart,
  type ClaudeRunView,
  createClaudeRuns,
} from '../../src/company/claudeCode/claudeRuns.js';
import { createClaudeTurnRunner } from '../../src/company/claudeCode/claudeTurnRunner.js';
import {
  createOmpLeaderRunner,
  leaderArgs,
  type LeaderLive,
  SquadLeaderError,
} from '../../src/company/squad/squadRunner.js';
import { RustRpcClient } from '../../src/rust/rpcClient.js';
import { type RunnersSeam, rustRunners } from '../../src/rust/runners.js';
import { connectAgain, hasRust, type RustServe, startServe, stopServe } from './rustServe.js';

const CONTRACT_FAKES = fileURLToPath(new URL('../../../contract/fakes/bin', import.meta.url));
const FAKE_OMP_LEADER = path.join(CONTRACT_FAKES, 'omp-leader.cjs');
const SESSION = '6f1c2b1e-0000-4000-8000-000000000001';
const MCP_CONFIG = '{"mcpServers":{"github":{"command":"gh-mcp"}}}';
const SCHEMA = { type: 'object', properties: { ok: { type: 'boolean' } } };
const WAIT_MS = 15_000;

// Every case starts a serve process (and cargo checks its build first), which is slow under load.
vi.setConfig({ testTimeout: 60_000 });

const RUN_TIMEOUT = 'Claude Code chạy quá lâu và đã bị dừng.';
const RUN_MISSING = 'Không tìm thấy lệnh claude. Cài Claude Code rồi chạy lại.';
const RUN_NO_RESULT = 'Claude Code kết thúc nhưng không trả về kết quả.';
const AGY_TIMEOUT = 'Antigravity chạy quá lâu và đã bị dừng.';
const AGY_NO_RESULT = 'Antigravity kết thúc nhưng không trả về kết quả.';
const TURN_TIMEOUT = 'Claude Code quá 4 phút chưa trả lời. Thử lại.';

const START = {
  cwd: '',
  prompt: 'Sửa lỗi',
  mode: 'edit',
  permission: 'auto',
  allowedTools: ['Bash(npm test*)'],
  sessionId: SESSION,
  resume: false,
  maxTurns: 40,
  maxBudgetUsd: 3,
  mcpConfig: MCP_CONFIG,
} satisfies ClaudeRunStart;

const sleep = (ms: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms));

/** Polls until `read` gives something, or fails with what was awaited. */
async function until<T>(what: string, read: () => T | undefined | false, ms = WAIT_MS): Promise<T> {
  const deadline = Date.now() + ms;
  for (;;) {
    const value = read();
    if (value !== undefined && value !== false) return value;
    if (Date.now() > deadline) throw new Error('timed out waiting for ' + what);
    await sleep(25);
  }
}

function isAlive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return (error as NodeJS.ErrnoException).code === 'EPERM';
  }
}

/** What Node's own tree kill needs (taskkill, kill, sh) and nothing that holds a real claude. */
const SYSTEM_PATH =
  process.platform === 'win32'
    ? path.join(process.env.SystemRoot ?? 'C:\\Windows', 'System32')
    : '/usr/bin:/bin';

function pathKey(env: NodeJS.ProcessEnv): string {
  return Object.keys(env).find((key) => key.toUpperCase() === 'PATH') ?? 'PATH';
}

/** What one test runs against: temp folders, the fakes and the pids the fakes reported. */
interface World {
  root: string;
  workspace: string;
  /** HOME and USERPROFILE of whatever reads the Claude config. */
  home: string;
  /** A PATH directory with no program in it. */
  emptyBin: string;
  fakes: Fakes;
  /** The environment the fakes need. */
  fakeVars: Record<string, string>;
  pids: Set<number>;
  /** Where a fake writes its pids, for `config.pidFile`. */
  pidFile(name: string): string;
  /** The pids a fake wrote, once it started. */
  pidsOf(name: string): Promise<{ self: number; child: number | null }>;
  close(): void;
}

function createWorld(): World {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'pa-conformance-runners-'));
  const workspace = path.join(root, 'workspace');
  const home = path.join(root, 'home');
  const emptyBin = path.join(root, 'empty-bin');
  for (const dir of [workspace, home, emptyBin]) fs.mkdirSync(dir);
  const fakes = installFakes(root, ['claude', 'agy']);
  const pids = new Set<number>();
  const world: World = {
    root,
    workspace,
    home,
    emptyBin,
    fakes,
    fakeVars: {
      CONTRACT_FAKES_DIR: CONTRACT_FAKES,
      CONTRACT_FAKES_NODE: process.execPath,
      CONTRACT_FAKES_STATE: fakes.state,
    },
    pids,
    pidFile: (name) => path.join(root, name + '.pids.json'),
    async pidsOf(name) {
      const file = world.pidFile(name);
      const found = await until('pids of ' + name, () => {
        try {
          return JSON.parse(fs.readFileSync(file, 'utf8')) as {
            self: number;
            child: number | null;
          };
        } catch {
          return undefined;
        }
      });
      pids.add(found.self);
      if (found.child !== null) pids.add(found.child);
      return found;
    },
    close() {
      // A failed case must not leave a fake behind: its child sleeps for two minutes.
      for (const pid of pids) {
        try {
          process.kill(pid);
        } catch {
          // Already gone.
        }
      }
      try {
        fs.rmSync(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
      } catch {
        // A process that is still dying can hold a folder for a moment on Windows; it is a temp dir.
      }
    },
  };
  return world;
}

interface StartOptions {
  /** PATH holds this directory only; default is the fakes' bin. */
  bin?: string;
  /** The longest a claude or agy run may go. */
  runTimeoutMs?: number;
}

interface RunnersImplementation {
  name: string;
  start(world: World, options?: StartOptions): Promise<RunnersSeam>;
  stop(): Promise<void>;
}

function nodeImplementation(): RunnersImplementation {
  const saved = new Map<string, string | undefined>();
  const set = (key: string, value: string): void => {
    if (!saved.has(key)) saved.set(key, process.env[key]);
    process.env[key] = value;
  };
  return {
    name: "Node (today's factories)",
    start(world, options = {}) {
      // Only the fakes and the system folders: a real claude or agy on the machine must never run.
      set(pathKey(process.env), (options.bin ?? world.fakes.bin) + path.delimiter + SYSTEM_PATH);
      for (const [name, value] of Object.entries(world.fakeVars)) set(name, value);
      const timeoutMs = options.runTimeoutMs;
      return Promise.resolve({
        claudeRuns: () => createClaudeRuns({ newRunId: () => randomUUID(), timeoutMs }),
        agyRuns: () => createAgyRuns({ newRunId: () => randomUUID(), timeoutMs }),
        claudeAuth: () => createClaudeAuthProbe(),
        claudeMcp: () =>
          createClaudeMcpSource({ configPath: path.join(world.home, '.claude.json') }),
        ompLeader: (leader) => createOmpLeaderRunner(leader),
        claudeTurn: (turn) => createClaudeTurnRunner(turn),
        agyTurn: (turn) => createAgyTurnRunner(turn),
      });
    },
    stop() {
      for (const [key, value] of saved) {
        if (value === undefined) delete process.env[key];
        else process.env[key] = value;
      }
      saved.clear();
      return Promise.resolve();
    },
  };
}

function rustImplementation(): RunnersImplementation {
  let rust: RustServe | undefined;
  return {
    name: 'stub + Rust (pa-services runners)',
    async start(world, options = {}) {
      const env = { ...process.env };
      delete env[pathKey(env)];
      rust = await startServe(
        {
          ...env,
          ...world.fakeVars,
          PATH: options.bin ?? world.fakes.bin,
          HOME: world.home,
          USERPROFILE: world.home,
          PIXEL_AGENTS_RUNNERS_CONFIG_POLL_MS: '100',
          ...(options.runTimeoutMs === undefined
            ? {}
            : { PIXEL_AGENTS_RUNNERS_RUN_TIMEOUT_MS: String(options.runTimeoutMs) }),
        },
        'runners',
      );
      // The host always tells Node its generation; the MCP replica polls only while one is attached.
      rust.client.close();
      rust.client = await connectAgain(rust, 1);
      if (rustRunners === undefined) throw new Error('rustRunners is not defined');
      return rustRunners(rust.client);
    },
    async stop() {
      await stopServe(rust);
      rust = undefined;
    },
  };
}

/** The run's view as JSON, so undefined fields do not tell the two implementations apart. */
function plain<T>(view: T | undefined): T | undefined {
  return view === undefined ? undefined : (JSON.parse(JSON.stringify(view)) as T);
}

interface Report {
  prompt: string | null;
  cwd: string;
  mcp: { file: string | null; content?: string | null; mode?: number | null };
}

/** What a fake saw, read back from its echoed answer. */
function reportOf(text: string | undefined): Report {
  return JSON.parse(text ?? 'null') as Report;
}

function sameDir(a: string, b: string): boolean {
  // native expands Windows 8.3 names (CI temp is C:\Users\RUNNER~1\...); the JS realpath keeps them.
  const norm = (value: string): string => fs.realpathSync.native(value).toLowerCase();
  return norm(a) === norm(b);
}

/** A fake omp print-mode line that reports one text or thinking delta. */
const delta = (type: 'thinking_delta' | 'text_delta', text: string): string =>
  JSON.stringify({ type: 'message_update', assistantMessageEvent: { type, delta: text } });

function runnersConformance(impl: RunnersImplementation): void {
  describe(impl.name, () => {
    let world: World;
    let seam: RunnersSeam;

    beforeEach(() => {
      world = createWorld();
    });

    afterEach(async () => {
      await impl.stop();
      world.close();
    });

    const begin = async (options?: StartOptions): Promise<RunnersSeam> => {
      seam = await impl.start(world, options);
      return seam;
    };
    const claudeCalls = (): string[][] => world.fakes.calls('claude').map((call) => call.args);
    const agyCalls = (): string[][] => world.fakes.calls('agy').map((call) => call.args);

    async function finished(
      runs: { view(runId: string): ClaudeRunView | undefined },
      runId: string,
    ): Promise<ClaudeRunView> {
      return until('run end', () => {
        const view = runs.view(runId);
        return view !== undefined && view.state !== 'running' ? view : undefined;
      });
    }

    it('TC-CONF-RUN-01 claude run: argv as Node, prompt on stdin, config file private and removed', async () => {
      world.fakes.configure('claude', { echo: true });
      const runs = (await begin()).claudeRuns();
      const { runId } = runs.start({ ...START, cwd: world.workspace });
      const view = await finished(runs, runId);

      expect(view.state).toBe('finished');
      expect(view.sessionId).toBe(SESSION);
      const report = reportOf(view.result);
      expect(report.prompt).toBe('Sửa lỗi');
      expect(sameDir(report.cwd, world.workspace)).toBe(true);
      expect(report.mcp.content).toBe(MCP_CONFIG);
      if (process.platform !== 'win32') expect(report.mcp.mode).toBe(0o600);
      const file = report.mcp.file ?? '';
      expect(claudeCalls()).toEqual([
        claudeRunArgs({
          mode: 'edit',
          permission: 'auto',
          allowedTools: START.allowedTools,
          sessionId: SESSION,
          resume: false,
          agent: undefined,
          maxTurns: 40,
          maxBudgetUsd: 3,
          mcpConfigPath: file,
        }),
      ]);
      // Only the path is in argv, never the servers it holds.
      expect(claudeCalls()[0]?.join(' ')).not.toContain('mcpServers');
      await until('config file removed', () => !fs.existsSync(file), 3000);
    });

    it('TC-CONF-RUN-02 claude run: pid in the first view that has one, onChange order', async () => {
      world.fakes.configure('claude', {
        echo: true,
        sleepBeforeMs: 300,
        sleepMs: 300,
      });
      const runs = (await begin()).claudeRuns();
      const seen: (ClaudeRunView | undefined)[] = [];
      let id = '';
      let early = 0;
      const off = runs.onChange(() => {
        // Node's start announces the run before it returns the id.
        if (id === '') early += 1;
        else seen.push(plain(runs.view(id)));
      });
      id = runs.start({ ...START, cwd: world.workspace }).runId;
      if (early > 0) seen.unshift(plain(runs.view(id)));
      await finished(runs, id);
      off();

      const states = seen.map((view) => view?.state);
      expect(states[0]).toBe('running');
      expect(states.at(-1)).toBe('finished');
      expect(states.filter((state) => state === 'finished')).toHaveLength(1);
      const withPid = seen.find((view) => view?.pid !== undefined);
      expect(withPid?.state).toBe('running');
      expect(typeof withPid?.pid).toBe('number');
    });

    it('TC-CONF-RUN-03 claude run: result and error texts', async () => {
      const runs = (await begin()).claudeRuns();
      const cases: [Record<string, unknown>, string, string][] = [
        [
          { lines: [JSON.stringify({ type: 'result', is_error: true, result: 'Hết hạn mức' })] },
          'failed',
          'Hết hạn mức',
        ],
        [
          { lines: [JSON.stringify({ type: 'result', is_error: true })] },
          'failed',
          'Claude Code gặp lỗi.',
        ],
        [{ exit: 3, stderr: 'boom\n' }, 'failed', 'Claude Code thoát với mã 3: boom'],
        [{ exit: 3 }, 'failed', 'Claude Code thoát với mã 3.'],
        [{}, 'failed', RUN_NO_RESULT],
      ];
      for (const [config, state, text] of cases) {
        world.fakes.configure('claude', config);
        const { runId } = runs.start({ ...START, cwd: world.workspace });
        const view = await finished(runs, runId);
        expect([view.state, view.error]).toEqual([state, text]);
      }
    });

    it("TC-CONF-RUN-04 claude run: a missing claude fails the run with Node's text", async () => {
      const runs = (await begin({ bin: world.emptyBin })).claudeRuns();
      const { runId } = runs.start({ ...START, cwd: world.workspace });
      const view = await finished(runs, runId);
      expect([view.state, view.error]).toEqual(['failed', RUN_MISSING]);
    });

    it('TC-CONF-RUN-05 claude run: timeout gives timeout and stops the process tree', async () => {
      world.fakes.configure('claude', {
        hold: true,
        spawnChild: true,
        pidFile: world.pidFile('claude'),
      });
      const runs = (await begin({ runTimeoutMs: 1500 })).claudeRuns();
      const { runId } = runs.start({ ...START, cwd: world.workspace });
      const pids = await world.pidsOf('claude');
      const view = await finished(runs, runId);
      expect([view.state, view.error]).toEqual(['timeout', RUN_TIMEOUT]);
      await until('tree dead', () => !isAlive(pids.self) && !isAlive(pids.child ?? 0), 8000);
    });

    it('TC-CONF-RUN-06 claude run: kill stops the whole tree and the config file goes', async () => {
      world.fakes.configure('claude', {
        hold: true,
        spawnChild: true,
        pidFile: world.pidFile('claude'),
      });
      const runs = (await begin()).claudeRuns();
      const { runId } = runs.start({ ...START, cwd: world.workspace });
      const pids = await world.pidsOf('claude');
      const file = claudeCalls()[0]?.[claudeCalls()[0].indexOf('--mcp-config') + 1] ?? '';
      expect(fs.existsSync(file)).toBe(true);
      runs.kill(runId);
      expect(runs.view(runId)?.state).toBe('killed');
      // The void call's reply is still in flight when the tree is already dead.
      await sleep(250);
      await until('tree dead', () => !isAlive(pids.self) && !isAlive(pids.child ?? 0), 8000);
      await until('config file removed', () => !fs.existsSync(file), 3000);
      // A kill after the end changes nothing.
      runs.kill(runId);
      expect(runs.view(runId)?.state).toBe('killed');
    });

    it('TC-CONF-RUN-07 claude run: forget of a running run kills it first, then the run is gone', async () => {
      world.fakes.configure('claude', {
        hold: true,
        spawnChild: true,
        pidFile: world.pidFile('claude'),
      });
      const runs = (await begin()).claudeRuns();
      let heard = 0;
      runs.onChange(() => (heard += 1));
      const { runId } = runs.start({ ...START, cwd: world.workspace });
      const pids = await world.pidsOf('claude');
      const before = heard;
      runs.forget(runId);
      expect(runs.view(runId)).toBeUndefined();
      expect(heard).toBeGreaterThan(before);
      // The void call's reply is still in flight when the tree is already dead.
      await sleep(250);
      await until('tree dead', () => !isAlive(pids.self) && !isAlive(pids.child ?? 0), 8000);
    });

    it('TC-CONF-RUN-08 agy run: argv, result, conversation id, error texts', async () => {
      world.fakes.configure('agy', {
        lines: [
          JSON.stringify({ event: 'init', conversation_id: 'conv-1' }),
          JSON.stringify({
            event: 'step_update',
            step_update: { step_type: 'RUN', text_delta: 'x' },
          }),
        ],
        echo: true,
      });
      const runs = (await begin()).agyRuns();
      const { runId } = runs.start({
        cwd: world.workspace,
        prompt: 'Làm đi',
        conversationId: 'conv-0',
      });
      const view = await until('agy run end', () => {
        const current = runs.view(runId);
        return current !== undefined && current.state !== 'running' ? current : undefined;
      });
      expect(view.state).toBe('finished');
      expect(view.conversationId).toBe('conv-1');
      expect(reportOf(view.result).prompt).toBe('Làm đi');
      expect(agyCalls()).toEqual([agyWorkerArgs(undefined, 'conv-0')]);

      world.fakes.configure('agy', {});
      const none = runs.start({ cwd: world.workspace, prompt: 'p' });
      const failed = await until('agy no result', () => {
        const current = runs.view(none.runId);
        return current !== undefined && current.state !== 'running' ? current : undefined;
      });
      expect([failed.state, failed.error]).toEqual(['failed', AGY_NO_RESULT]);
    });

    it('TC-CONF-RUN-09 agy run: timeout and kill stop the process tree; forget kills first', async () => {
      world.fakes.configure('agy', { hold: true, spawnChild: true, pidFile: world.pidFile('agy') });
      const runs = (await begin({ runTimeoutMs: 1500 })).agyRuns();
      const timed = runs.start({ cwd: world.workspace, prompt: 'p' });
      const first = await world.pidsOf('agy');
      const view = await until('agy timeout', () => {
        const current = runs.view(timed.runId);
        return current !== undefined && current.state !== 'running' ? current : undefined;
      });
      expect([view.state, view.error]).toEqual(['timeout', AGY_TIMEOUT]);
      await until('tree dead', () => !isAlive(first.self) && !isAlive(first.child ?? 0), 8000);

      fs.rmSync(world.pidFile('agy'));
      const second = runs.start({ cwd: world.workspace, prompt: 'p' });
      const pids = await world.pidsOf('agy');
      runs.kill(second.runId);
      expect(runs.view(second.runId)?.state).toBe('killed');
      await until('killed tree dead', () => !isAlive(pids.self) && !isAlive(pids.child ?? 0), 8000);

      fs.rmSync(world.pidFile('agy'));
      const third = runs.start({ cwd: world.workspace, prompt: 'p' });
      const last = await world.pidsOf('agy');
      runs.forget(third.runId);
      expect(runs.view(third.runId)).toBeUndefined();
      // The void call's reply is still in flight when the tree is already dead.
      await sleep(250);
      await until(
        'forgotten tree dead',
        () => !isAlive(last.self) && !isAlive(last.child ?? 0),
        8000,
      );
    });

    it('TC-CONF-RUN-10 auth probe: states, cache and force as Node', async () => {
      const auth = (await begin()).claudeAuth();
      expect(auth.current()).toEqual({ state: 'unknown' });
      const probes = (): number =>
        claudeCalls().filter((args) => args[0] === 'auth' && args[1] === 'status').length;

      world.fakes.configure('claude', { auth: { loggedIn: true, authMethod: 'claude.ai' } });
      const first = await auth.check();
      expect(first.state).toBe('signed_in');
      expect(auth.current().state).toBe('signed_in');
      expect(probes()).toBe(1);

      world.fakes.configure('claude', {
        auth: { loggedIn: false, authMethod: 'none' },
        authExit: 1,
      });
      expect((await auth.check()).state).toBe('signed_in');
      expect(probes()).toBe(1);
      expect((await auth.check(true)).state).toBe('signed_out');
      expect(auth.current().state).toBe('signed_out');
      expect(probes()).toBe(2);
    });

    it('TC-CONF-RUN-11 auth probe: a missing claude reads missing; concurrent checks share one probe', async () => {
      const missing = (await begin({ bin: world.emptyBin })).claudeAuth();
      expect((await missing.check()).state).toBe('missing');
      await impl.stop();

      world.fakes.configure('claude', { authSleepMs: 400 });
      const auth = (await begin()).claudeAuth();
      const both = await Promise.all([auth.check(), auth.check(true)]);
      expect(both.map((status) => status.state)).toEqual(['signed_in', 'signed_in']);
      expect(
        claudeCalls().filter((args) => args[0] === 'auth' && args[1] === 'status'),
      ).toHaveLength(1);
    });

    it('TC-CONF-RUN-12 mcp source: names and config as Node, no credential shared, edits seen', async () => {
      const file = path.join(world.home, '.claude.json');
      const projectPath = path.join(world.root, 'proj').replace(/\\/g, '/');
      fs.writeFileSync(
        file,
        JSON.stringify({
          mcpServers: {
            github: { command: 'gh-mcp', args: ['--stdio'] },
            secretive: { command: 'x', env: { API_TOKEN: 'abc' } },
            remote: { url: 'https://example.com/mcp', headers: { Authorization: 'Bearer abc' } },
          },
          projects: { [projectPath]: { mcpServers: { local: { command: 'local-mcp' } } } },
        }),
      );
      const mcp = (await begin()).claudeMcp();
      const names = await until('names', () => {
        const found = mcp.names([projectPath]);
        return found.length > 0 ? found : undefined;
      });
      expect(names).toEqual(['github', 'local']);
      expect(mcp.names([])).toEqual(['github']);
      const config = mcp.configFor(projectPath, ['local', 'github', 'secretive', 'remote', 'none']);
      expect(JSON.parse(config)).toEqual({
        mcpServers: {
          local: { command: 'local-mcp' },
          github: { command: 'gh-mcp', args: ['--stdio'] },
        },
      });
      expect(config).not.toContain('abc');

      fs.writeFileSync(file, JSON.stringify({ mcpServers: { only: { command: 'o' } } }));
      await until('edit seen', () => (mcp.names([]).join() === 'only' ? true : undefined), 6000);
      fs.rmSync(file);
      await until('missing file seen', () => (mcp.names([]).length === 0 ? true : undefined), 6000);
    });

    it('TC-CONF-RUN-13 omp leader: argv as Node, prompt file, answer text', async () => {
      world.fakes.configure('omp-leader', { echo: true });
      const runner = (await begin()).ompLeader({
        command: { file: process.execPath, args: [FAKE_OMP_LEADER] },
        cwd: world.workspace,
        model: 'p/m',
        thinking: 'high',
      });
      const text = await runner.run('Chia việc', new AbortController().signal);
      const report = reportOf(text);
      expect(report.prompt).toBe('Chia việc');
      expect(sameDir(report.cwd, world.workspace)).toBe(true);
      const args = world.fakes.calls('omp-leader').map((call) => call.args);
      const prompt = args[0]?.at(-1) ?? '';
      expect(prompt.startsWith('@')).toBe(true);
      // The fake's own script path is argv[1], so the recorded argv starts after it.
      expect(args).toEqual([
        leaderArgs({ file: process.execPath, args: [] }, 'p/m', 'high', prompt.slice(1)),
      ]);
      // The temp prompt file is gone with its folder.
      expect(fs.existsSync(prompt.slice(1))).toBe(false);
    });

    it('TC-CONF-RUN-14 omp leader: error texts as Node', async () => {
      const runner = (await begin()).ompLeader({
        command: { file: process.execPath, args: [FAKE_OMP_LEADER] },
        cwd: world.workspace,
        model: 'p/m',
        thinking: null,
        label: 'Giám khảo',
      });
      const cases: [Record<string, unknown>, string][] = [
        [{}, 'Giám khảo không trả lời. Thử lại.'],
        [
          {
            lines: [
              JSON.stringify({ type: 'agent_end', messages: [{ role: 'assistant', content: [] }] }),
            ],
          },
          'Giám khảo trả về rỗng. Thử lại.',
        ],
        [
          {
            lines: [
              JSON.stringify({
                type: 'agent_end',
                messages: [
                  {
                    role: 'assistant',
                    stopReason: 'error',
                    errorMessage: 'hết quota',
                    content: [],
                  },
                ],
              }),
            ],
          },
          'Giám khảo gặp lỗi: hết quota. Thử lại.',
        ],
        [{ exit: 2, stderr: 'omp hỏng\n' }, 'Giám khảo không chạy được: omp hỏng'],
      ];
      for (const [config, message] of cases) {
        world.fakes.configure('omp-leader', config);
        const failure = await runner.run('p', new AbortController().signal).then(
          () => undefined,
          (error: unknown) => error,
        );
        expect(failure).toBeInstanceOf(SquadLeaderError);
        expect((failure as Error).message).toContain(message);
      }
    });

    it('TC-CONF-RUN-15 omp leader: onLive in order, then the answer', async () => {
      const answer = JSON.stringify({
        type: 'agent_end',
        messages: [{ role: 'assistant', content: [{ type: 'text', text: 'xong' }] }],
      });
      world.fakes.configure('omp-leader', {
        lines: [
          delta('thinking_delta', 'abcd'),
          { sleepMs: 1300 },
          delta('text_delta', 'xo'),
          { sleepMs: 1300 },
          delta('text_delta', 'ng'),
          answer,
        ],
      });
      const runner = (await begin()).ompLeader({
        command: { file: process.execPath, args: [FAKE_OMP_LEADER] },
        cwd: world.workspace,
        model: 'p/m',
        thinking: null,
      });
      const live: LeaderLive[] = [];
      const text = await runner.run('p', new AbortController().signal, (update) =>
        live.push(update),
      );
      expect(text).toBe('xong');
      expect(live).toEqual([
        { phase: 'thinking', chars: 4 },
        { phase: 'writing', chars: 2, text: 'xo' },
        { phase: 'writing', chars: 4, text: 'xong' },
      ]);
    });

    it('TC-CONF-RUN-16 omp leader: abort rejects as Node does and kills the child', async () => {
      world.fakes.configure('omp-leader', { hold: true, pidFile: world.pidFile('omp-leader') });
      const runner = (await begin()).ompLeader({
        command: { file: process.execPath, args: [FAKE_OMP_LEADER] },
        cwd: world.workspace,
        model: 'p/m',
        thinking: null,
        label: 'Đội trưởng',
      });
      const abort = new AbortController();
      const run = runner.run('p', abort.signal).then(
        () => undefined,
        (error: unknown) => error,
      );
      const pids = await world.pidsOf('omp-leader');
      abort.abort();
      const failure = await run;
      expect(failure).toBeInstanceOf(SquadLeaderError);
      expect((failure as Error).message).toBe('Đội trưởng đã dừng.');
      await until('child dead', () => !isAlive(pids.self), 8000);

      // A signal already aborted never starts a process.
      const calls = world.fakes.calls('omp-leader').length;
      const again = await runner.run('p', abort.signal).then(
        () => undefined,
        (error: unknown) => error,
      );
      expect((again as Error).message).toBe('Đội trưởng đã dừng.');
      expect(world.fakes.calls('omp-leader')).toHaveLength(calls);
    });

    it('TC-CONF-RUN-17 claude turn: argv as Node, prompt on stdin, structured answer, error texts', async () => {
      world.fakes.configure('claude', { echo: true });
      const runner = (await begin()).claudeTurn({
        cwd: world.workspace,
        label: 'Giám khảo',
        model: () => 'sonnet',
        schema: SCHEMA,
      });
      const text = await runner.run('Chấm bài', new AbortController().signal);
      expect(reportOf(text).prompt).toBe('Chấm bài');
      expect(claudeCalls()).toEqual([
        claudeTurnArgs({ model: 'sonnet', schemaJson: JSON.stringify(SCHEMA) }),
      ]);

      world.fakes.configure('claude', {
        lines: [
          JSON.stringify({ type: 'result', is_error: false, structured_output: { ok: true } }),
        ],
      });
      expect(await runner.run('p', new AbortController().signal)).toBe('{"ok":true}');

      world.fakes.configure('claude', { exit: 1, stderr: 'quá tải\n' });
      const failure = await runner.run('p', new AbortController().signal).then(
        () => undefined,
        (error: unknown) => error,
      );
      expect(failure).toBeInstanceOf(SquadLeaderError);
      expect((failure as Error).message).toContain('Giám khảo gặp lỗi (mã thoát 1): quá tải');
    });

    it('TC-CONF-RUN-18 claude turn: timeout, abort and a missing claude, as Node', async () => {
      world.fakes.configure('claude', { hold: true, pidFile: world.pidFile('claude') });
      const runner = (await begin()).claudeTurn({
        cwd: world.workspace,
        label: 'Giám khảo',
        model: () => 'sonnet',
        schema: SCHEMA,
        timeoutMs: 1500,
      });
      const timed = await runner.run('p', new AbortController().signal).then(
        () => undefined,
        (error: unknown) => error,
      );
      expect((timed as Error).message).toBe(TURN_TIMEOUT);
      const first = await world.pidsOf('claude');
      await until('timed out turn dead', () => !isAlive(first.self), 8000);

      fs.rmSync(world.pidFile('claude'));
      const slow = seam.claudeTurn({
        cwd: world.workspace,
        label: 'Giám khảo',
        model: () => 'sonnet',
        schema: SCHEMA,
      });
      const abort = new AbortController();
      const run = slow.run('p', abort.signal).then(
        () => undefined,
        (error: unknown) => error,
      );
      const second = await world.pidsOf('claude');
      abort.abort();
      expect(((await run) as Error).message).toBe('Giám khảo đã dừng.');
      await until('aborted turn dead', () => !isAlive(second.self), 8000);

      await impl.stop();
      const none = (await begin({ bin: world.emptyBin })).claudeTurn({
        cwd: world.workspace,
        label: 'Giám khảo',
        model: () => 'sonnet',
        schema: SCHEMA,
      });
      const missing = await none.run('p', new AbortController().signal).then(
        () => undefined,
        (error: unknown) => error,
      );
      expect(missing).toBeInstanceOf(SquadLeaderError);
      expect((missing as Error).message).toContain('claude');
    });

    it('TC-CONF-RUN-19 agy turn: argv as Node, prompt on stdin, answer and error texts', async () => {
      world.fakes.configure('agy', { echo: true });
      const runner = (await begin()).agyTurn({
        cwd: world.workspace,
        label: 'Trưởng đội',
        schema: SCHEMA,
      });
      const text = await runner.run('Chia việc', new AbortController().signal);
      expect(reportOf(text).prompt).toBe('Chia việc');
      expect(agyCalls()).toHaveLength(1);
      expect(agyCalls()[0]).toContain(JSON.stringify(SCHEMA));
      expect(agyCalls()[0]?.slice(0, 2)).toEqual(['--output-format', 'json']);

      world.fakes.configure('agy', { stdout: 'không phải JSON' });
      const failure = await runner.run('p', new AbortController().signal).then(
        () => undefined,
        (error: unknown) => error,
      );
      expect((failure as Error).message).toBe(
        'Trưởng đội nhận kết quả không phải JSON từ Antigravity CLI. Thử lại.',
      );
    });
  });
}

runnersConformance(nodeImplementation());
if (hasRust) runnersConformance(rustImplementation());

/** The stub over a peer that is gone: a void call never rejects, a start that cannot be sent fails the run. */
describe('stub + a lost Rust peer', () => {
  const lost = (): { client: RustRpcClient; sent: string[] } => {
    const sent: string[] = [];
    const client = {
      registerErrors: () => undefined,
      onNotification: () => () => undefined,
      onResync: () => () => undefined,
      call: (method: string) => {
        sent.push(method);
        return Promise.reject(new Error('rust rpc connection closed'));
      },
    } as unknown as RustRpcClient;
    return { client, sent };
  };

  it("TC-CONF-RUN-20 a start that cannot be sent ends the run as failed, in Node's words", async () => {
    const { client } = lost();
    const runs = rustRunners?.(client).claudeRuns();
    const agy = rustRunners?.(client).agyRuns();
    if (!runs || !agy) throw new Error('rustRunners is not defined');
    const first = runs.start({ ...START, cwd: os.tmpdir() });
    expect(runs.view(first.runId)?.state).toBe('running');
    await until(
      'failed',
      () => (runs.view(first.runId)?.state === 'failed' ? true : undefined),
      3000,
    );
    expect(runs.view(first.runId)?.error).toBe(
      'Claude Code không chạy được: rust rpc connection closed',
    );
    const second = agy.start({ cwd: os.tmpdir(), prompt: 'p' });
    await until(
      'failed',
      () => (agy.view(second.runId)?.state === 'failed' ? true : undefined),
      3000,
    );
  });

  it('TC-CONF-RUN-21 kill and forget never reject when the peer is gone', async () => {
    const { client, sent } = lost();
    const runs = rustRunners?.(client).claudeRuns();
    if (!runs) throw new Error('rustRunners is not defined');
    const { runId } = runs.start({ ...START, cwd: os.tmpdir() });
    runs.kill(runId);
    expect(runs.view(runId)?.state).toBe('killed');
    runs.forget(runId);
    expect(runs.view(runId)).toBeUndefined();
    await sleep(50);
    expect(sent).toEqual(['runners.claudeStart', 'runners.claudeKill', 'runners.claudeForget']);
  });

  it('TC-CONF-RUN-22 a turn whose signal is already aborted never reaches Rust', async () => {
    const { client, sent } = lost();
    const seam = rustRunners?.(client);
    if (!seam) throw new Error('rustRunners is not defined');
    const abort = new AbortController();
    abort.abort();
    const runner = seam.agyTurn({ cwd: os.tmpdir(), label: 'Giám khảo', schema: SCHEMA });
    await expect(runner.run('p', abort.signal)).rejects.toThrow('Giám khảo đã dừng.');
    expect(sent).toEqual([]);
  });
});

/** The stub over a peer whose answers, notifications and reconnects the test drives. */
describe('stub + a scripted Rust peer', () => {
  interface Sent {
    readonly method: string;
    readonly params: unknown;
  }
  const scripted = () => {
    const listeners = new Map<string, Set<(params: unknown) => void>>();
    const resyncs: (() => void)[] = [];
    const sent: Sent[] = [];
    let answer = (_method: string): Promise<unknown> => Promise.resolve({});
    const client = {
      registerErrors: () => undefined,
      onNotification: (method: string, listener: (params: unknown) => void) => {
        const set = listeners.get(method) ?? new Set();
        set.add(listener);
        listeners.set(method, set);
        return () => set.delete(listener);
      },
      onResync: (listener: () => void) => {
        resyncs.push(listener);
        return () => undefined;
      },
      call: (method: string, params: unknown) => {
        sent.push({ method, params });
        return answer(method);
      },
    } as unknown as RustRpcClient;
    return {
      client,
      sent,
      answer(next: (method: string) => Promise<unknown>): void {
        answer = next;
      },
      notify(method: string, params: unknown): void {
        for (const listener of listeners.get(method) ?? []) listener(params);
      },
      resync(): void {
        for (const listener of resyncs) listener();
      },
    };
  };
  const seamOf = (client: RustRpcClient): RunnersSeam => {
    const seam = rustRunners?.(client);
    if (!seam) throw new Error('rustRunners is not defined');
    return seam;
  };
  const view = (runId: string, state: string, extra: Record<string, unknown> = {}) => ({
    runId,
    state,
    sessionId: SESSION,
    started: true,
    ...extra,
  });
  const lostPipe = (): Promise<never> => Promise.reject(new Error('rust rpc connection closed'));

  it('TC-CONF-RUN-23 a view that comes after the run ended never reopens it', async () => {
    const peer = scripted();
    const runs = seamOf(peer.client).claudeRuns();
    const ended = runs.start({ ...START, cwd: os.tmpdir() });
    peer.notify('runners.claudeView', view(ended.runId, 'finished', { result: 'Xong' }));
    // The answer to a resync's views, computed before the run ended and read after it.
    peer.answer((method) =>
      Promise.resolve(
        method === 'runners.views' ? { claude: [view(ended.runId, 'running')], agy: [] } : null,
      ),
    );
    peer.resync();
    await sleep(20);
    const killed = runs.start({ ...START, cwd: os.tmpdir() });
    runs.kill(killed.runId);
    peer.notify('runners.claudeView', view(killed.runId, 'running', { pid: 4242 }));
    expect([runs.view(ended.runId)?.state, runs.view(killed.runId)?.state]).toEqual([
      'finished',
      'killed',
    ]);
  });

  it('TC-CONF-RUN-24 a kill or forget the pipe lost is sent again after the reconnect', async () => {
    const peer = scripted();
    const runs = seamOf(peer.client).claudeRuns();
    const first = runs.start({ ...START, cwd: os.tmpdir() });
    const second = runs.start({ ...START, cwd: os.tmpdir() });
    peer.answer(lostPipe);
    runs.kill(first.runId);
    runs.forget(second.runId);
    await sleep(20);
    peer.answer((method) =>
      Promise.resolve(method === 'runners.views' ? { claude: [], agy: [] } : null),
    );
    peer.sent.length = 0;
    peer.resync();
    await sleep(20);
    expect(peer.sent.filter((call) => call.method !== 'runners.views')).toEqual([
      { method: 'runners.claudeKill', params: { runId: first.runId } },
      { method: 'runners.claudeForget', params: { runId: second.runId } },
    ]);
  });

  it('TC-CONF-RUN-25 a resync stops the runs Rust still runs that Node ended or never knew', async () => {
    const peer = scripted();
    const runs = seamOf(peer.client).agyRuns();
    // The start reached Rust and the process runs, but its answer was lost: Node shows it failed.
    peer.answer(lostPipe);
    const lost = runs.start({ cwd: os.tmpdir(), prompt: 'p' });
    await until('failed', () => runs.view(lost.runId)?.state === 'failed' || undefined, 3000);
    peer.answer((method) =>
      Promise.resolve(
        method === 'runners.views'
          ? {
              claude: [],
              agy: [
                { runId: lost.runId, state: 'running', started: true },
                { runId: 'stray', state: 'running', started: true },
              ],
            }
          : null,
      ),
    );
    peer.sent.length = 0;
    peer.resync();
    await sleep(20);
    expect(peer.sent.filter((call) => call.method !== 'runners.views')).toEqual([
      { method: 'runners.agyKill', params: { runId: lost.runId } },
      { method: 'runners.agyForget', params: { runId: 'stray' } },
    ]);
  });
});
