/**
 * Golden recorder: runs exchanges against the Node board and writes the
 * normalized replies as JSONL, one exchange per line. Goldens come from the
 * Node board only; any other board is compared against them, never recorded.
 */
import * as fs from 'node:fs';
import * as path from 'node:path';

import { collectReplies, type GoldenLine, type WsConn } from './client.js';
import { boardCommand, DEFAULT_BOARD_CMD } from './launch.js';
import { normalize, type NormalizeContext } from './normalize.js';

export type Exchange = Pick<GoldenLine, 'send' | 'await'>;

export async function record(
  conn: WsConn,
  exchanges: Exchange[],
  ctx: NormalizeContext = {},
): Promise<GoldenLine[]> {
  if (boardCommand() !== DEFAULT_BOARD_CMD) {
    throw new Error(`goldens are recorded from the Node board only (${DEFAULT_BOARD_CMD})`);
  }
  const lines: GoldenLine[] = [];
  for (const exchange of exchanges) {
    const keep = typeof exchange.send.requestId === 'string' ? [exchange.send.requestId] : [];
    const replies = normalize(await collectReplies(conn, exchange), { ...ctx, keep }) as unknown[];
    lines.push({ ...exchange, replies });
  }
  return lines;
}

export function writeGolden(file: string, lines: GoldenLine[]): void {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, lines.map((line) => JSON.stringify(line)).join('\n') + '\n');
}

export function readGolden(file: string): GoldenLine[] {
  const lines = fs
    .readFileSync(file, 'utf-8')
    .split('\n')
    .filter((line) => line.trim() !== '')
    .map((line) => JSON.parse(line) as GoldenLine);
  return process.platform === 'win32' ? lines : (slashPlaceholderPaths(lines) as GoldenLine[]);
}

/** A path under a placeholder, up to the next whitespace or quote. */
const PLACEHOLDER_PATH = /<(?:home|workspace|root)>[^\s"']*/g;

/**
 * Goldens are recorded on Windows, where a path under a placeholder reads `<home>\\.claude\\x`;
 * a board on any other OS says `<home>/.claude/x`. Every string of the golden gets forward
 * slashes in such paths there, so the separator is the only thing forgiven.
 */
function slashPlaceholderPaths(value: unknown): unknown {
  if (typeof value === 'string') {
    return value.replace(PLACEHOLDER_PATH, (match) => match.replaceAll('\\', '/'));
  }
  if (Array.isArray(value)) return value.map(slashPlaceholderPaths);
  if (value === null || typeof value !== 'object') return value;
  return Object.fromEntries(
    Object.entries(value).map(([key, item]) => [key, slashPlaceholderPaths(item)]),
  );
}
