/**
 * TC-CONTRACT-USAGE-01..02: the usage page reads (company/usagePage.ts) with a
 * fake omp (OMP_CLI_ENTRY), a stats.db fixture and Claude transcripts in the
 * temp home. All data is made up here; nothing comes from the operator.
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import { connect, expectReplies, type WsConn } from '../src/client.js';
import { OMP_FAKE_ENTRY } from '../src/fakes.js';
import { type Board, launch, type LaunchOptions } from '../src/launch.js';
import { type Exchange, readGolden, record, writeGolden } from '../src/record.js';

const GOLDEN = fileURLToPath(new URL('../golden/usage/reads.jsonl', import.meta.url));
const rid = (n: number) => `00000000-0000-4000-8000-0000000002${n.toString().padStart(2, '0')}`;

const EXCHANGES: Exchange[] = [
  { send: { type: 'usageLimitsRequest', requestId: rid(1), force: false } },
  { send: { type: 'usageHistoryRequest', requestId: rid(2), days: 7 } },
  { send: { type: 'usageStatsRequest', requestId: rid(3), range: 'all' } },
  { send: { type: 'usageClaudeRequest', requestId: rid(4), days: 7 } },
  { send: { type: 'usageStatsRequest', requestId: rid(5), range: 'forever' } },
  // Inside the 60 s window the second limits read is served from cache.
  { send: { type: 'usageLimitsRequest', requestId: rid(6), force: false } },
];

/** Noon UTC on fixed days, a week apart, so no time zone merges two of them. */
const BUCKETS = [Date.UTC(2026, 0, 5, 12), Date.UTC(2026, 0, 12, 12)];

const NUMERIC = [
  'requests',
  'failed',
  'input_tokens',
  'output_tokens',
  'cache_read_tokens',
  'cache_write_tokens',
  'total_tokens',
  'premium_requests',
  'cost_total',
  'cost_input',
  'cost_output',
  'cost_cache_read',
  'cost_cache_write',
  'unpriced',
  'cached_prompt_cost',
  'no_cache_input_cost',
  'duration_sum',
  'duration_n',
  'ttft_sum',
  'ttft_n',
  'tps_sum',
  'tps_n',
  'first_ts',
  'last_ts',
];

function writeStatsDb(home: string): void {
  fs.mkdirSync(path.join(home, '.omp'), { recursive: true });
  const db = new DatabaseSync(path.join(home, '.omp', 'stats.db'));
  const text = ['model', 'provider', 'folder', 'agent_type'];
  db.exec(
    `CREATE TABLE message_rollup (bucket REAL NOT NULL, ${text.map((c) => `${c} TEXT NOT NULL`).join(', ')}, ${NUMERIC.map((c) => `${c} REAL NOT NULL`).join(', ')})`,
  );
  const columns = ['bucket', ...text, ...NUMERIC];
  const insert = db.prepare(
    `INSERT INTO message_rollup (${columns.join(', ')}) VALUES (${columns.map(() => '?').join(', ')})`,
  );
  for (const [i, bucket] of BUCKETS.entries()) {
    const counts = NUMERIC.map((c) =>
      c === 'first_ts' ? bucket + 1000 : c === 'last_ts' ? bucket + 2000 : (i + 1) * 4,
    );
    insert.run(
      bucket,
      i === 0 ? 'fake-model-a' : 'fake-model-b',
      'fake-provider',
      '/fake/folder',
      'main',
      ...counts,
    );
  }
  db.close();
}

/** Local noon `days` days ago, so turns never share a local day whatever the clock says. */
function ageOfLocalNoon(days: number): number {
  const noon = new Date();
  noon.setHours(12, 0, 0, 0);
  noon.setDate(noon.getDate() - days);
  return Date.now() - noon.getTime();
}

/** Two assistant turns of one fake Claude session, on two different local days. */
function writeClaudeTranscript(home: string): void {
  const dir = path.join(home, '.claude', 'projects', '-fake-folder');
  fs.mkdirSync(dir, { recursive: true });
  const turn = (n: number, ageMs: number) =>
    JSON.stringify({
      type: 'assistant',
      sessionId: 'fake-session-1',
      requestId: `req_fake_${n}`,
      timestamp: new Date(Date.now() - ageMs).toISOString(),
      message: {
        id: `msg_fake_${n}`,
        usage: {
          input_tokens: 10 * n,
          output_tokens: 5 * n,
          cache_read_input_tokens: 100 * n,
          cache_creation_input_tokens: n,
        },
      },
    });
  fs.writeFileSync(
    path.join(dir, 'fake-session-1.jsonl'),
    [turn(1, ageOfLocalNoon(1)), turn(2, ageOfLocalNoon(2))].join('\n') + '\n',
  );
}

const LAUNCH: LaunchOptions = {
  fakes: ['omp'],
  env: { OMP_CLI_ENTRY: OMP_FAKE_ENTRY, BUN: process.execPath },
  setup: ({ home }) => {
    writeStatsDb(home);
    writeClaudeTranscript(home);
  },
};

let board: Board;
let conn: WsConn;
beforeAll(async () => {
  board = await launch(LAUNCH);
  conn = await connect(board);
});
afterAll(async () => {
  conn?.close();
  await board?.stop();
});

describe('TC-CONTRACT-USAGE-01 usage reads against fakes', () => {
  it('replies match the golden recorded from the Node board', async () => {
    if (process.env.CONTRACT_RECORD === '1') {
      writeGolden(GOLDEN, await record(conn, EXCHANGES, board));
      // Recording filled the caches: a fresh board replays the golden from cold.
      conn.close();
      await board.stop();
      board = await launch(LAUNCH);
      conn = await connect(board);
    }
    const golden = readGolden(GOLDEN);
    expect(golden.map((line) => line.send)).toEqual(EXCHANGES.map((e) => e.send));
    expect(await expectReplies(conn, golden, board)).toEqual([]);
  });

  it('the golden holds the fake data, the refusal and the cache hit', () => {
    const replies = readGolden(GOLDEN).map((line) => line.replies[0] as Record<string, unknown>);
    expect(replies.map((reply) => reply.type)).toEqual([
      'usageLimits',
      'usageHistory',
      'usageStats',
      'usageClaude',
      'companyCommandResult',
      'usageLimits',
    ]);
    expect(replies[0]).toMatchObject({ status: 'available', cached: false });
    expect(replies[5]).toMatchObject({ status: 'available', cached: true });
    expect(replies[2]).toMatchObject({ range: 'all', overall: { totalRequests: 12 } });
    expect(replies[4]).toMatchObject({ ok: false, errorCode: 'invalid_request' });
  });

  it('only the fake omp ran, with the read-only usage argv', () => {
    const argv = board.fakes!.calls('omp').map((call) => call.args.join(' '));
    expect(argv).toContain('usage --json --redact');
    expect(argv).toContain('usage --history --days 7 --json --redact');
    expect(argv).toContain('usage clients --days 7 --json --redact');
  });
});
