/**
 * claudeUsage: Claude Code token usage per account, read from the transcripts Claude Code writes
 * under ~/.claude/projects (sub-agent transcripts included).
 *
 * Only the usage fields of assistant records are read: `message.id`, `requestId`, `sessionId`,
 * `timestamp` and `message.usage`. Claude Code writes one assistant message on several lines (one
 * per content block, each with the same usage) and can copy history into a resumed transcript, so
 * every message counts once, keyed by message id and request id.
 *
 * Reading is incremental: each file keeps a byte offset and the unterminated tail, a pass reads at
 * most a byte budget (newest files first), and the counts are kept per session and local day so a
 * later account map or window needs no re-read. A session maps to an account only through
 * ~/.claude-session-acc.json; anything it does not name stays unmapped. Credentials, account files
 * and tokens are never opened: account numbers come from the account file NAMES alone.
 */

import * as fs from 'node:fs';
import * as path from 'node:path';

import type { UsageClaudeAccount, UsageClaudeTokens } from '../../../core/src/messages.js';
import { ompJsonField, ompNumberField, ompStringField } from './usageService.js';
import { localDayKey } from './usageWindow.js';

const NEWLINE = 0x0a;
const ACCOUNT_NUMBER = /^\d+$/;
const ACCOUNT_FILE = /^\.claude-acc(\d+)\.xml$/;
const TRANSCRIPT_EXTENSION = '.jsonl';

export interface ClaudeUsageEntry {
  /** `message.id:requestId`: the same message written twice has the same key. */
  key: string;
  sessionId: string;
  timestampMs: number;
  tokens: UsageClaudeTokens;
}

/** One session's usage on one local day. */
export interface ClaudeDayBucket {
  requests: number;
  tokens: UsageClaudeTokens;
}

/** Session id → local day (`YYYY-MM-DD`) → usage. */
export type ClaudeBuckets = ReadonlyMap<string, ReadonlyMap<string, ClaudeDayBucket>>;

export interface ClaudeScanOptions {
  projectsDir: string;
  /** Files last written before this are never opened. */
  minMtimeMs: number;
  /** Files written since this make up the requested window; `complete` speaks for them. */
  windowMinMtimeMs: number;
  budgetBytes: number;
  chunkBytes: number;
}

export interface ClaudeScanProgress {
  /** True when every window file has been read to its current end. */
  complete: boolean;
  scannedBytes: number;
  totalBytes: number;
}

const emptyTokens = (): UsageClaudeTokens => ({ input: 0, output: 0, cacheRead: 0, cacheWrite: 0 });

function addTokens(into: UsageClaudeTokens, from: UsageClaudeTokens): void {
  into.input += from.input;
  into.output += from.output;
  into.cacheRead += from.cacheRead;
  into.cacheWrite += from.cacheWrite;
}

const count = (source: unknown, key: string): number => ompNumberField(source, key) ?? 0;

/** One transcript line as a usage entry, or null for anything else (users, tools, synthetic zeros, junk). */
export function parseClaudeUsageLine(line: string): ClaudeUsageEntry | null {
  // Most lines are not assistant records, and the big ones are tool output: skip them before paying
  // for JSON.parse. Claude Code writes compact JSON, so the record type appears exactly like this.
  if (!line.includes('"type":"assistant"') || !line.includes('"usage"')) return null;
  let record: unknown;
  try {
    record = JSON.parse(line);
  } catch {
    return null;
  }
  if (ompJsonField(record, 'type') !== 'assistant') return null;
  const message = ompJsonField(record, 'message');
  const usage = ompJsonField(message, 'usage');
  const id = ompStringField(message, 'id');
  const sessionId = ompStringField(record, 'sessionId');
  const timestampMs = Date.parse(ompStringField(record, 'timestamp'));
  if (id === '' || sessionId === '' || !Number.isFinite(timestampMs)) return null;
  const tokens: UsageClaudeTokens = {
    input: count(usage, 'input_tokens'),
    output: count(usage, 'output_tokens'),
    cacheRead: count(usage, 'cache_read_input_tokens'),
    cacheWrite: count(usage, 'cache_creation_input_tokens'),
  };
  if (tokens.input + tokens.output + tokens.cacheRead + tokens.cacheWrite === 0) return null;
  return { key: `${id}:${ompStringField(record, 'requestId')}`, sessionId, timestampMs, tokens };
}

/**
 * ~/.claude-session-acc.json as session id → account number. doi_claude writes `{acc, pid}`; older
 * entries are the bare account. Anything else, or a file that is not a JSON object, maps nothing.
 */
export function parseSessionAccounts(text: string): Map<string, string> {
  const map = new Map<string, string>();
  let data: unknown;
  try {
    data = JSON.parse(text);
  } catch {
    return map;
  }
  if (typeof data !== 'object' || data === null || Array.isArray(data)) return map;
  for (const [session, value] of Object.entries(data)) {
    const raw = typeof value === 'object' && value !== null ? ompJsonField(value, 'acc') : value;
    const account = typeof raw === 'string' || typeof raw === 'number' ? String(raw).trim() : '';
    if (ACCOUNT_NUMBER.test(account)) map.set(session, String(Number(account)));
  }
  return map;
}

/** Account numbers configured in the home folder, from `.claude-acc<N>.xml` names; contents never read. */
export function accountsFromHomeNames(names: readonly string[]): string[] {
  return names
    .map((name) => ACCOUNT_FILE.exec(name)?.[1])
    .filter((value): value is string => value !== undefined)
    .map(Number)
    .sort((left, right) => left - right)
    .map(String);
}

interface FileState {
  offset: number;
  carry: Buffer;
}

interface TranscriptFile {
  file: string;
  size: number;
  mtimeMs: number;
}

async function listTranscripts(dir: string, depth: number, out: string[]): Promise<void> {
  let entries: fs.Dirent[];
  try {
    entries = await fs.promises.readdir(dir, { withFileTypes: true });
  } catch {
    return;
  }
  for (const entry of entries) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory() && depth > 0) await listTranscripts(full, depth - 1, out);
    else if (entry.isFile() && entry.name.endsWith(TRANSCRIPT_EXTENSION)) out.push(full);
  }
}

async function statTranscripts(
  files: readonly string[],
  minMtimeMs: number,
): Promise<TranscriptFile[]> {
  const stats = await Promise.all(
    files.map((file) =>
      fs.promises.stat(file).then(
        (stat) => ({ file, stat }),
        () => null,
      ),
    ),
  );
  return stats
    .flatMap((entry) =>
      entry !== null && entry.stat.mtimeMs >= minMtimeMs
        ? [{ file: entry.file, size: entry.stat.size, mtimeMs: entry.stat.mtimeMs }]
        : [],
    )
    .sort((left, right) => right.mtimeMs - left.mtimeMs);
}

export class ClaudeUsageScanner {
  readonly #files = new Map<string, FileState>();
  readonly #seen = new Set<string>();
  readonly #buckets = new Map<string, Map<string, ClaudeDayBucket>>();
  #lastMs = 0;

  buckets(): ClaudeBuckets {
    return this.#buckets;
  }

  /** Newest request read so far, or null before any. */
  lastActivityMs(): number | null {
    return this.#lastMs > 0 ? this.#lastMs : null;
  }

  /** Read new transcript bytes, newest files first, until the budget runs out. */
  async scan(options: ClaudeScanOptions, maxDepth = 3): Promise<ClaudeScanProgress> {
    const names: string[] = [];
    await listTranscripts(options.projectsDir, maxDepth, names);
    const files = await statTranscripts(names, options.minMtimeMs);
    let budget = options.budgetBytes;
    for (const entry of files) {
      if (budget <= 0) break;
      budget -= await this.#readFile(entry, budget, options.chunkBytes);
    }
    const inWindow = files.filter((entry) => entry.mtimeMs >= options.windowMinMtimeMs);
    const totalBytes = inWindow.reduce((sum, entry) => sum + entry.size, 0);
    const scannedBytes = inWindow.reduce(
      (sum, entry) => sum + Math.min(entry.size, this.#files.get(entry.file)?.offset ?? 0),
      0,
    );
    return { complete: scannedBytes >= totalBytes, scannedBytes, totalBytes };
  }

  /** Reads up to `budget` new bytes of one file; returns how many it read. */
  async #readFile(entry: TranscriptFile, budget: number, chunkBytes: number): Promise<number> {
    let state = this.#files.get(entry.file);
    // A file that shrank was rewritten: read it again; the seen keys keep old messages from counting twice.
    if (state === undefined || entry.size < state.offset) {
      state = { offset: 0, carry: Buffer.alloc(0) };
      this.#files.set(entry.file, state);
    }
    const want = Math.min(entry.size - state.offset, budget);
    if (want <= 0) return 0;
    let handle: fs.promises.FileHandle;
    try {
      handle = await fs.promises.open(entry.file, 'r');
    } catch {
      return 0;
    }
    let read = 0;
    try {
      const buffer = Buffer.alloc(Math.min(chunkBytes, want));
      while (read < want) {
        const length = Math.min(buffer.length, want - read);
        const { bytesRead } = await handle.read(buffer, 0, length, state.offset);
        if (bytesRead === 0) break;
        state.offset += bytesRead;
        read += bytesRead;
        state.carry = this.#consume(Buffer.concat([state.carry, buffer.subarray(0, bytesRead)]));
      }
    } finally {
      await handle.close();
    }
    return read;
  }

  /** Records every complete line in `bytes` and returns the unterminated tail. */
  #consume(bytes: Buffer): Buffer {
    const end = bytes.lastIndexOf(NEWLINE);
    if (end < 0) return bytes;
    for (const line of bytes.toString('utf8', 0, end).split('\n')) {
      const entry = parseClaudeUsageLine(line);
      if (entry !== null) this.#record(entry);
    }
    return Buffer.from(bytes.subarray(end + 1));
  }

  #record(entry: ClaudeUsageEntry): void {
    if (this.#seen.has(entry.key)) return;
    this.#seen.add(entry.key);
    let days = this.#buckets.get(entry.sessionId);
    if (days === undefined) {
      days = new Map();
      this.#buckets.set(entry.sessionId, days);
    }
    const day = localDayKey(entry.timestampMs);
    let bucket = days.get(day);
    if (bucket === undefined) {
      bucket = { requests: 0, tokens: emptyTokens() };
      days.set(day, bucket);
    }
    bucket.requests += 1;
    addTokens(bucket.tokens, entry.tokens);
    this.#lastMs = Math.max(this.#lastMs, entry.timestampMs);
  }
}

interface AccountTotals {
  sessions: number;
  requests: number;
  tokens: UsageClaudeTokens;
  daily: Map<string, ClaudeDayBucket>;
}

const emptyTotals = (): AccountTotals => ({
  sessions: 0,
  requests: 0,
  tokens: emptyTokens(),
  daily: new Map(),
});

function addSession(
  into: AccountTotals,
  days: ReadonlyMap<string, ClaudeDayBucket>,
  sinceDay: string,
): void {
  let used = false;
  for (const [day, bucket] of days) {
    if (day < sinceDay) continue;
    used = true;
    into.requests += bucket.requests;
    addTokens(into.tokens, bucket.tokens);
    const daily = into.daily.get(day) ?? { requests: 0, tokens: emptyTokens() };
    daily.requests += bucket.requests;
    addTokens(daily.tokens, bucket.tokens);
    into.daily.set(day, daily);
  }
  if (used) into.sessions += 1;
}

function accountRow(totals: AccountTotals, account: string | undefined): UsageClaudeAccount {
  return {
    ...(account === undefined ? {} : { account }),
    sessions: totals.sessions,
    requests: totals.requests,
    tokens: totals.tokens,
    daily: [...totals.daily.entries()]
      .sort(([left], [right]) => left.localeCompare(right))
      .map(([day, bucket]) => ({ day, requests: bucket.requests, tokens: bucket.tokens })),
  };
}

/**
 * Usage per account from `sinceDay` on. Every known account appears, idle ones at zero, in number
 * order; sessions the map does not name make one unmapped row at the end, only when they used tokens.
 */
export function buildClaudeAccounts(
  buckets: ClaudeBuckets,
  sessionAccounts: ReadonlyMap<string, string>,
  configured: readonly string[],
  sinceDay: string,
): UsageClaudeAccount[] {
  const known = new Map<string, AccountTotals>();
  for (const account of [...configured, ...sessionAccounts.values()]) {
    if (!known.has(account)) known.set(account, emptyTotals());
  }
  const unmapped = emptyTotals();
  for (const [session, days] of buckets) {
    const account = sessionAccounts.get(session);
    const into = account === undefined ? unmapped : known.get(account);
    if (into !== undefined) addSession(into, days, sinceDay);
  }
  const rows = [...known.entries()]
    .sort(([left], [right]) => Number(left) - Number(right))
    .map(([account, totals]) => accountRow(totals, account));
  return unmapped.requests > 0 ? [...rows, accountRow(unmapped, undefined)] : rows;
}
