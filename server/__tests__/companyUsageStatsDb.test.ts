import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { DatabaseSync } from 'node:sqlite';

import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import { readOmpStatsDb } from '../src/company/ompStatsDb.js';
import { createUsageReader } from '../src/company/usagePage.js';
import { windowStartMs } from '../src/company/usageWindow.js';

const NOW = new Date(2026, 10, 9, 12, 0, 0).getTime();
const DAY_MS = 86_400_000;
const HOUR_MS = 3_600_000;

const COLUMNS = [
  'bucket',
  'model',
  'provider',
  'folder',
  'agent_type',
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
] as const;

type Row = Record<(typeof COLUMNS)[number], string | number>;

function row(bucket: number, overrides: Partial<Row> = {}): Row {
  return {
    bucket,
    model: 'claude-x',
    provider: 'anthropic',
    folder: '/w/app',
    agent_type: 'main',
    requests: 4,
    failed: 1,
    input_tokens: 100,
    output_tokens: 50,
    cache_read_tokens: 300,
    cache_write_tokens: 20,
    total_tokens: 470,
    premium_requests: 0,
    cost_total: 2,
    cost_input: 0.5,
    cost_output: 1,
    cost_cache_read: 0.25,
    cost_cache_write: 0.25,
    unpriced: 0,
    cached_prompt_cost: 1,
    no_cache_input_cost: 4,
    duration_sum: 800,
    duration_n: 4,
    ttft_sum: 400,
    ttft_n: 4,
    tps_sum: 80,
    tps_n: 4,
    first_ts: bucket + 1000,
    last_ts: bucket + 2000,
    ...overrides,
  };
}

let dir: string;
let dbPath: string;

beforeEach(() => {
  dir = fs.mkdtempSync(path.join(os.tmpdir(), 'usage-statsdb-'));
  fs.mkdirSync(path.join(dir, '.omp'));
  dbPath = path.join(dir, '.omp', 'stats.db');
});

afterEach(() => {
  fs.rmSync(dir, { recursive: true, force: true });
});

function writeDb(rows: Row[]): void {
  const db = new DatabaseSync(dbPath);
  db.exec(
    `CREATE TABLE message_rollup (${COLUMNS.map((name) =>
      ['model', 'provider', 'folder', 'agent_type'].includes(name)
        ? `${name} TEXT NOT NULL`
        : `${name} REAL NOT NULL`,
    ).join(', ')})`,
  );
  const insert = db.prepare(
    `INSERT INTO message_rollup (${COLUMNS.join(', ')}) VALUES (${COLUMNS.map(() => '?').join(', ')})`,
  );
  for (const entry of rows) insert.run(...COLUMNS.map((name) => entry[name]));
  db.close();
}

const todayStart = windowStartMs(1, NOW);

describe('TC-USAGE-10 readOmpStatsDb', () => {
  it('sums the roll-up inside the window with the formulas omp uses', () => {
    writeDb([
      row(todayStart + HOUR_MS),
      row(todayStart - DAY_MS + HOUR_MS, { model: 'gpt-y', provider: 'openai', folder: '/w/b' }),
      row(todayStart - 20 * DAY_MS, { requests: 99 }),
    ]);

    const body = readOmpStatsDb({ dbPath, range: '7d', nowMs: NOW });

    expect(body.range).toBe('7d');
    expect(body.sinceAt).toBe(new Date(windowStartMs(7, NOW)).toISOString());
    expect(body.lastActivityAt).toBe(new Date(todayStart + HOUR_MS + 2000).toISOString());
    expect(body.overall).toMatchObject({
      totalRequests: 8,
      successfulRequests: 6,
      failedRequests: 2,
      errorRate: 0.25,
      totalInputTokens: 200,
      totalCacheReadTokens: 600,
      cacheRate: 0.75,
      cacheSavings: 0.75,
      totalCost: 4,
      avgDuration: 200,
      avgTtft: 100,
      avgTokensPerSecond: 20,
      firstAt: new Date(todayStart - DAY_MS + HOUR_MS + 1000).toISOString(),
    });
    expect(body.byModel.map((entry) => entry.model).sort()).toEqual(['claude-x', 'gpt-y']);
    expect(body.byFolder.map((entry) => entry.folder).sort()).toEqual(['/w/app', '/w/b']);
    expect(body.byAgentType).toEqual([
      expect.objectContaining({ agentType: 'main', totalRequests: 8 }),
    ]);
  });

  it('draws one time point per local day, oldest first', () => {
    writeDb([
      row(todayStart + HOUR_MS),
      row(todayStart + 2 * HOUR_MS),
      row(todayStart - DAY_MS + HOUR_MS),
    ]);
    const body = readOmpStatsDb({ dbPath, range: '30d', nowMs: NOW });
    expect(body.timeSeries).toEqual([
      {
        timestamp: new Date(todayStart - DAY_MS).toISOString(),
        requests: 4,
        errors: 1,
        tokens: 470,
        cost: 2,
      },
      {
        timestamp: new Date(todayStart).toISOString(),
        requests: 8,
        errors: 2,
        tokens: 940,
        cost: 4,
      },
    ]);
    expect(body.costSeries).toHaveLength(2);
    expect(body.modelPerformanceSeries[1]).toMatchObject({ requests: 8, avgTtft: 100 });
  });

  it('reads the whole history for `all` and keeps the last activity of an empty window', () => {
    writeDb([row(todayStart - 20 * DAY_MS)]);
    expect(readOmpStatsDb({ dbPath, range: 'all', nowMs: NOW }).overall.totalRequests).toBe(4);
    const recent = readOmpStatsDb({ dbPath, range: '7d', nowMs: NOW });
    expect(recent.overall.totalRequests).toBe(0);
    expect(recent.overall).not.toHaveProperty('firstAt');
    expect(recent.lastActivityAt).toBe(new Date(todayStart - 20 * DAY_MS + 2000).toISOString());
  });

  it('answers usage_unavailable in Vietnamese when stats.db does not exist', () => {
    expect(() => readOmpStatsDb({ dbPath, range: '7d', nowMs: NOW })).toThrow(
      expect.objectContaining({ code: 'usage_unavailable' }),
    );
  });

  it('is what the usage reader answers for a stats request, cached per range', async () => {
    writeDb([row(todayStart + HOUR_MS)]);
    const usage = createUsageReader({
      command: () => ({ file: 'omp', args: [] }),
      cwd: dir,
      home: dir,
      now: () => NOW,
      logger: () => {},
    });
    const reply = await usage.stats('7d', false);
    expect(reply).toMatchObject({ generatedAt: new Date(NOW).toISOString(), range: '7d' });
    expect(reply.overall.totalRequests).toBe(4);
  });
});
