/**
 * TC-CONTRACT-LEDGER-01: the Cây git ledger (server/src/ledger/) over an
 * activity.db fixture in the temp home and a fake python for who.py. Every
 * row is made up here; the database is opened read-only by the board.
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import { connect, expectReplies, type WsConn } from '../src/client.js';
import { type Board, launch, type LaunchOptions } from '../src/launch.js';
import { type Exchange, readGolden, record, writeGolden } from '../src/record.js';

const GOLDEN = fileURLToPath(new URL('../golden/ledger/requests.jsonl', import.meta.url));
const rid = (n: number) => `00000000-0000-4000-8000-0000000004${n.toString().padStart(2, '0')}`;
const SESSION_A = 'fake-session-aaaa0001';
const SESSION_B = 'fake-session-bbbb0002';

const EXCHANGES: Exchange[] = [
  { send: { type: 'ledgerViewRequest', requestId: rid(1) } },
  { send: { type: 'ledgerTimelineRequest', requestId: rid(2), windowMinutes: 60 } },
  { send: { type: 'ledgerTimelineRequest', requestId: rid(3), windowMinutes: 7 } },
  { send: { type: 'ledgerCoordinationRequest', requestId: rid(4) } },
  { send: { type: 'ledgerFileHistoryRequest', requestId: rid(5), path: 'src/fake.ts' } },
  {
    send: { type: 'ledgerSendMessage', requestId: rid(6), sessionId: SESSION_A, text: 'fake note' },
  },
];

/**
 * Local `YYYY-MM-DD HH:MM:SS`, as the activity ledger writes it. Times sit half
 * a minute inside their timeline bucket, so the bucket index holds however
 * many seconds pass between seeding and asking.
 */
function ledgerTime(minutesAgo: number): string {
  const d = new Date(Date.now() - minutesAgo * 60_000);
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

function writeActivityDb(home: string): void {
  const dir = path.join(home, '.omp', 'agent');
  fs.mkdirSync(dir, { recursive: true });
  const db = new DatabaseSync(path.join(dir, 'activity.db'));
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
  session.run(
    SESSION_A,
    null,
    '/fake/repo',
    'main',
    'fake-agent-a',
    null,
    null,
    ledgerTime(30),
    ledgerTime(1),
    null,
    'working',
    ledgerTime(1),
  );
  session.run(
    SESSION_B,
    null,
    '/fake/repo',
    'main',
    'fake-agent-b',
    null,
    null,
    ledgerTime(50),
    ledgerTime(40),
    ledgerTime(40),
    'ended',
    null,
  );
  const event = db.prepare('INSERT INTO events VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)');
  event.run(
    1,
    ledgerTime(20.5),
    SESSION_A,
    'edit',
    'edit',
    '/fake/repo/src/fake.ts',
    'src/fake.ts',
    null,
    null,
    0,
    'fake-branch',
    'fake intent',
  );
  event.run(
    2,
    ledgerTime(45.5),
    SESSION_B,
    'read',
    'read',
    '/fake/repo/README.md',
    'README.md',
    null,
    null,
    0,
    'main',
    null,
  );
  db.prepare('INSERT INTO notices VALUES (?, ?, ?, ?, ?, ?, ?)').run(
    1,
    ledgerTime(10),
    SESSION_A,
    SESSION_B,
    'msg:fake',
    'fake message',
    0,
  );
  db.close();
  // who.py is never run (the fake python answers for it), but the ledger looks for it.
  fs.mkdirSync(path.join(home, '.omp', 'scripts'), { recursive: true });
  fs.writeFileSync(path.join(home, '.omp', 'scripts', 'who.py'), '# contract stand-in\n');
}

const LAUNCH: LaunchOptions = { fakes: ['python'], setup: ({ home }) => writeActivityDb(home) };

let board: Board;
let conn: WsConn;
async function start(): Promise<void> {
  board = await launch(LAUNCH);
  conn = await connect(board);
}
async function stop(): Promise<void> {
  conn?.close();
  await board?.stop();
}
beforeAll(start);
afterAll(stop);

describe('TC-CONTRACT-LEDGER-01 ledger requests against an activity.db fixture', () => {
  it('replies match the golden recorded from the Node board', async () => {
    if (process.env.CONTRACT_RECORD === '1') {
      writeGolden(GOLDEN, await record(conn, EXCHANGES, board));
      await stop();
      await start();
    }
    const golden = readGolden(GOLDEN);
    expect(golden.map((line) => line.send)).toEqual(EXCHANGES.map((e) => e.send));
    expect(await expectReplies(conn, golden, board)).toEqual([]);
  });

  it('who.py got the message through the fake python', () => {
    // The board's local git guard also runs `who.py prune --yes` after its first (empty) scan.
    const who = board
      .fakes!.calls('python')
      .filter((call) => call.args[0].endsWith('who.py') && call.args[1] !== 'prune');
    expect(who.map((call) => call.args.slice(1))).toEqual([['send', SESSION_A, 'fake note']]);
  });
});
