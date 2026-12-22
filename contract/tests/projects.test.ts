/**
 * TC-CONTRACT-PROJ-01..03 (task 3.6): the Project tree end to end against a real git repo (bare
 * origin, a linked worktree with commits and dirty files), a fake herdr with one agent pane and an
 * activity.db with live and ended sessions, all under the board's temp home. Git runs with an
 * empty global config. Paths, times and ids are normalized away.
 * TC-CONTRACT-PROJ-ATTACHED-01 runs only with \`projects\` listed.
 */
import { execFileSync } from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import { FakeHerdr } from '../fakes/fake-herdr.mjs';
import { connect, type GoldenLine, httpRequest, type Message, type WsConn } from '../src/client.js';
import { type Board, eventually, launch } from '../src/launch.js';
import { normalize, type NormalizeContext } from '../src/normalize.js';
import { readGolden, writeGolden } from '../src/record.js';

const GOLDEN_DIR = fileURLToPath(new URL('../golden/projects/', import.meta.url));
const REQUESTS = path.join(GOLDEN_DIR, 'requests.jsonl');
const SESSIONS = path.join(GOLDEN_DIR, 'agent-sessions.jsonl');
const RECORD = process.env.CONTRACT_RECORD === '1';
const WAIT_MS = 60_000;
const GIT_DATE = '2026-12-01T10:00:00+07:00';
const rid = (n: number) => `00000000-0000-4000-8000-0000000037${n.toString().padStart(2, '0')}`;

let root: string;
let app: string;
let feature: string;
let gitConfig: string;
let herdr: FakeHerdr;
let board: Board;
let conn: WsConn;

function write(file: string, content: string): void {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, content);
}

function slashed(raw: string): string {
  return raw.replace(/\\/g, '/');
}

function git(cwd: string, ...args: string[]): void {
  execFileSync('git', args, {
    cwd,
    windowsHide: true,
    env: {
      ...process.env,
      GIT_CONFIG_GLOBAL: gitConfig,
      GIT_CONFIG_NOSYSTEM: '1',
      GIT_AUTHOR_NAME: 'Contract',
      GIT_AUTHOR_EMAIL: 'contract@example.invalid',
      GIT_COMMITTER_NAME: 'Contract',
      GIT_COMMITTER_EMAIL: 'contract@example.invalid',
      GIT_AUTHOR_DATE: GIT_DATE,
      GIT_COMMITTER_DATE: GIT_DATE,
    },
  });
}

function ledgerTime(minutesAgo: number): string {
  const d = new Date(Date.now() - minutesAgo * 60_000);
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

function seedRepo(): void {
  const origin = path.join(root, 'origin.git');
  fs.mkdirSync(app, { recursive: true });
  write(gitConfig, '');
  git(root, 'init', '--bare', '--initial-branch=main', origin);
  git(app, 'init', '--initial-branch=main');
  write(path.join(app, 'README.md'), '# app\n');
  write(path.join(app, 'a.txt'), 'one\ntwo\nthree\n');
  git(app, 'add', '.');
  git(app, 'commit', '-m', 'init');
  git(app, 'remote', 'add', 'origin', origin);
  git(app, 'push', '-q', 'origin', 'main');
  git(app, 'worktree', 'add', '-q', '-b', 'feat/x', feature);
  write(path.join(feature, 'a.txt'), 'one\nTWO\nthree\n');
  git(feature, 'commit', '-q', '-am', 'feat x');
  write(path.join(feature, 'a.txt'), 'one\nTWO\nthree\nfour\n');
  write(path.join(feature, 'new.txt'), 'mới\n');
}

function seedHome(home: string): void {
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
            children: [{ id: 'f-app', type: 'folder', path: app, name: 'app' }],
          },
          { id: 'p-beta', name: 'Beta', color: 'var(--company-project-1)', order: 1, children: [] },
        ],
      },
      null,
      2,
    ),
  );
  const dbFile = path.join(home, '.omp', 'agent', 'activity.db');
  fs.mkdirSync(path.dirname(dbFile), { recursive: true });
  const db = new DatabaseSync(dbFile);
  db.exec('PRAGMA busy_timeout = 5000');
  db.exec(`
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
  `);
  const session = db.prepare('INSERT INTO sessions VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)');
  // One reading of the clock for both live sessions: the route lists them by heartbeat, newest
  // first, and a second ticking between two readings put Feature before Main. Now, not earlier: a
  // process started after its session was last seen is not that session's.
  const seen = ledgerTime(0);
  session.run(
    'sess-live-0001',
    process.pid,
    slashed(app),
    'main',
    'Main',
    null,
    null,
    ledgerTime(30),
    seen,
    null,
    'working',
    seen,
  );
  session.run(
    'sess-feat-0002',
    process.pid,
    slashed(feature),
    'omp',
    'Feature',
    null,
    null,
    ledgerTime(20),
    seen,
    null,
    'idle',
    seen,
  );
  session.run(
    'sess-ended-0003',
    null,
    slashed(app),
    'main',
    'Ended',
    null,
    null,
    ledgerTime(120),
    ledgerTime(60),
    ledgerTime(60),
    'ended',
    ledgerTime(60),
  );
  db.close();
}

function context(): NormalizeContext {
  return { home: board.home, workspace: board.workspace, port: board.port };
}

/** Root paths read the same on every run (the repo lives beside the board's home). */
function pin<T>(value: T): T {
  let text = JSON.stringify(value);
  for (const spelling of new Set([root, slashed(root), root.replace(/\\/g, '\\\\')]))
    text = text.split(spelling).join('<root>');
  return JSON.parse(text.replace(/<root>\\\\/g, '<root>/').replace(/\\\\/g, '/')) as T;
}

const isFull = (reply: Message) => reply.type === 'projectTreeSnapshot' && reply.partial !== true;

/** One request and its replies up to the one \`last\` accepts; partial trees left out (timing). */
async function exchange(
  send: Message,
  last: (reply: Message) => boolean = () => true,
): Promise<GoldenLine> {
  const from = conn.messages.length;
  conn.send(send);
  const mine = () => conn.messages.slice(from).filter((m) => m.requestId === send.requestId);
  await eventually(() => mine().some(last), WAIT_MS);
  const replies = mine();
  const upTo = replies
    .slice(0, replies.findIndex(last) + 1)
    .filter((reply) => !(reply.type === 'projectTreeSnapshot' && reply.partial === true));
  return {
    send: pin(normalize(send, { ...context(), keep: [String(send.requestId)] }) as Message),
    replies: pin(normalize(upTo, { ...context(), keep: [String(send.requestId)] }) as unknown[]),
  };
}

beforeAll(async () => {
  root = fs.realpathSync.native(fs.mkdtempSync(path.join(os.tmpdir(), 'pxl-contract-projects-')));
  app = path.join(root, 'work', 'app');
  feature = path.join(root, 'work', 'app.worktrees', 'feat-x');
  gitConfig = path.join(root, 'gitconfig');
  seedRepo();
  herdr = new FakeHerdr();
  herdr.reply('agent.list', () => ({
    agents: [
      {
        pane_id: 'w1:p1',
        workspace_id: 'w1',
        agent: 'claude',
        agent_status: 'idle',
        name: 'claude-review',
        terminal_title: 'claude-review',
        terminal_title_stripped: 'claude-review',
        cwd: slashed(feature),
        focused: false,
      },
    ],
  }));
  herdr.reply('workspace.list', () => ({
    type: 'workspace_list',
    workspaces: [{ workspace_id: 'w1', label: 'work', focused: true }],
  }));
  await herdr.listen();
  board = await launch({
    env: {
      HERDR_SOCKET_PATH: herdr.endpoint,
      GIT_CONFIG_GLOBAL: gitConfig,
      GIT_CONFIG_NOSYSTEM: '1',
    },
    setup: ({ home }) => seedHome(home),
  });
  conn = await connect(board);
  // The tree shows herdr's pane once the board's link has read the roster.
  await eventually(() => herdr.requestsTo('agent.list').length > 0, WAIT_MS);
}, 120_000);

afterAll(async () => {
  conn?.close();
  await board?.stop();
  await herdr?.close();
  try {
    fs.rmSync(root, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
  } catch {
    // A just-killed process can keep a file locked on Windows; the OS temp cleanup takes it.
  }
});

describe('TC-CONTRACT-PROJ-01 the Project tree and its commands', () => {
  it('tree, node commands, settings, git reads and sessions match the golden recorded from the Node board', async () => {
    let tree: GoldenLine | undefined;
    // The first tree may come before herdr's pane is in; the golden waits for it.
    await eventually(async () => {
      await new Promise((resolve) => setTimeout(resolve, 3_100));
      tree = await exchange({ type: 'projectTreeRequest', requestId: rid(1) }, isFull);
      return JSON.stringify(tree.replies).includes('w1:p1');
    }, WAIT_MS);
    const result = (reply: Message) => reply.type === 'projectCommandResult';
    const lines = [
      tree as GoldenLine,
      await exchange(
        {
          type: 'projectNodeCreate',
          requestId: rid(2),
          kind: 'group',
          parentId: 'p-beta',
          name: 'Nhóm',
        },
        isFull,
      ),
      await exchange(
        { type: 'projectNodeUpdate', requestId: rid(3), nodeId: 'p-beta', name: 'Beta mới' },
        isFull,
      ),
      await exchange(
        { type: 'projectNodeUpdate', requestId: rid(4), nodeId: 'missing', name: 'x' },
        result,
      ),
      await exchange({ type: 'projectSettingsRequest', requestId: rid(5), nodeId: 'p-alpha' }),
      await exchange({
        type: 'projectDiffRequest',
        requestId: rid(6),
        checkout: feature,
        scope: 'uncommitted',
        sha: '',
      }),
      await exchange({
        type: 'projectMergePreviewRequest',
        requestId: rid(7),
        repo: app,
        branchA: 'main',
        branchB: 'feat/x',
      }),
      await exchange({
        type: 'projectBranchCompareRequest',
        requestId: rid(8),
        repo: app,
        branchA: 'main',
        branchB: 'feat/x',
      }),
      await exchange({ type: 'projectStoppedRequest', requestId: rid(9), limit: 10 }),
      await exchange({
        type: 'projectComment',
        requestId: rid(10),
        checkout: feature,
        file: 'a.txt',
        line: 2,
        snippet: 'TWO',
        content: '  ',
        receivingSessionId: 'sess-feat-0002',
      }),
    ];
    if (RECORD) writeGolden(REQUESTS, lines);
    expect(lines).toEqual(readGolden(REQUESTS));
  }, 180_000);
});

describe('TC-CONTRACT-PROJ-02 a read-only socket', () => {
  it('is refused before anything runs', async () => {
    const readOnly = await connect(board, { token: null });
    const from = readOnly.messages.length;
    readOnly.send({ type: 'projectNodeCreate', requestId: rid(20), kind: 'project', name: 'x' });
    await eventually(
      () => readOnly.messages.slice(from).some((m) => m.requestId === rid(20)),
      WAIT_MS,
    );
    const replies = readOnly.messages.slice(from).filter((m) => m.requestId === rid(20));
    readOnly.close();
    expect(normalize(replies, { keep: [rid(20)] })).toEqual([
      {
        type: 'projectCommandResult',
        requestId: rid(20),
        command: 'create',
        ok: false,
        reason: 'Chỉ kết nối được cấp quyền mới được quản lý Project.',
      },
    ]);
  });
});

describe("TC-CONTRACT-PROJ-03 the agent route's sessions", () => {
  it('come from the Project tree without its git scan', async () => {
    const response = await httpRequest(board, 'GET', '/api/agent/status', {
      authorization: `Bearer ${board.token}`,
    });
    const body = response.json as { sessions?: unknown[] };
    const lines: GoldenLine[] = [
      { send: { route: '/api/agent/status' }, replies: [pin(normalize(body.sessions, context()))] },
    ];
    if (RECORD) writeGolden(SESSIONS, lines);
    expect(lines).toEqual(readGolden(SESSIONS));
  }, 60_000);
});

// TC-CONTRACT-PROJ-ATTACHED-01 (task 3.6, §12b.1.6): with projects listed the tree must have been
// served by the Rust host, which prints its marker line on its own stdout.
describe.runIf(listedRustServices().has('projects'))('TC-CONTRACT-PROJ-ATTACHED-01', () => {
  it('with projects listed the host printed its attached line after a request', async () => {
    await exchange({ type: 'projectSettingsRequest', requestId: rid(40), nodeId: 'p-alpha' });
    await eventually(() => board.output().includes('pa-services: projects attached'), WAIT_MS);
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
