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
  return fs
    .readFileSync(file, 'utf-8')
    .split('\n')
    .filter((line) => line.trim() !== '')
    .map((line) => JSON.parse(line) as GoldenLine);
}
