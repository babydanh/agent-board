/**
 * Normalizer and differ for contract replies. Two boards (Node today, Rust
 * later) must agree on every reply except values that legitimately differ per
 * run: random ids, timestamps, ports, pids, the build version, temp paths and
 * the token (which must never reach a golden file).
 */

export interface NormalizeContext {
  home?: string;
  workspace?: string;
  port?: number;
  token?: string;
  /** Ids the test chose itself (request ids): kept literal so a golden pins the correlation. */
  keep?: readonly string[];
}

export interface Diff {
  path: string;
  expected: unknown;
  actual: unknown;
}

const UUID = /\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b/gi;
/** Local `YYYY-MM-DD HH:MM:SS`, the activity ledger's own time format. */
const LOCAL_TIME = /\b\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}\b/g;
const ISO_TIME = /\b\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:\d{2})\b/g;
const TIME_KEY = /(?:At|Time|Timestamp)$|^(?:ts|time|timestamp|uptime|uptimeMs)$/;
const VERSION_KEY = /^(?:version|extensionVersion)$/;
const CALENDAR_DAY = /^\d{4}-\d{2}-\d{2}$/;

/** Every spelling a path can take in a reply: native, forward slashes, back slashes. */
function spellings(dir: string): string[] {
  return [...new Set([dir, dir.replaceAll('\\', '/'), dir.replaceAll('/', '\\')])];
}

function normalizeString(value: string, ctx: NormalizeContext): string {
  let out = value;
  if (ctx.token) out = out.replaceAll(ctx.token, '<token>');
  const dirs: [string, string][] = [];
  if (ctx.home) dirs.push(...spellings(ctx.home).map((s): [string, string] => [s, '<home>']));
  if (ctx.workspace)
    dirs.push(...spellings(ctx.workspace).map((s): [string, string] => [s, '<workspace>']));
  // Longest first, so a workspace inside home is not half-replaced.
  for (const [dir, label] of dirs.sort((a, b) => b[0].length - a[0].length)) {
    out = out.replaceAll(dir, label);
  }
  if (ctx.port !== undefined) out = out.replace(new RegExp(`:${ctx.port}\\b`, 'g'), ':<port>');
  out = out.replace(UUID, (id) => (ctx.keep?.includes(id) ? id : '<uuid>'));
  return out.replace(ISO_TIME, '<iso>').replace(LOCAL_TIME, '<local-time>');
}

function normalizeKeyed(key: string, value: unknown, ctx: NormalizeContext): unknown {
  if (typeof value === 'number') {
    if (key === 'port') return '<port>';
    if (key === 'pid') return '<pid>';
    if (TIME_KEY.test(key)) return '<time>';
  }
  if (typeof value === 'string' && VERSION_KEY.test(key)) return '<version>';
  if (typeof value === 'string' && key === 'day' && CALENDAR_DAY.test(value)) return '<day>';
  return normalize(value, ctx);
}

/** A normalized deep copy of a reply (JSON values only). */
export function normalize(value: unknown, ctx: NormalizeContext = {}): unknown {
  if (typeof value === 'string') return normalizeString(value, ctx);
  if (Array.isArray(value)) return value.map((item) => normalize(item, ctx));
  if (value === null || typeof value !== 'object') return value;
  return Object.fromEntries(
    Object.entries(value).map(([key, item]) => [key, normalizeKeyed(key, item, ctx)]),
  );
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

/** Paths where two JSON values differ; empty when they are equal (key order ignored). */
export function diff(expected: unknown, actual: unknown, path = '$'): Diff[] {
  if (Array.isArray(expected) && Array.isArray(actual)) {
    const length = Math.max(expected.length, actual.length);
    return Array.from({ length }, (_, i) => diff(expected[i], actual[i], `${path}[${i}]`)).flat();
  }
  if (isRecord(expected) && isRecord(actual)) {
    const keys = [...new Set([...Object.keys(expected), ...Object.keys(actual)])].sort();
    return keys.flatMap((key) => diff(expected[key], actual[key], `${path}.${key}`));
  }
  return Object.is(expected, actual) ? [] : [{ path, expected, actual }];
}
