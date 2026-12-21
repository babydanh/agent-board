/**
 * TC-CONTRACT-FLEET-01..03 (task 3.5b): the Cloud tab end to end against a fake fleet hub (HTTPS on
 * loopback, EdDSA tokens checked as the real hub checks them) and the fake InstaBox CLI
 * (contract/fakes/fleet/). The hub's clock is fixed, so ages in the snapshot are pinned; loopback
 * ports and the stamps the board takes from its own clock are normalized away.
 * TC-CONTRACT-FLEET-ATTACHED-01 runs only with `fleet` listed.
 */
import { generateKeyPairSync } from 'node:crypto';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import { type FakeHub, startFakeHub } from '../fakes/fleet/hub.js';
import {
  collectReplies,
  connect,
  type GoldenLine,
  type Message,
  type WsConn,
} from '../src/client.js';
import { type Board, eventually, launch } from '../src/launch.js';
import { normalize, type NormalizeContext } from '../src/normalize.js';
import { readGolden, writeGolden } from '../src/record.js';

const GOLDEN_DIR = fileURLToPath(new URL('../golden/fleet/', import.meta.url));
const REQUESTS = path.join(GOLDEN_DIR, 'requests.jsonl');
const TERMINAL = path.join(GOLDEN_DIR, 'terminal.jsonl');
const FAKE_INSTABOX = fileURLToPath(new URL('../fakes/fleet/instabox.mjs', import.meta.url));
const RECORD = process.env.CONTRACT_RECORD === '1';
const WAIT_MS = 30_000;
const NOW = 1_800_000_000_000;
const rid = (n: number) => `00000000-0000-4000-8000-0000000007${n.toString().padStart(2, '0')}`;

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
    },
  ],
};

const INSTABOX_RULES = {
  rules: [
    { args: ['ls', '--json'], stdout: JSON.stringify([{ name: 'danh1', state: 'running' }]) },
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
  ],
};

let root: string;
let hub: FakeHub;
let board: Board;
let conn: WsConn;

function write(file: string, content: string): void {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, content);
}

function context(): NormalizeContext {
  return { home: board.home, workspace: board.workspace, port: board.port };
}

/** Loopback ports and the board's own clock (the hub's NOW stays) read the same on every run. */
function pin<T>(value: T): T {
  const text = JSON.stringify(value)
    .replace(/(?<![\d.])1[789]\d{11}(?![\d.])/g, (stamp) => (Number(stamp) === NOW ? stamp : '0'))
    .replace(/127\.0\.0\.1:\d+/g, '127.0.0.1:PORT');
  return JSON.parse(text) as T;
}

/**
 * One request and every reply it gets, up to the one `last` accepts; with `lastOnly` just that
 * one (how many snapshots come before it depends on what the board had cached).
 */
async function exchange(
  socket: WsConn,
  send: Message,
  last: (reply: Message) => boolean = () => true,
  lastOnly = false,
): Promise<GoldenLine> {
  const from = socket.messages.length;
  socket.send(send);
  const mine = () => socket.messages.slice(from).filter((m) => m.requestId === send.requestId);
  await eventually(() => mine().some(last), WAIT_MS);
  const keep = [String(send.requestId)];
  const replies = lastOnly ? mine().filter(last).slice(0, 1) : mine();
  return { send, replies: pin(normalize(replies, { ...context(), keep }) as unknown[]) };
}

const settled = (reply: Message) =>
  reply.type !== 'fleetSnapshot' || reply.branchAnalysisPending !== true;

/**
 * The board's local git guard scans once at start (about 2 s): the snapshot names it only after
 * that, so the golden waits for it instead of racing it.
 */
async function localGuardScanned(): Promise<void> {
  for (let n = 0; n < 30; n += 1) {
    const requestId = `00000000-0000-4000-8000-0000000009${n.toString().padStart(2, '0')}`;
    const from = conn.messages.length;
    conn.send({ type: 'fleetRequest', requestId });
    const mine = () => conn.messages.slice(from).filter((m) => m.requestId === requestId);
    await eventually(() => mine().some(settled), WAIT_MS);
    if (mine().some((reply) => reply.localGuard !== undefined)) return;
    await new Promise((resolve) => setTimeout(resolve, 500));
  }
  throw new Error('the local guard never scanned');
}

beforeAll(async () => {
  root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'pxl-contract-fleet-')));
  hub = await startFakeHub(path.join(root, 'hub'));
  hub.setFleet(FLEET);
  const read = generateKeyPairSync('ed25519');
  const command = generateKeyPairSync('ed25519');
  const pem = (key: typeof read.privateKey, type: 'pkcs8' | 'spki') =>
    key.export({ type, format: 'pem' }).toString();
  hub.setKey('board', pem(read.publicKey, 'spki'));
  hub.setKey('board-command', pem(command.publicKey, 'spki'));
  const state = path.join(root, 'state');
  write(path.join(state, 'instabox.json'), JSON.stringify(INSTABOX_RULES));
  const guardRoot = path.join(root, 'guard-root');
  fs.mkdirSync(guardRoot);
  board = await launch({
    env: {
      PIXEL_AGENTS_INSTABOX: FAKE_INSTABOX,
      PIXEL_AGENTS_NODE: process.execPath,
      FAKE_INSTABOX_STATE: state,
      NODE_EXTRA_CA_CERTS: hub.caFile,
      // The board's local git guard scans only an empty folder, never the operator's repos.
      PIXEL_AGENTS_GIT_GUARD_ROOTS: guardRoot,
    },
    setup: ({ home }) => {
      const dir = path.join(home, '.pixel-agents');
      write(path.join(dir, 'fleet-read-key.pem'), pem(read.privateKey, 'pkcs8'));
      write(path.join(dir, 'fleet-command-key.pem'), pem(command.privateKey, 'pkcs8'));
      write(
        path.join(dir, 'fleet.json'),
        JSON.stringify({ hub: hub.url, keyPath: 'fleet-read-key.pem' }),
      );
    },
  });
  conn = await connect(board);
}, 120_000);

afterAll(async () => {
  conn?.close();
  await board?.stop();
  await hub?.close();
  try {
    fs.rmSync(root, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
  } catch {
    // A just-killed fake can keep a file locked on Windows; the OS temp cleanup takes it.
  }
});

describe('TC-CONTRACT-FLEET-01 the Cloud tab over the fake hub and InstaBox', () => {
  it('snapshot, cloud commands, hub commands and refusals match the golden recorded from the Node board', async () => {
    await localGuardScanned();
    const lines = [
      await exchange(conn, { type: 'fleetRequest', requestId: rid(1) }, settled, true),
      await exchange(conn, { type: 'fleetMachineWake', requestId: rid(2), machine: 'danh1' }),
      await exchange(conn, { type: 'fleetMachineWake', requestId: rid(3), machine: 'bad name' }),
      await exchange(conn, {
        type: 'fleetTaskCreate',
        requestId: rid(4),
        machine: 'danh1',
        repo: 'api',
        slug: 'fix-b',
        prompt: 'Fix the bug',
        engine: 'claude',
      }),
      await exchange(conn, {
        type: 'fleetLavishDelete',
        requestId: rid(5),
        machine: 'danh1',
        key: 'plan',
      }),
      await exchange(conn, {
        type: 'fleetHistoryRequest',
        requestId: rid(6),
        machine: 'danh1',
        session: 'work',
      }),
      await exchange(conn, {
        type: 'fleetDiffRequest',
        requestId: rid(7),
        machine: 'danh1',
        path: '/data/home/api',
      }),
      await exchange(conn, {
        type: 'fleetDiffRequest',
        requestId: rid(8),
        machine: 'danh1',
        path: '/etc',
      }),
      await exchange(conn, {
        type: 'fleetCommandQueue',
        requestId: rid(9),
        machine: 'danh1',
        verb: 'snapshot-push',
        path: '/data/home/api',
      }),
      await exchange(conn, {
        type: 'fleetCommandQueue',
        requestId: rid(10),
        machine: 'danh1',
        verb: 'rm -rf',
      }),
      await exchange(conn, { type: 'fleetCommandHistoryRequest', requestId: rid(11) }),
      await exchange(conn, { type: 'fleetCleanupPlanRequest', requestId: rid(12) }),
      await exchange(conn, {
        type: 'fleetBranchAction',
        requestId: rid(13),
        action: 'push',
        checkout: 'C:/x',
        branch: 'b',
      }),
    ];
    if (RECORD) writeGolden(REQUESTS, lines);
    expect(lines).toEqual(readGolden(REQUESTS));
  }, 120_000);
});

describe('TC-CONTRACT-FLEET-02 a read-only socket', () => {
  it('is refused every fleet type with the read-only reason', async () => {
    const readOnly = await connect(board, { token: null });
    const replies = await collectReplies(readOnly, {
      send: { type: 'fleetTaskCreate', requestId: rid(20), machine: 'danh1' },
    });
    readOnly.close();
    expect(normalize(replies, { keep: [rid(20)] })).toEqual([
      {
        type: 'fleetCommandResult',
        requestId: rid(20),
        ok: false,
        code: 'forbidden',
        reason: 'Kết nối chỉ đọc không được phép xem Cloud.',
      },
    ]);
  });
});

describe('TC-CONTRACT-FLEET-03 a cloud terminal', () => {
  it('opens in the board PTY and its /terminal socket shows the session', async () => {
    const opened = await exchange(conn, {
      type: 'fleetTerminalOpen',
      requestId: rid(30),
      machine: 'danh1',
      session: 'work',
    });
    const terminalId = (conn.messages.find((m) => m.requestId === rid(30)) as Message).terminalId;
    const socket = await connect(board, { path: `/terminal/${String(terminalId)}` });
    const text = () =>
      socket.messages
        .filter((frame) => frame.type === 'replay' || frame.type === 'output')
        .map((frame) => String(frame.data))
        .join('');
    await eventually(() => text().includes('fake ssh'), WAIT_MS);
    // A replay serializes the screen, so the line may end in cursor moves (ESC [1B ESC [65D) where
    // live output ends in CR LF: which one comes depends on when the socket attached.
    const shown = /fake ssh [^\r\n\x1b]*/.exec(text())?.[0];
    socket.close();
    const lines: GoldenLine[] = [
      opened,
      { send: { attach: 'terminal' }, replies: [{ first: socket.messages[0]?.type, shown }] },
    ];
    if (RECORD) writeGolden(TERMINAL, lines);
    expect(lines).toEqual(readGolden(TERMINAL));
  }, 60_000);
});

// TC-CONTRACT-FLEET-ATTACHED-01 (task 3.5b, §12b.1.6): with fleet listed the Cloud tab must have
// been served by the Rust host, which prints its marker line on its own stdout.
describe.runIf(listedRustServices().has('fleet'))('TC-CONTRACT-FLEET-ATTACHED-01', () => {
  it('with fleet listed the host printed its attached line after a request', async () => {
    await exchange(conn, { type: 'fleetCommandHistoryRequest', requestId: rid(40) });
    await eventually(() => board.output().includes('pa-services: fleet attached'), WAIT_MS);
  }, 60_000);
});

function listedRustServices(): Set<string> {
  const raw = process.env.PIXEL_AGENTS_RUST_SERVICES ?? '';
  return new Set(
    raw
      .split(',')
      .map((name) => name.trim())
      .filter(Boolean),
  );
}
