/**
 * TC-CONTRACT-AGENT-API-01 (task 3.9, design §12b.5 slice 10): the `/api/agent/*` routes an
 * agent's `board` command calls (server/src/agentApi/agentApi.ts), recorded against the Node
 * board as HTTP goldens (request, status, content type, normalized body). Slice 10 replays them
 * with `--engine rust`.
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import { httpRequest } from '../src/client.js';
import { type Board, boardCommand, DEFAULT_BOARD_CMD, launch } from '../src/launch.js';
import { type Diff, diff, normalize } from '../src/normalize.js';

const GOLDEN = fileURLToPath(new URL('../golden/agent-api/routes.jsonl', import.meta.url));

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
  { method: 'GET', route: '/api/agent/status', auth: 'bearer' },
  { method: 'GET', route: '/api/agent/status?pane=w1:p1&cwd=<workspace>', auth: 'bearer' },
  { method: 'GET', route: '/api/agent/status', auth: 'none' },
  { method: 'GET', route: '/api/agent/status', auth: 'wrong' },
  { method: 'GET', route: '/api/agent/task?cwd=<workspace>', auth: 'bearer' },
  { method: 'GET', route: '/api/agent/task', auth: 'none' },
  { method: 'POST', route: '/api/agent/report', auth: 'bearer', json: {} },
  {
    method: 'POST',
    route: '/api/agent/report',
    auth: 'bearer',
    json: { item: '#1', text: 'progress' },
  },
  {
    method: 'POST',
    route: '/api/agent/report',
    auth: 'bearer',
    json: { item: '1', text: 'x'.repeat(2001) },
  },
  { method: 'POST', route: '/api/agent/report', auth: 'none', json: { item: '1', text: 'x' } },
];

let board: Board;
beforeAll(async () => {
  board = await launch();
});
afterAll(async () => {
  await board?.stop();
});

describe('TC-CONTRACT-AGENT-API-01 agent API routes', () => {
  it('responses match the golden recorded from the Node board', async () => {
    if (process.env.CONTRACT_RECORD === '1') await recordHttp(GOLDEN, board, REQUESTS);
    expect(readHttpGolden(GOLDEN).map((line) => line.request)).toEqual(REQUESTS);
    expect(await expectHttp(GOLDEN, board)).toEqual([]);
  });

  it('the golden holds the auth refusals and the report validation', () => {
    const statuses = readHttpGolden(GOLDEN).map((line) => line.response?.status);
    expect(statuses).toEqual([200, 200, 401, 401, 200, 401, 400, 404, 400, 401]);
  });
});
