/**
 * Conformance suite of the fleet slice (design §12b.2 F, §12b.4.6; task 3.5b): one set of cases
 * run against every implementation of the fleet seam (the 16 fleet messages, the agent-route
 * counts, the board's cloud control, the local git guard). Node's replies are the reference the
 * stub + Rust must equal. Each implementation reads its own fake home: ~/.pixel-agents/fleet.json
 * naming a fake hub (HTTPS on loopback with a throwaway CA, the hub's EdDSA token check) and the
 * board's read and command keys; InstaBox is a contract fake (PIXEL_AGENTS_INSTABOX) that logs
 * every argv, so the commands sent to the cloud machines are compared too. Nothing of the
 * operator's machine is touched.
 */
import { generateKeyPairSync, type KeyObject } from 'node:crypto';
import * as fs from 'node:fs';
import type * as net from 'node:net';
import * as os from 'node:os';
import * as path from 'node:path';
import * as tls from 'node:tls';
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';

import { type FakeHub, startFakeHub } from '../../../contract/fakes/fleet/hub.js';
import type { ServerMessage } from '../../../core/src/messages.js';
import { CloudControlError } from '../../src/fleet/cloudControl.js';
import { PANE_PEEK_SCRIPT } from '../../src/fleet/paneAsk.js';
import { PANE_PROMPTS_SCRIPT } from '../../src/fleet/panePrompts.js';
import { type FleetSeam, rustFleet } from '../../src/rust/fleet.js';
import { RustRpcClient, type RustRpcError } from '../../src/rust/rpcClient.js';
import { type PtySessionManagerPort, rustTerminal } from '../../src/rust/terminal.js';
import { hasRust, type RustServe, startServe, stopServe } from './rustServe.js';

type Reply = Record<string, unknown>;
const rid = (n: number) => `00000000-0000-4000-8000-0000000005${n.toString().padStart(2, '0')}`;
const FAKE_INSTABOX = fileURLToPath(
  new URL('../../../contract/fakes/fleet/instabox.mjs', import.meta.url),
);
/** The hub's clock: fixed, so the snapshots of both implementations are the same. */
const NOW = 1_800_000_000_000;
const READ_ONLY = 'Kết nối chỉ đọc không được phép xem Cloud.';

const GUARD = {
  machine: 'danh1',
  scannedAt: '2027-01-15T08:00:00.000Z',
  repos: [
    {
      repo: '/data/home/api',
      worktrees: [
        {
          path: '/data/home/api-old',
          branch: 'feat/old',
          head: 'a'.repeat(40),
          unpushed: 0,
          unpushedSubjects: [],
          backedUp: true,
          dirty: 0,
          dirtyKnown: true,
          dirtyOldestMinutes: null,
          op: null,
          mergedToMain: true,
          idleDays: 3,
          prunable: false,
        },
        {
          path: '/data/home/api-b',
          branch: 'feat/b',
          head: 'b'.repeat(40),
          unpushed: 1,
          unpushedSubjects: ['wip'],
          backedUp: false,
          dirty: 2,
          dirtyKnown: true,
          dirtyOldestMinutes: 30,
          op: null,
          mergedToMain: false,
          idleDays: 1,
          prunable: false,
        },
        {
          path: '/data/home/api-main',
          branch: 'main',
          head: 'c'.repeat(40),
          unpushed: 0,
          unpushedSubjects: [],
          backedUp: true,
          dirty: 0,
          dirtyKnown: true,
          dirtyOldestMinutes: null,
          op: null,
          mergedToMain: true,
          idleDays: 9,
          prunable: false,
        },
      ],
    },
  ],
  risks: [
    { level: 'red', kind: 'unpushed', repo: 'api', path: '/data/home/api-b', detail: '1 commit' },
    { level: 'yellow', kind: 'dirty', repo: 'api', path: '/data/home/api-b', detail: '2 files' },
  ],
};

const FLEET = {
  now: NOW,
  machines: [
    {
      agent_id: 'danh1',
      received_at: NOW - 60_000,
      skill_version: 'abc123def456',
      disk_free_gb: 40,
      sessions: [{ engine: 'claude', pid: 11, cwd: '/data/home/api', branch: 'feat/a' }],
      repos: [
        {
          path: '/data/home/api',
          repo: 'api',
          branch: 'feat/a',
          ahead: 1,
          behind: 0,
          dirty_files: ['src/a.ts'],
          staged: true,
        },
      ],
      tmux: [
        {
          name: 'work',
          cwd: '/data/home/api/src',
          attached: true,
          idle_seconds: 5,
          branch: 'feat/a',
          engine: 'claude',
        },
      ],
      lavish: [{ key: 'plan', file: 'plan.html' }],
      viec: [{ slug: 'fix-a', status: 'dang-lam', branch: 'feat/a' }],
      guard: GUARD,
    },
    {
      agent_id: 'danh2',
      received_at: NOW - 3_600_000,
      sessions: [],
      repos: [
        {
          path: '/data/home/api',
          repo: 'api',
          branch: 'feat/c',
          ahead: 0,
          behind: 2,
          dirty_files: ['src/a.ts'],
        },
      ],
    },
  ],
};

/** InstaBox's answers, the same for both implementations. */
const INSTABOX_RULES = {
  rules: [
    // Rust only: a task whose answer comes while the pipe is down (TC-CONF-FLEET-13).
    { args: ['exec', 'danh1'], contains: 'slow-c', stdout: 'OK slow-c\n', delayMs: 2_500 },
    {
      args: ['ls', '--json'],
      stdout: JSON.stringify([
        { name: 'danh1', state: 'running' },
        { name: 'danh2', state: 'paused' },
      ]),
    },
    {
      args: ['exec', 'danh1'],
      contains: 'tmux list-panes',
      stdout: 'work|1|9999999999|/data/home/api\n',
    },
    {
      args: ['exec', 'danh1'],
      contains: '### git status',
      stdout: '### git status\n## feat/a\n M src/a.ts\n',
    },
    { args: ['exec', 'danh1'], contains: 'capture-pane', stdout: 'line 1\nline 2\n' },
    { args: ['exec', 'danh1'], contains: 'cloud-giao', stdout: 'OK fix-b\n' },
    {
      args: ['exec', 'danh1'],
      contains: 'BOARD_IMAGE_B64',
      stdout: 'OK /data/home/.board-images/shot.png\n',
    },
    { args: ['exec', 'danh2'], contains: 'tmux list-panes', code: 1 },
    // A tmux session whose ssh ends at once (TC-CONF-FLEET-16).
    { args: ['ssh', 'danh1'], contains: 'brief', exitMs: 300 },
  ],
};

/** A fake git-guard: logs its argv, prints one report with a red and a yellow risk. */
const FAKE_GUARD = [
  "'use strict';",
  "const fs = require('node:fs');",
  "const path = require('node:path');",
  "fs.appendFileSync(path.join(__dirname, 'guard-runs.jsonl'), JSON.stringify(process.argv.slice(2)) + '\\n');",
  'process.stdout.write(JSON.stringify({',
  "  machine: 'local', scannedAt: '2027-01-15T08:00:00.000Z', repos: [],",
  "  risks: [{ level: 'red', kind: 'dirty', repo: 'r', path: '/r', detail: 'x' }, { level: 'yellow', kind: 'stash', repo: 'r', path: '/r', detail: 'y' }],",
  '}));',
].join('\n');

interface FleetWorld {
  root: string;
  home: string;
  state: string;
  hub: FakeHub;
  guardScript: string;
  env: NodeJS.ProcessEnv;
}

/** The seam plus what each implementation adds for the cases. */
interface FleetUnderTest {
  seam: FleetSeam;
  ptyManager: PtySessionManagerPort;
  /** Node: the fake terminal manager's creates; Rust: the terminal.opened notifications. */
  opened: { id: number; at: number }[];
}

interface FleetImplementation {
  name: string;
  reference: boolean;
  start(world: FleetWorld): Promise<FleetUnderTest>;
  /** Rust only: the client, to drop its pipe. */
  client?(): RustRpcClient;
  stop(): Promise<void>;
}

function write(file: string, content: string): void {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, content);
}

function pem(key: KeyObject, type: 'pkcs8' | 'spki'): string {
  return type === 'pkcs8'
    ? key.export({ type, format: 'pem' }).toString()
    : key.export({ type, format: 'pem' }).toString();
}

async function createWorld(): Promise<FleetWorld> {
  const root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'pa-conformance-fleet-')));
  const home = path.join(root, 'home');
  const state = path.join(root, 'state');
  for (const dir of [home, state, path.join(home, '.config')])
    fs.mkdirSync(dir, { recursive: true });
  const hub = await startFakeHub(path.join(root, 'hub'));
  hub.setFleet(FLEET);
  const read = generateKeyPairSync('ed25519');
  const command = generateKeyPairSync('ed25519');
  write(path.join(home, '.pixel-agents', 'fleet-read-key.pem'), pem(read.privateKey, 'pkcs8'));
  write(
    path.join(home, '.pixel-agents', 'fleet-command-key.pem'),
    pem(command.privateKey, 'pkcs8'),
  );
  hub.setKey('board', pem(read.publicKey, 'spki'));
  hub.setKey('board-command', pem(command.publicKey, 'spki'));
  write(path.join(state, 'instabox.json'), JSON.stringify(INSTABOX_RULES));
  const guardScript = path.join(state, 'git-guard.cjs');
  write(guardScript, FAKE_GUARD);
  const env: NodeJS.ProcessEnv = {
    ...process.env,
    HOME: home,
    USERPROFILE: home,
    PIXEL_AGENTS_INSTABOX: FAKE_INSTABOX,
    PIXEL_AGENTS_NODE: process.execPath,
    FAKE_INSTABOX_STATE: state,
    NODE_EXTRA_CA_CERTS: hub.caFile,
  };
  return { root, home, state, hub, guardScript, env };
}

/** fleet.json in place: the hub configured. */
function configure(world: FleetWorld): void {
  write(
    path.join(world.home, '.pixel-agents', 'fleet.json'),
    JSON.stringify({ hub: world.hub.url, keyPath: 'fleet-read-key.pem' }),
  );
}

const ENV_KEYS = [
  'HOME',
  'USERPROFILE',
  'PIXEL_AGENTS_INSTABOX',
  'PIXEL_AGENTS_NODE',
  'FAKE_INSTABOX_STATE',
] as const;

/** Applies env (and the hub's CA) to this process while Node runs; the returned function undoes it. */
function applyEnv(world: FleetWorld): () => void {
  const saved = new Map<string, string | undefined>();
  for (const key of ENV_KEYS) {
    saved.set(key, process.env[key]);
    process.env[key] = world.env[key];
  }
  const authorities = tls.getCACertificates('default');
  tls.setDefaultCACertificates([...authorities, world.hub.caPem]);
  return () => {
    tls.setDefaultCACertificates(authorities);
    for (const [key, value] of saved) {
      if (value === undefined) delete process.env[key];
      else process.env[key] = value;
    }
  };
}

/** InstaBox calls since mark, without the background peeks (their timing is not the reply's). */
function instaboxCalls(world: FleetWorld, mark = 0): string[] {
  const file = path.join(world.state, 'instabox-calls.jsonl');
  if (!fs.existsSync(file)) return [];
  return fs
    .readFileSync(file, 'utf8')
    .split('\n')
    .filter(Boolean)
    .slice(mark)
    .filter((line) => {
      const call = JSON.parse(line) as { args: string[]; stdin: string };
      if (call.args[0] === 'ls') return false;
      return !call.args.includes(PANE_PEEK_SCRIPT) && call.stdin !== PANE_PROMPTS_SCRIPT;
    })
    .map((line) => line.replace(/"\d+:(\d+)"/g, '"PORT:$1"'))
    .sort();
}

function callCount(world: FleetWorld): number {
  const file = path.join(world.state, 'instabox-calls.jsonl');
  return fs.existsSync(file) ? fs.readFileSync(file, 'utf8').split('\n').filter(Boolean).length : 0;
}

/**
 * Paths of the world, loopback ports, random tmux buffer names and wall-clock times (the hub's own
 * clock is fixed) read the same in both implementations.
 */
function norm<T>(world: FleetWorld, value: T): T {
  const text = JSON.stringify(value)
    .replace(/board-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/g, 'board-BUFFER')
    .replace(/(?<![\d.])1[789]\d{11}(?![\d.])/g, (stamp) => (Number(stamp) === NOW ? stamp : '0'))
    .split(JSON.stringify(world.root).slice(1, -1))
    .join('<root>')
    .split(world.root.replace(/\\/g, '/'))
    .join('<root>')
    .replace(/127\.0\.0\.1:\d+/g, '127.0.0.1:PORT');
  return JSON.parse(text) as T;
}

/** One socket's conversation with a seam. */
function socket(under: FleetUnderTest, socketId: string, privileged = true) {
  const inbox: Reply[] = [];
  const at: number[] = [];
  const send = (message: ServerMessage) => {
    inbox.push(message as unknown as Reply);
    at.push(performance.now());
  };
  const context = { privileged, socketId, ledger: null, ptyManager: under.ptyManager };
  return {
    inbox,
    at,
    claims: (msg: Record<string, unknown>) => under.seam.handle(msg, send, context),
    /** Sends a request and waits for its replies up to the one `last` accepts. */
    async ask(
      msg: Record<string, unknown>,
      last: (reply: Reply) => boolean = () => true,
    ): Promise<Reply[]> {
      const before = inbox.length;
      expect(under.seam.handle(msg, send, context)).toBe(true);
      await vi.waitFor(() => expect(inbox.slice(before).some(last)).toBe(true), {
        timeout: 60_000,
        interval: 25,
      });
      return inbox.slice(before);
    },
  };
}

function fleetConformance(implementation: FleetImplementation): void {
  const same = (key: string, value: unknown) => {
    if (implementation.reference) reference.set(key, value);
    else expect(value).toEqual(reference.get(key));
  };

  describe(`fleet conformance: ${implementation.name}`, () => {
    let world: FleetWorld;
    let under: FleetUnderTest;
    let sock: ReturnType<typeof socket>;

    beforeAll(async () => {
      world = await createWorld();
      under = await implementation.start(world);
      sock = socket(under, 'sock-fleet');
    }, 600_000);

    afterAll(async () => {
      await implementation.stop();
      await world.hub.close();
      fs.rmSync(world.root, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
    }, 60_000);

    it('TC-CONF-FLEET-01 without fleet.json the snapshot is unavailable; read-only sockets are refused; other families are not claimed', async () => {
      const [unavailable] = await sock.ask({ type: 'fleetRequest', requestId: rid(1) });
      const readOnly = socket(under, 'sock-readonly', false);
      const [refused] = await readOnly.ask({ type: 'fleetTaskCreate', requestId: rid(2) });
      expect(refused).toEqual({
        type: 'fleetCommandResult',
        requestId: rid(2),
        ok: false,
        code: 'forbidden',
        reason: READ_ONLY,
      });
      expect(sock.claims({ type: 'libraryAccountsRequest', requestId: rid(3) })).toBe(false);
      expect(unavailable).toMatchObject({ type: 'fleetCommandResult', code: 'unavailable' });
      expect(world.hub.requests()).toEqual([]);
      same('unavailable', [unavailable, refused]);
    });

    it('TC-CONF-FLEET-02 a hub that fails is rescued from the running machines over InstaBox', async () => {
      configure(world);
      world.hub.setFleetStatus(503);
      const mark = callCount(world);
      const replies = await sock.ask(
        { type: 'fleetRequest', requestId: rid(4) },
        (reply) => reply.type === 'fleetSnapshot' && reply.branchAnalysisPending !== true,
      );
      world.hub.setFleetStatus(200);
      // Only the first snapshot names the hub error (Node's analysis follow-up does not).
      expect(replies[0]).toMatchObject({ type: 'fleetSnapshot', hubError: expect.any(String) });
      same('fallback', [norm(world, replies), instaboxCalls(world, mark)]);
    }, 60_000);

    it('TC-CONF-FLEET-03 the snapshot from the hub, signed with the read key', async () => {
      const replies = await sock.ask(
        { type: 'fleetRequest', requestId: rid(5) },
        (reply) => reply.type === 'fleetSnapshot' && reply.branchAnalysisPending !== true,
      );
      const fleetReads = world.hub.requests().filter((request) => request.path === '/v1/fleet');
      expect(fleetReads.at(-1)).toMatchObject({ iss: 'board', role: 'read', status: 200 });
      same('snapshot', norm(world, replies));
    }, 60_000);

    it('TC-CONF-FLEET-04 cloud commands: wake, task create/clean, restart, lavish open/delete, history, diff', async () => {
      const mark = callCount(world);
      const replies = [
        await sock.ask({ type: 'fleetMachineWake', requestId: rid(6), machine: 'danh1' }),
        await sock.ask({ type: 'fleetMachineWake', requestId: rid(7), machine: 'bad name' }),
        await sock.ask({ type: 'fleetMachineWake', requestId: rid(8), machine: 'danh9' }),
        await sock.ask({
          type: 'fleetTaskCreate',
          requestId: rid(9),
          machine: 'danh1',
          repo: 'api',
          slug: 'fix-b',
          prompt: 'Fix the bug',
          engine: 'claude',
        }),
        await sock.ask({
          type: 'fleetTaskCreate',
          requestId: rid(10),
          machine: 'danh1',
          repo: 'api',
          slug: 'x',
          prompt: '',
        }),
        await sock.ask({
          type: 'fleetTaskClean',
          requestId: rid(11),
          machine: 'danh1',
          session: 'fix-a',
          pushFirst: true,
        }),
        await sock.ask({
          type: 'fleetSessionRestart',
          requestId: rid(12),
          machine: 'danh1',
          session: 'work',
        }),
        await sock.ask({
          type: 'fleetLavishDelete',
          requestId: rid(13),
          machine: 'danh1',
          key: 'plan',
        }),
        await sock.ask({
          type: 'fleetLavishOpen',
          requestId: rid(14),
          machine: 'danh1',
          key: 'plan',
        }),
        await sock.ask({
          type: 'fleetHistoryRequest',
          requestId: rid(15),
          machine: 'danh1',
          session: 'work',
        }),
        await sock.ask({
          type: 'fleetDiffRequest',
          requestId: rid(16),
          machine: 'danh1',
          path: '/data/home/api',
        }),
        await sock.ask({
          type: 'fleetDiffRequest',
          requestId: rid(17),
          machine: 'danh1',
          path: '/etc',
        }),
      ];
      expect(replies[0]).toEqual([
        { type: 'fleetCommandResult', requestId: rid(6), ok: true, code: 'success' },
      ]);
      same('cloud commands', [norm(world, replies), norm(world, instaboxCalls(world, mark))]);
    }, 60_000);

    it('TC-CONF-FLEET-05 a diff comment goes only to a fresh, reported session', async () => {
      const mark = callCount(world);
      const comment = {
        type: 'fleetCloudCommentSend',
        machine: 'danh1',
        path: '/data/home/api',
        branch: 'feat/a',
        session: 'work',
        file: 'src/a.ts',
        line: 3,
        snippet: 'const a = 1;',
        content: 'Rename this',
      };
      const replies = [
        await sock.ask({ ...comment, requestId: rid(18) }),
        await sock.ask({ ...comment, requestId: rid(19), session: 'other' }),
        await sock.ask({ ...comment, requestId: rid(20), machine: 'danh2', branch: 'feat/c' }),
        await sock.ask({ ...comment, requestId: rid(21), line: 'x' }),
      ];
      same('comment', [replies, norm(world, instaboxCalls(world, mark))]);
    }, 60_000);

    it('TC-CONF-FLEET-06 hub commands: queue with the command key, refusals in the hub words, history', async () => {
      const before = world.hub.commands().length;
      const queued = await sock.ask({
        type: 'fleetCommandQueue',
        requestId: rid(22),
        machine: 'danh1',
        verb: 'snapshot-push',
        path: '/data/home/api',
      });
      const bad = await sock.ask({
        type: 'fleetCommandQueue',
        requestId: rid(23),
        machine: 'danh1',
        verb: 'rm -rf',
      });
      world.hub.setCommandOutcome({ refuse: { status: 409, error: 'machine busy' } });
      const refused = await sock.ask({
        type: 'fleetCommandQueue',
        requestId: rid(24),
        machine: 'danh1',
        verb: 'run-tests',
        branch: 'feat/a',
      });
      world.hub.setCommandOutcome({ state: 'success', detail: 'done' });
      const history = await sock.ask({ type: 'fleetCommandHistoryRequest', requestId: rid(25) });
      const commands = world.hub
        .commands()
        .slice(before)
        .map(({ target, verb, args, state }) => ({ target, verb, args, state }));
      const posts = world.hub.requests().filter((request) => request.method === 'POST');
      expect(posts.at(-1)).toMatchObject({ iss: 'board-command', role: 'command' });
      same('commands', [queued, bad, refused, commands, norm(world, history)]);
    }, 60_000);

    it('TC-CONF-FLEET-07 cleanup: the plan, refusals, and a junk checkout cleaned through the hub', async () => {
      const plan = await sock.ask({ type: 'fleetCleanupPlanRequest', requestId: rid(26) });
      const bad = await sock.ask({
        type: 'fleetCleanupStart',
        requestId: rid(27),
        staging: 'x',
        junk: [],
      });
      const stale = await sock.ask(
        {
          type: 'fleetCleanupStart',
          requestId: rid(28),
          staging: [{ machine: 'danh1', path: '/data/home/gone', branch: 'feat/x' }],
          junk: [],
        },
        (reply) => reply.type === 'fleetCleanupDone',
      );
      const before = world.hub.commands().length;
      const cleaned = await sock.ask(
        {
          type: 'fleetCleanupStart',
          requestId: rid(29),
          staging: [],
          junk: [{ machine: 'danh1', path: '/data/home/api-old' }],
        },
        (reply) => reply.type === 'fleetCleanupDone',
      );
      const commands = world.hub
        .commands()
        .slice(before)
        .map(({ target, verb, args }) => ({ target, verb, args }));
      expect(cleaned.at(-1)).toMatchObject({ type: 'fleetCleanupDone', ok: true, cleaned: 1 });
      same('cleanup', [plan, bad, stale, cleaned, commands]);
    }, 60_000);

    it('TC-CONF-FLEET-08 branch actions: bad input and a checkout the ledger does not list', async () => {
      const replies = [
        await sock.ask({
          type: 'fleetBranchAction',
          requestId: rid(30),
          action: 'merge',
          checkout: 'C:/x',
          branch: 'b',
        }),
        await sock.ask({
          type: 'fleetBranchAction',
          requestId: rid(31),
          action: 'push',
          checkout: 'C:/x',
          branch: 'b',
        }),
      ];
      same('branch actions', replies);
    }, 60_000);

    it('TC-CONF-FLEET-09 a cloud terminal opens in the terminal manager before its reply; none without one', async () => {
      const mark = callCount(world);
      const [opened] = await sock.ask({
        type: 'fleetTerminalOpen',
        requestId: rid(32),
        machine: 'danh1',
        session: 'work',
      });
      const terminalId = opened.terminalId as number;
      expect(opened).toEqual({ type: 'fleetTerminalOpened', requestId: rid(32), terminalId });
      const open = under.opened.find((entry) => entry.id === terminalId);
      expect(open).toBeDefined();
      expect(open!.at).toBeLessThanOrEqual(sock.at[sock.inbox.indexOf(opened)]);
      expect(under.ptyManager.has(terminalId)).toBe(true);
      const [again] = await sock.ask({
        type: 'fleetTerminalOpen',
        requestId: rid(33),
        machine: 'danh1',
        session: 'work',
      });
      const noPty = { ...under, ptyManager: { ...under.ptyManager, isAvailable: () => false } };
      const [unavailable] = await socket(noPty, 'sock-nopty').ask({
        type: 'fleetTerminalOpen',
        requestId: rid(34),
        machine: 'danh1',
        session: 'work',
      });
      same('terminal', [
        opened,
        again,
        unavailable,
        instaboxCalls(world, mark).filter((call) => !call.includes('"ssh"')),
      ]);
    }, 60_000);

    it('TC-CONF-FLEET-10 the agent route: guard risk counts and branch collisions', async () => {
      const counts = await under.seam.guardRiskCounts();
      expect(counts).toEqual({ red: 1, yellow: 1 });
      const collisions = await under.seam.branchCollisions();
      same('agent route', [counts, collisions]);
    });

    it('TC-CONF-FLEET-11 uploadImage through the board cloud control; a bad name is a CloudControlError', async () => {
      const mark = callCount(world);
      const cloud = under.seam.cloud();
      const saved = await cloud.uploadImage(
        'danh1',
        'shot.png',
        Buffer.from('png').toString('base64'),
      );
      const bad = await cloud
        .uploadImage('danh1', '../x.png', 'cG5n')
        .catch((error: unknown) => error);
      // Node's class comes from its own module copy (`vi.resetModules`): the class name says it.
      expect((bad as Error).constructor.name).toBe(CloudControlError.name);
      same('upload', [saved, (bad as CloudControlError).code, instaboxCalls(world, mark)]);
    }, 60_000);

    it('TC-CONF-FLEET-12 the local guard: a scan at start, its risks in the counts and the snapshot', async () => {
      const scanner = under.seam.localGuardScanner(world.guardScript, [world.root]);
      scanner.start();
      await vi.waitFor(() => expect(scanner.snapshot()).not.toBeNull(), { timeout: 20_000 });
      const counts = await under.seam.guardRiskCounts();
      expect(counts).toEqual({ red: 2, yellow: 2 });
      const runs = fs
        .readFileSync(path.join(world.state, 'guard-runs.jsonl'), 'utf8')
        .split('\n')
        .filter(Boolean)
        .map((line) => JSON.parse(line) as string[]);
      scanner.stop();
      // As Node's scanner, a stopped one still answers its last report.
      same('local guard', [scanner.snapshot(), counts, norm(world, runs)]);
    }, 60_000);

    it.runIf(!implementation.reference)(
      'TC-CONF-FLEET-13 a reply sent while the pipe is down arrives once after the reconnect',
      async () => {
        const client = implementation.client!();
        const before = sock.inbox.length;
        expect(
          sock.claims({
            type: 'fleetTaskCreate',
            requestId: rid(40),
            machine: 'danh1',
            repo: 'api',
            slug: 'slow-c',
            prompt: 'Slow task',
            engine: 'claude',
          }),
        ).toBe(true);
        // The handle is admitted, then the pipe drops before the slow answer (2.5 s) and comes
        // back after it.
        await new Promise((resolve) => setTimeout(resolve, 500));
        await blink(client, undefined, 4_000);
        await vi.waitFor(
          () =>
            expect(sock.inbox.slice(before).some((reply) => reply.requestId === rid(40))).toBe(
              true,
            ),
          { timeout: 30_000, interval: 25 },
        );
        await new Promise((resolve) => setTimeout(resolve, 500));
        expect(sock.inbox.slice(before).filter((reply) => reply.requestId === rid(40))).toEqual([
          { type: 'fleetTaskCreated', requestId: rid(40), machine: 'danh1', session: 'slow-c' },
        ]);
      },
      60_000,
    );

    it.runIf(!implementation.reference)(
      'TC-CONF-FLEET-17 a handle lost with the pipe right after it was written: the reply sent while the pipe was down arrives once',
      async () => {
        const client = implementation.client!();
        const internals = client as unknown as {
          reconnectDelay: number;
          socket: (net.Socket & { write: net.Socket['write'] }) | null;
        };
        const socket = internals.socket!;
        const write = socket.write.bind(socket) as (chunk: string, done?: () => void) => boolean;
        // The pipe drops once the handle is on its way: Rust runs it, its admission is lost.
        socket.write = ((chunk: string) => {
          if (!chunk.includes('"method":"fleet.handle"')) return write(chunk);
          socket.write = write as never;
          return write(chunk, () => socket.destroy());
        }) as never;
        const resynced = new Promise<void>((resolve) => {
          const off = client.onResync(() => {
            off();
            resolve();
          });
        });
        internals.reconnectDelay = 4_000;
        const mark = callCount(world);
        const before = sock.inbox.length;
        expect(
          sock.claims({
            type: 'fleetTaskCreate',
            requestId: rid(45),
            machine: 'danh1',
            repo: 'api',
            slug: 'slow-c',
            prompt: 'Slow task',
            engine: 'claude',
          }),
        ).toBe(true);
        const slow = () => instaboxCalls(world, mark).filter((call) => call.includes('slow-c'));
        // Rust got the first handle: the task runs while the pipe is still down.
        await vi.waitFor(() => expect(slow()).toHaveLength(1), { timeout: 15_000 });
        expect(client.connected).toBe(false);
        await resynced;
        const replies = () =>
          sock.inbox.slice(before).filter((reply) => reply.requestId === rid(45));
        await vi.waitFor(() => expect(replies().length).toBeGreaterThan(0), {
          timeout: 30_000,
          interval: 25,
        });
        await new Promise((resolve) => setTimeout(resolve, 500));
        expect(replies()).toEqual([
          { type: 'fleetTaskCreated', requestId: rid(45), machine: 'danh1', session: 'slow-c' },
        ]);
        expect(slow()).toHaveLength(1);
      },
      60_000,
    );

    it.runIf(!implementation.reference)(
      'TC-CONF-FLEET-18 a handle has no deadline: it fails only when the pipe is lost',
      async () => {
        const client = implementation.client!();
        const spy = vi.spyOn(client, 'call');
        try {
          await sock.ask(
            { type: 'fleetCommandHistoryRequest', requestId: rid(46) },
            (reply) => reply.requestId === rid(46),
          );
          const handle = spy.mock.calls.find(([method]) => method === 'fleet.handle');
          expect(handle?.[2]).toBeNull();
        } finally {
          spy.mockRestore();
        }
      },
      60_000,
    );

    it.runIf(!implementation.reference)(
      'TC-CONF-FLEET-16 a cloud terminal whose ssh ended opens again: a new ssh and a new terminal.opened',
      async () => {
        const client = implementation.client!();
        const open = async (n: number) => {
          const mine = (reply: Reply) => reply.requestId === rid(n);
          const replies = await sock.ask(
            { type: 'fleetTerminalOpen', requestId: rid(n), machine: 'danh1', session: 'brief' },
            mine,
          );
          return replies.find(mine)!;
        };
        const first = await open(43);
        const id = first.terminalId as number;
        await vi.waitFor(
          async () => {
            const list = await client.call<{ exited: { id: number }[] }>('terminal.list');
            expect(list.exited.some((entry) => entry.id === id)).toBe(true);
          },
          { timeout: 20_000 },
        );
        const again = await open(44);
        expect(again).toMatchObject({ type: 'fleetTerminalOpened', requestId: rid(44) });
        const announced = under.opened.filter((entry) => entry.id === again.terminalId);
        expect(announced).toHaveLength(again.terminalId === id ? 2 : 1);
        // The second ssh logs once its process has started.
        await vi.waitFor(() => expect(sshCalls(world, 'brief')).toBe(2), { timeout: 20_000 });
      },
      60_000,
    );

    it.runIf(!implementation.reference)(
      'TC-CONF-FLEET-14 the local guard scans again after a same-client reconnect; a stop lost with the pipe is sent at the resync',
      async () => {
        const client = implementation.client!();
        const scanner = under.seam.localGuardScanner(world.guardScript, [world.root]);
        scanner.start();
        await vi.waitFor(() => expect(guardRuns(world)).toBeGreaterThan(0), { timeout: 20_000 });
        const runs = guardRuns(world);
        await blink(client);
        await vi.waitFor(() => expect(guardRuns(world)).toBeGreaterThan(runs), { timeout: 20_000 });
        await blink(client, () => scanner.stop());
        await vi.waitFor(
          async () =>
            expect(await client.call<{ report: unknown }>('fleet.localGuard')).toEqual({
              report: null,
            }),
          { timeout: 20_000 },
        );
        // As Node's scanner, a stopped one still answers its last report.
        expect(scanner.snapshot()).not.toBeNull();
      },
      60_000,
    );
  });
}

const BLINK_MS = 1_000;

/** Drops the client's pipe, runs `during` while it is down, resolves after the resync. */
async function blink(
  client: RustRpcClient,
  during: () => void = () => undefined,
  downMs = BLINK_MS,
): Promise<void> {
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
  internals.reconnectDelay = downMs;
  internals.socket?.destroy();
  await vi.waitFor(() => expect(client.connected).toBe(false), { timeout: 15_000 });
  during();
  await resynced;
}

/** The `instabox ssh` calls that attach to tmux session `session`. */
function sshCalls(world: FleetWorld, session: string): number {
  const file = path.join(world.state, 'instabox-calls.jsonl');
  if (!fs.existsSync(file)) return 0;
  return fs
    .readFileSync(file, 'utf8')
    .split('\n')
    .filter(Boolean)
    .map((line) => (JSON.parse(line) as { args: string[] }).args)
    .filter((args) => args[0] === 'ssh' && args.at(-1) === session).length;
}

function guardRuns(world: FleetWorld): number {
  const file = path.join(world.state, 'guard-runs.jsonl');
  return fs.existsSync(file) ? fs.readFileSync(file, 'utf8').split('\n').filter(Boolean).length : 0;
}

function nodeImplementation(): FleetImplementation {
  let restore: (() => void) | undefined;
  let dispose: (() => void) | undefined;
  return {
    name: 'node',
    reference: true,
    start: async (world) => {
      restore = applyEnv(world);
      vi.resetModules();
      const handler = await vi.importActual<typeof import('../../src/fleet/handler.js')>(
        '../../src/fleet/handler.js',
      );
      const guards = await vi.importActual<typeof import('../../src/fleet/localGuard.js')>(
        '../../src/fleet/localGuard.js',
      );
      const runtime = await vi.importActual<typeof import('../../src/ledger/ledgerRuntime.js')>(
        '../../src/ledger/ledgerRuntime.js',
      );
      const ledger = runtime.createLedgerService();
      const opened: FleetUnderTest['opened'] = [];
      const ids = new Set<number>();
      const ptyManager = {
        isAvailable: () => true,
        has: (id: number) => ids.has(id),
        create: (options: { agentId: number }) => {
          ids.add(options.agentId);
          opened.push({ id: options.agentId, at: performance.now() });
          return {};
        },
      } as unknown as PtySessionManagerPort;
      let scanner: { snapshot(): unknown } | null = null;
      const getLocalGuard = () => (scanner?.snapshot() ?? null) as never;
      dispose = () => {
        handler.sharedCloudControl().dispose();
        ledger.dispose();
      };
      const seam: FleetSeam = {
        handle: (msg, send, context) =>
          handler.handleFleetMessage(msg, send, { ...context, ledger, getLocalGuard }),
        socketClosed: () => undefined,
        guardRiskCounts: () => handler.getFleetGuardRiskCounts(getLocalGuard),
        branchCollisions: () => handler.getFleetBranchCollisionStatus(ledger),
        cloud: () => handler.sharedCloudControl(),
        localGuard: getLocalGuard,
        localGuardScanner: (script, roots) => {
          const created = new guards.LocalGuardScanner(script, roots);
          scanner = created;
          return created;
        },
      };
      return { seam, ptyManager, opened };
    },
    stop: async () => {
      dispose?.();
      restore?.();
      restore = undefined;
    },
  };
}

/** `startServe` for the fleet slice, its client reconnected as Node generation 1. */
async function startFleetServe(env: NodeJS.ProcessEnv): Promise<RustServe> {
  const rust = await startServe(env, 'ledger,terminal,fleet');
  rust.client.close();
  const client = await RustRpcClient.connect({
    endpoint: rust.endpoint,
    secret: rust.secret,
    generation: 1,
  });
  return { ...rust, client };
}

function rustImplementation(): FleetImplementation {
  let rust: RustServe | undefined;
  let ptyManager: PtySessionManagerPort | undefined;
  return {
    name: 'stub + Rust',
    reference: false,
    start: async (world) => {
      rust = await startFleetServe(world.env);
      const opened: FleetUnderTest['opened'] = [];
      rust.client.onNotification('terminal.opened', (params) => {
        opened.push({ id: (params as { id: number }).id, at: performance.now() });
      });
      ptyManager = (rustTerminal as NonNullable<typeof rustTerminal>)(rust.client);
      const seam = (rustFleet as NonNullable<typeof rustFleet>)(rust.client);
      return { seam, ptyManager, opened };
    },
    client: () => (rust as RustServe).client,
    stop: async () => {
      // As the host at a Node exit: the cloud terminals and port-forwards of the generation end.
      await ptyManager?.disposeAll();
      await rust?.client.call('serve.closeGeneration', [1]).catch(() => undefined);
      await stopServe(rust);
      rust = undefined;
    },
  };
}

describe.skipIf(!hasRust)('fleet stub + rust: the end of a Node generation', () => {
  it('TC-CONF-FLEET-15 after its generation closed, or without one, a frame is refused and runs nothing', async () => {
    const world = await createWorld();
    configure(world);
    const rust = await startServe(world.env, 'ledger,terminal,fleet');
    try {
      const handle = (callId: string) => ({
        callId,
        socketId: 'sock-gen',
        msg: { type: 'fleetMachineWake', requestId: rid(50), machine: 'danh1' },
        terminal: false,
      });
      // The first connection names no Node generation.
      const anonymous = await rust.client
        .call('fleet.handle', handle('c-0'))
        .catch((error: unknown) => error);
      expect((anonymous as RustRpcError).code).toBe('not_connected');
      rust.client.close();
      const old = await RustRpcClient.connect({
        endpoint: rust.endpoint,
        secret: rust.secret,
        generation: 7,
      });
      await old.call('fleet.localGuardStart', {
        scriptPath: world.guardScript,
        node: process.execPath,
        roots: [world.root],
      });
      await vi.waitFor(() => expect(guardRuns(world)).toBe(1), { timeout: 20_000 });
      await old.call('serve.closeGeneration', [7]);
      const mark = callCount(world);
      const late = await old.call('fleet.handle', handle('c-1')).catch((error: unknown) => error);
      expect((late as RustRpcError).code).toBe('not_connected');
      await new Promise((resolve) => setTimeout(resolve, 500));
      expect(callCount(world)).toBe(mark);
      old.close();
    } finally {
      await stopServe(rust);
      await world.hub.close();
      fs.rmSync(world.root, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
    }
  }, 60_000);
});

describe.skipIf(!hasRust)('fleet files: Node and Rust', () => {
  const PUBLIC_KEY = /-----BEGIN PUBLIC KEY-----[\s\S]+?-----END PUBLIC KEY-----\n?/;

  it('TC-FLEET-FILES-01 each reads the command key the other created, owner-only, no temp file left', async () => {
    const world = await createWorld();
    configure(world);
    const keyFile = path.join(world.home, '.pixel-agents', 'fleet-command-key.pem');
    fs.rmSync(keyFile);
    world.hub.setKey('board-command', null);
    const rust = await startFleetServe(world.env);
    const restore = applyEnv(world);
    try {
      const seam = (rustFleet as NonNullable<typeof rustFleet>)(rust.client);
      const ptyManager = { isAvailable: () => false } as unknown as PtySessionManagerPort;
      const sock = socket({ seam, ptyManager, opened: [] }, 'sock-files');
      const { createFleetCommandService } = await vi.importActual<
        typeof import('../../src/fleet/commandQueue.js')
      >('../../src/fleet/commandQueue.js');
      const node = createFleetCommandService({ log: () => undefined });
      const queue = { machine: 'danh1', verb: 'snapshot-push' as const, path: '/data/home/api' };
      const rustQueue = (n: number) =>
        sock.ask({ type: 'fleetCommandQueue', requestId: rid(n), ...queue });

      // Rust creates the key: its refusal names the public key, which the hub then learns.
      const [created] = await rustQueue(60);
      const rustKey = PUBLIC_KEY.exec(String(created.reason))?.[0];
      expect(rustKey).toBeDefined();
      world.hub.setKey('board-command', rustKey!);
      const before = world.hub.commands().length;
      await expect(node.queue(queue)).resolves.toMatchObject({ id: expect.any(String) });
      expect(world.hub.commands()).toHaveLength(before + 1);

      // Node creates the next key: Rust signs with it.
      fs.rmSync(keyFile);
      world.hub.setKey('board-command', null);
      const refusal = (await node.queue(queue).catch((error: unknown) => error)) as Error;
      const nodeKey = PUBLIC_KEY.exec(refusal.message)?.[0];
      expect(nodeKey).toBeDefined();
      world.hub.setKey('board-command', nodeKey!);
      const [queued] = await rustQueue(61);
      expect(queued).toMatchObject({ type: 'fleetCommandResult', ok: true });
      expect(world.hub.commands()).toHaveLength(before + 2);

      expect(fs.readdirSync(path.dirname(keyFile)).filter((name) => name.includes('.tmp'))).toEqual(
        [],
      );
      if (process.platform !== 'win32') expect(fs.statSync(keyFile).mode & 0o777).toBe(0o600);
    } finally {
      restore();
      await rust.client.call('serve.closeGeneration', [1]).catch(() => undefined);
      await stopServe(rust);
      await world.hub.close();
      fs.rmSync(world.root, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
    }
  }, 60_000);
});

const reference = new Map<string, unknown>();

fleetConformance(nodeImplementation());
if (hasRust) fleetConformance(rustImplementation());
