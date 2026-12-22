/**
 * TC-CONTRACT-SHARE-01 (task 3.9, design §12b.5 slice 10): the share family (`shareCreate`,
 * `shareRevoke`, `shareListRequest`, server/src/share/handler.ts) as WS goldens and the
 * `/share/*` pages (server/src/share/shareRoutes.ts) as HTTP goldens, recorded against the Node
 * board. No share can be created without a live terminal, so the goldens pin the refusals and the
 * empty list. Slice 10 replays them with `--engine rust`.
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import { connect, expectReplies, httpRequest, type WsConn } from '../src/client.js';
import { type Board, boardCommand, DEFAULT_BOARD_CMD, launch } from '../src/launch.js';
import { type Diff, diff, normalize } from '../src/normalize.js';
import { type Exchange, readGolden, record, writeGolden } from '../src/record.js';

const WS_GOLDEN = fileURLToPath(new URL('../golden/share/messages.jsonl', import.meta.url));
const HTTP_GOLDEN = fileURLToPath(new URL('../golden/share/routes.jsonl', import.meta.url));
const rid = (n: number) => `00000000-0000-4000-8000-0000000008${n.toString().padStart(2, '0')}`;

const EXCHANGES: Exchange[] = [
  { send: { type: 'shareListRequest', requestId: rid(1) } },
  {
    send: {
      type: 'shareCreate',
      requestId: rid(2),
      kind: 'company',
      sessionId: '00000000-0000-4000-8000-00000000dead',
      label: 'session',
    },
  },
  {
    send: { type: 'shareCreate', requestId: rid(3), kind: 'herdr', paneId: 'w1:p9', label: 'pane' },
  },
  {
    send: { type: 'shareCreate', requestId: rid(4), kind: 'cloud', terminalId: 99, label: 'cloud' },
  },
  { send: { type: 'shareCreate', requestId: rid(5), kind: 'company', sessionId: 'x', label: '' } },
  {
    send: {
      type: 'shareCreate',
      requestId: rid(6),
      kind: 'company',
      sessionId: 'x',
      label: 'ttl',
      ttlMinutes: -5,
    },
  },
  { send: { type: 'shareRevoke', requestId: rid(7), token: 'contract-unknown-link-0001' } },
  { send: { type: 'shareRevoke', requestId: rid(8), token: 42 } },
  { send: { type: 'shareListRequest', requestId: rid(9) } },
];

interface HttpLine {
  request: { method: string; route: string; auth: 'bearer' | 'none' | 'wrong'; json?: unknown };
  response?: { status: number; contentType: string; body: unknown };
}

/** Sends one recorded HTTP request; the response normalized like a WS reply. */
async function respond(board: Board, request: HttpLine['request']): Promise<HttpLine['response']> {
  const route = request.route.replaceAll('<workspace>', encodeURIComponent(board.workspace));
  const authorization =
    request.auth === 'bearer'
      ? `Bearer ${board.token}`
      : request.auth === 'wrong'
        ? 'Bearer wrong'
        : undefined;
  const response = await httpRequest(board, request.method, route, {
    ...(authorization === undefined ? {} : { authorization }),
    ...(request.json === undefined ? {} : { json: request.json }),
  });
  return {
    status: response.status,
    contentType: response.contentType.split(';')[0] ?? '',
    body: normalize(response.json ?? response.text, board),
  };
}

function readHttpGolden(file: string): HttpLine[] {
  return fs
    .readFileSync(file, 'utf-8')
    .split('\n')
    .filter((line) => line.trim() !== '')
    .map((line) => JSON.parse(line) as HttpLine);
}

async function recordHttp(
  file: string,
  board: Board,
  requests: HttpLine['request'][],
): Promise<void> {
  if (boardCommand() !== DEFAULT_BOARD_CMD)
    throw new Error('goldens are recorded from the Node board only');
  const lines: HttpLine[] = [];
  for (const request of requests) lines.push({ request, response: await respond(board, request) });
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, lines.map((line) => JSON.stringify(line)).join('\n') + '\n');
}

async function expectHttp(file: string, board: Board): Promise<Diff[]> {
  const diffs: Diff[] = [];
  for (const [index, line] of readHttpGolden(file).entries()) {
    diffs.push(...diff(line.response, await respond(board, line.request), `$[${index}]`));
  }
  return diffs;
}

const REQUESTS: HttpLine['request'][] = [
  { method: 'GET', route: '/share/contract-unknown-link-0001', auth: 'none' },
  { method: 'GET', route: '/share/short', auth: 'none' },
  { method: 'GET', route: '/share/contract-unknown-link-0001', auth: 'bearer' },
];

let board: Board;
let conn: WsConn;
async function start(): Promise<void> {
  board = await launch();
  conn = await connect(board);
}
async function stop(): Promise<void> {
  conn?.close();
  await board?.stop();
}
beforeAll(start);
afterAll(stop);

describe('TC-CONTRACT-SHARE-01 share family', () => {
  it('WS replies match the golden recorded from the Node board', async () => {
    if (process.env.CONTRACT_RECORD === '1') {
      writeGolden(WS_GOLDEN, await record(conn, EXCHANGES, board));
      await stop();
      await start();
    }
    const golden = readGolden(WS_GOLDEN);
    expect(golden.map((line) => line.send)).toEqual(EXCHANGES.map((e) => e.send));
    expect(await expectReplies(conn, golden, board)).toEqual([]);
  });

  it('share pages match the golden recorded from the Node board', async () => {
    if (process.env.CONTRACT_RECORD === '1') await recordHttp(HTTP_GOLDEN, board, REQUESTS);
    expect(readHttpGolden(HTTP_GOLDEN).map((line) => line.request)).toEqual(REQUESTS);
    expect(await expectHttp(HTTP_GOLDEN, board)).toEqual([]);
  });

  it('the goldens hold the empty list, the refusals and the page statuses', () => {
    const replies = readGolden(WS_GOLDEN).map((line) => line.replies[0] as Record<string, unknown>);
    expect(replies.every((reply) => reply.type === 'shareResult')).toBe(true);
    expect(replies[0]).toMatchObject({ ok: true, shares: [] });
    expect(replies.slice(1, 8).every((reply) => reply.ok === false)).toBe(true);
    const statuses = readHttpGolden(HTTP_GOLDEN).map((line) => line.response?.status);
    expect(statuses).toEqual([404, 400, 404]);
  });
});
