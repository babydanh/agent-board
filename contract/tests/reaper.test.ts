/**
 * TC-CONTRACT-REAPER-01: "Dọn ngay" (browserReaperReapNow) with a fake omp
 * listing one headless browser, a fake DevTools endpoint counting its pages
 * and a fake process-memory probe (company/browserReaper.ts). The browser is
 * busy, then idle and stopped, then gone and counted.
 */
import * as http from 'node:http';
import type { AddressInfo } from 'node:net';
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import { connect, expectReplies, type GoldenLine, type WsConn } from '../src/client.js';
import { OMP_FAKE_ENTRY } from '../src/fakes.js';
import { type Board, launch } from '../src/launch.js';
import { type Exchange, readGolden, record, writeGolden } from '../src/record.js';

const GOLDEN = fileURLToPath(new URL('../golden/reaper/reap-now.jsonl', import.meta.url));
const REAP_NOW: Exchange = {
  send: { type: 'browserReaperReapNow' },
  await: ['browserReaperStatus'],
};
const FAKE_PID = 4_000_004;
const RSS_BYTES = 50 * 1024 * 1024;

let pages = 0;
let devtools: http.Server;
let board: Board;
let conn: WsConn;

function daemon(): Record<string, unknown> {
  const { port } = devtools.address() as AddressInfo;
  return {
    name: 'omp.browser.headless',
    state: 'ready',
    persist: false,
    detached: false,
    id: 'fake-browser-1',
    pid: FAKE_PID,
    startedAt: 1_790_914_741_315,
    readyMatch: `DevTools listening on ws://127.0.0.1:${port}/devtools/browser/fake`,
  };
}

/** The world before each "Dọn ngay", in golden order: busy, idle, gone. */
function steps(): (() => void)[] {
  const listed = () => [{ kind: 'project', projectDir: board.workspace, daemons: [daemon()] }];
  const omp = (ps: unknown) => board.fakes!.configure('omp', { ps, psInfo: daemon() });
  return [
    () => {
      pages = 1;
      omp(listed());
    },
    () => {
      pages = 0;
      omp(listed());
    },
    () => omp([]),
  ];
}

async function start(): Promise<void> {
  board = await launch({
    browserReaper: true,
    fakes: ['omp', 'powershell', 'ps'],
    env: { OMP_CLI_ENTRY: OMP_FAKE_ENTRY, BUN: process.execPath },
  });
  const memory = { processes: [{ pid: FAKE_PID, ppid: 1, rssBytes: RSS_BYTES }] };
  board.fakes!.configure('powershell', memory);
  board.fakes!.configure('ps', memory);
  conn = await connect(board);
}

async function stopBoard(): Promise<void> {
  conn?.close();
  await board?.stop();
}

beforeAll(async () => {
  devtools = http.createServer((_request, response) => {
    response.setHeader('content-type', 'application/json');
    response.end(JSON.stringify(Array.from({ length: pages }, () => ({ type: 'page' }))));
  });
  await new Promise<void>((resolve) => devtools.listen(0, '127.0.0.1', resolve));
  await start();
});
afterAll(async () => {
  await stopBoard();
  devtools?.close();
});

describe('TC-CONTRACT-REAPER-01 reap now against fakes', () => {
  it('replies match the golden recorded from the Node board', async () => {
    if (process.env.CONTRACT_RECORD === '1') {
      const lines: GoldenLine[] = [];
      for (const step of steps()) {
        step();
        lines.push(...(await record(conn, [REAP_NOW], board)));
      }
      writeGolden(GOLDEN, lines);
      // The reaper counted that stop: replay on a fresh board.
      await stopBoard();
      await start();
    }
    const golden = readGolden(GOLDEN);
    for (const [i, step] of steps().entries()) {
      step();
      expect(await expectReplies(conn, [golden[i]], board)).toEqual([]);
    }
  });

  it('the golden shows the busy browser kept, the idle one stopped, then counted', () => {
    const statuses = readGolden(GOLDEN).map((line) => line.replies[0]);
    const browser = { projectDir: '<workspace>', uptimeMs: '<time>' };
    expect(statuses).toEqual([
      {
        type: 'browserReaperStatus',
        enabled: true,
        browsers: [{ ...browser, pages: 1, idleSince: null }],
        reapedCount: 0,
        freedMb: 0,
      },
      {
        type: 'browserReaperStatus',
        enabled: true,
        browsers: [{ ...browser, pages: 0, idleSince: '<iso>' }],
        reapedCount: 0,
        freedMb: 0,
      },
      { type: 'browserReaperStatus', enabled: true, browsers: [], reapedCount: 1, freedMb: 50 },
    ]);
  });

  it('the idle browser got exactly one omp ps stop for its folder', () => {
    const stops = board.fakes!.calls('omp').filter((call) => call.args[1] === 'stop');
    expect(stops).toEqual([
      {
        args: ['ps', 'stop', 'omp.browser.headless', '--dir', board.workspace, '--timeout', '5'],
      },
    ]);
  });
});
