/**
 * ompStatsDb: omp's token history for a chosen window, read from ~/.omp/stats.db.
 *
 * `omp stats --json` always answers for the last 24 hours and has no range flag, so a user who
 * stopped running omp saw only zeros. This opens OMP's own database read-only and sums its hourly
 * `message_rollup` with the formulas OMP itself uses (cache rate, cache savings, averages). Series
 * are drawn per local day. Nothing is ever written to the database.
 */

import * as fs from 'node:fs';

import type {
  UsageStatsAgentRow,
  UsageStatsCostPoint,
  UsageStatsMessage,
  UsageStatsModelPerformancePoint,
  UsageStatsRequestMessage,
  UsageStatsTimePoint,
  UsageStatsTotals,
} from '../../../core/src/messages.js';
import { openReadOnlySqlite, type SqliteOpener } from '../ledger/ledgerDb.js';
import { CompanyError } from './companyError.js';
import { describeError } from './quotaService.js';
import { ompNumberField, ompStringField } from './usageService.js';
import { localDayStartMs, windowStartMs } from './usageWindow.js';

export type UsageStatsRange = UsageStatsRequestMessage['range'];

/** A stats reply minus the envelope and the read time the reader stamps. */
export type OmpStatsBody = Omit<UsageStatsMessage, 'type' | 'requestId' | 'generatedAt'>;

const RANGE_DAYS: Record<UsageStatsRange, number | null> = { '7d': 7, '30d': 30, all: null };

const ROLLUP_SQL =
  'SELECT bucket, model, provider, folder, agent_type, requests, failed, input_tokens, output_tokens, ' +
  'cache_read_tokens, cache_write_tokens, total_tokens, premium_requests, cost_total, cost_input, ' +
  'cost_output, cost_cache_read, cost_cache_write, unpriced, cached_prompt_cost, no_cache_input_cost, ' +
  'duration_sum, duration_n, ttft_sum, ttft_n, tps_sum, tps_n, first_ts, last_ts ' +
  'FROM message_rollup WHERE bucket >= ? ORDER BY bucket';
const LAST_ACTIVITY_SQL = 'SELECT MAX(last_ts) AS last_ts FROM message_rollup';

const NUMBER_COLUMNS = [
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
] as const;

type Sums = Record<(typeof NUMBER_COLUMNS)[number], number> & { firstTs: number; lastTs: number };

function emptySums(): Sums {
  const sums = Object.fromEntries(NUMBER_COLUMNS.map((key) => [key, 0])) as Record<
    (typeof NUMBER_COLUMNS)[number],
    number
  >;
  return { ...sums, firstTs: Number.POSITIVE_INFINITY, lastTs: 0 };
}

function addRow(sums: Sums, row: unknown): void {
  for (const key of NUMBER_COLUMNS) sums[key] += ompNumberField(row, key) ?? 0;
  const first = ompNumberField(row, 'first_ts');
  const last = ompNumberField(row, 'last_ts');
  if (first !== undefined && first > 0) sums.firstTs = Math.min(sums.firstTs, first);
  if (last !== undefined) sums.lastTs = Math.max(sums.lastTs, last);
}

/** Groups rows under a key, each group summed. Keeps first-seen order. */
class Groups<K> {
  readonly entries = new Map<string, { key: K; sums: Sums }>();

  add(id: string, key: K, row: unknown): void {
    let group = this.entries.get(id);
    if (group === undefined) {
      group = { key, sums: emptySums() };
      this.entries.set(id, group);
    }
    addRow(group.sums, row);
  }

  list(): { key: K; sums: Sums }[] {
    return [...this.entries.values()];
  }
}

const average = (sum: number, n: number): number | undefined => (n > 0 ? sum / n : undefined);
const iso = (ms: number): string => new Date(ms).toISOString();

/** Totals the way `omp stats` computes them. */
function totalsOf(sums: Sums): UsageStatsTotals {
  const requests = sums.requests;
  const inputSide = sums.input_tokens + sums.cache_read_tokens;
  const noCache = sums.no_cache_input_cost;
  const avgDuration = average(sums.duration_sum, sums.duration_n);
  const avgTtft = average(sums.ttft_sum, sums.ttft_n);
  const avgTokensPerSecond = average(sums.tps_sum, sums.tps_n);
  return {
    totalRequests: requests,
    successfulRequests: requests - sums.failed,
    failedRequests: sums.failed,
    errorRate: requests > 0 ? sums.failed / requests : 0,
    totalInputTokens: sums.input_tokens,
    totalOutputTokens: sums.output_tokens,
    totalCacheReadTokens: sums.cache_read_tokens,
    totalCacheWriteTokens: sums.cache_write_tokens,
    cacheRate: inputSide > 0 ? sums.cache_read_tokens / inputSide : 0,
    cacheSavings: noCache > 0 ? (noCache - sums.cached_prompt_cost) / noCache : 0,
    totalCost: sums.cost_total,
    unpricedRequests: sums.unpriced,
    totalPremiumRequests: sums.premium_requests,
    ...(avgDuration === undefined ? {} : { avgDuration }),
    ...(avgTtft === undefined ? {} : { avgTtft }),
    ...(avgTokensPerSecond === undefined ? {} : { avgTokensPerSecond }),
    ...(Number.isFinite(sums.firstTs) ? { firstAt: iso(sums.firstTs) } : {}),
    ...(sums.lastTs > 0 ? { lastAt: iso(sums.lastTs) } : {}),
  };
}

const byRequestsDesc = (left: { sums: Sums }, right: { sums: Sums }): number =>
  right.sums.requests - left.sums.requests;

interface ModelDay {
  day: number;
  model: string;
  provider: string;
}

/** Sums rollup rows into the stats reply body. Pure, so the shape is testable without SQLite. */
export function aggregateRollup(
  rows: readonly unknown[],
): Omit<OmpStatsBody, 'range' | 'sinceAt' | 'lastActivityAt'> {
  const overall = emptySums();
  const models = new Groups<{ model: string; provider: string }>();
  const folders = new Groups<string>();
  const agents = new Groups<string>();
  const days = new Groups<number>();
  const modelDays = new Groups<ModelDay>();
  for (const row of rows) {
    const model = ompStringField(row, 'model');
    const provider = ompStringField(row, 'provider');
    const day = localDayStartMs(ompNumberField(row, 'bucket') ?? 0);
    addRow(overall, row);
    models.add(`${model}\u0000${provider}`, { model, provider }, row);
    folders.add(ompStringField(row, 'folder'), ompStringField(row, 'folder'), row);
    agents.add(ompStringField(row, 'agent_type'), ompStringField(row, 'agent_type') || 'main', row);
    days.add(String(day), day, row);
    modelDays.add(`${day}\u0000${model}\u0000${provider}`, { day, model, provider }, row);
  }
  const daySeries = modelDays.list().sort((left, right) => left.key.day - right.key.day);
  return {
    overall: totalsOf(overall),
    byModel: models
      .list()
      .sort(byRequestsDesc)
      .map(({ key, sums }) => ({ ...key, totals: totalsOf(sums) })),
    byFolder: folders
      .list()
      .sort(byRequestsDesc)
      .map(({ key, sums }) => ({ folder: key, totals: totalsOf(sums) })),
    byAgentType: agents.list().map(({ key, sums }) => agentRow(key, sums)),
    timeSeries: days
      .list()
      .sort((left, right) => left.key - right.key)
      .map(({ key, sums }) => timePoint(key, sums)),
    modelPerformanceSeries: daySeries.map(({ key, sums }) => performancePoint(key, sums)),
    costSeries: daySeries.map(({ key, sums }) => costPoint(key, sums)),
  };
}

function agentRow(agentType: string, sums: Sums): UsageStatsAgentRow {
  return {
    agentType,
    totalRequests: sums.requests,
    totalInputTokens: sums.input_tokens,
    totalOutputTokens: sums.output_tokens,
    totalCacheReadTokens: sums.cache_read_tokens,
    totalCacheWriteTokens: sums.cache_write_tokens,
    totalCost: sums.cost_total,
  };
}

function timePoint(day: number, sums: Sums): UsageStatsTimePoint {
  return {
    timestamp: iso(day),
    requests: sums.requests,
    errors: sums.failed,
    tokens: sums.total_tokens,
    cost: sums.cost_total,
  };
}

function performancePoint(key: ModelDay, sums: Sums): UsageStatsModelPerformancePoint {
  const avgTtft = average(sums.ttft_sum, sums.ttft_n);
  const avgTokensPerSecond = average(sums.tps_sum, sums.tps_n);
  return {
    timestamp: iso(key.day),
    model: key.model,
    provider: key.provider,
    requests: sums.requests,
    ...(avgTtft === undefined ? {} : { avgTtft }),
    ...(avgTokensPerSecond === undefined ? {} : { avgTokensPerSecond }),
  };
}

function costPoint(key: ModelDay, sums: Sums): UsageStatsCostPoint {
  return {
    timestamp: iso(key.day),
    model: key.model,
    provider: key.provider,
    cost: sums.cost_total,
    costInput: sums.cost_input,
    costOutput: sums.cost_output,
    costCacheRead: sums.cost_cache_read,
    costCacheWrite: sums.cost_cache_write,
    requests: sums.requests,
    unpricedRequests: sums.unpriced,
  };
}

export interface OmpStatsDbRead {
  dbPath: string;
  range: UsageStatsRange;
  nowMs: number;
  open?: SqliteOpener;
}

/** The stats body for one window. A missing database is `usage_unavailable`; a failed query is `usage_read_failed`. */
export function readOmpStatsDb({
  dbPath,
  range,
  nowMs,
  open = openReadOnlySqlite,
}: OmpStatsDbRead): OmpStatsBody {
  if (!fs.existsSync(dbPath)) {
    throw new CompanyError(
      'usage_unavailable',
      'Chưa có ~/.omp/stats.db: omp chưa ghi thống kê nào trên máy này.',
    );
  }
  const days = RANGE_DAYS[range];
  const sinceMs = days === null ? null : windowStartMs(days, nowMs);
  let rows: unknown[];
  let lastTs: number | undefined;
  try {
    const db = open(dbPath);
    try {
      rows = db.prepare(ROLLUP_SQL).all(sinceMs ?? 0);
      lastTs = ompNumberField(db.prepare(LAST_ACTIVITY_SQL).all()[0], 'last_ts');
    } finally {
      db.close();
    }
  } catch (err) {
    throw new CompanyError(
      'usage_read_failed',
      `Không đọc được ~/.omp/stats.db: ${describeError(err)}`,
    );
  }
  return {
    range,
    ...(sinceMs === null ? {} : { sinceAt: iso(sinceMs) }),
    ...(lastTs !== undefined && lastTs > 0 ? { lastActivityAt: iso(lastTs) } : {}),
    ...aggregateRollup(rows),
  };
}
