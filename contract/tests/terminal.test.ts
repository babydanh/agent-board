/**
 * TC-CONTRACT-TERMINAL-01..02 (task 3.5a): the legacy terminal end to end. A browser launches an
 * agent (the fake claude in the board's PTY), attaches to `/terminal/<id>`, types into it, a second
 * socket attaches late and gets the screen as its replay, and `/exit` ends it. What is compared is
 * the frame order and the fake's own lines on the screen, never raw bytes (ConPTY's redraws differ
 * between PTY hosts). TC-CONTRACT-TERM-ATTACHED-01 runs only with `terminal` listed.
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import { connect, type GoldenLine, type Message, type WsConn } from '../src/client.js';
import { type Board, eventually, launch } from '../src/launch.js';
import { readGolden, writeGolden } from '../src/record.js';

const GOLDEN_DIR = fileURLToPath(new URL('../golden/terminal/', import.meta.url));
const SESSION = path.join(GOLDEN_DIR, 'session.jsonl');
const RECORD = process.env.CONTRACT_RECORD === '1';
const WAIT_MS = 15_000;
/** The fake claude's own lines (contract/fakes/bin/claude.cjs). */
const FAKE_LINE = /fake claude (ready|bye|heard \[[^\]\r\n]*\])/g;

let board: Board;
let conn: WsConn;
let readyFile: string;

beforeAll(async () => {
  board = await launch({ fakes: ['claude'] });
  // The provider launches the bare name `claude`, which node-pty (and pa_os::pty, as node-pty) look
  // up on PATH under exactly that name; Windows then starts it as `claude.exe`.
  if (process.platform === 'win32' && board.fakes) {
    fs.copyFileSync(path.join(board.fakes.bin, 'claude.exe'), path.join(board.fakes.bin, 'claude'));
  }
  readyFile = path.join(board.fakes?.state ?? '', 'claude-ready');
  board.fakes?.configure('claude', { readyFile });
  conn = await connect(board);
}, 60_000);

afterAll(async () => {
  conn?.close();
  await board?.stop();
});

/** The fake's lines a socket's frames put on the screen, in order, each once. */
function fakeLines(frames: Message[]): string[] {
  const escapes =
    /\x1b\[[0-?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(\x07|\x1b\\)|\x1b[()][0-9A-Za-z]|\x1b[=>78]/g;
  const text = frames
    .filter((frame) => frame.type === 'replay' || frame.type === 'output')
    .map((frame) => String(frame.data).replace(escapes, ''))
    .join('');
  return [...new Set([...text.matchAll(FAKE_LINE)].map((match) => match[0]))];
}

/** What a terminal socket received, reduced to the contract: frame kinds and the fake's lines. */
function shape(frames: Message[]): unknown {
  const kinds: string[] = [];
  for (const frame of frames) {
    const kind = frame.type === 'exit' ? `exit:${String(frame.exitCode)}` : String(frame.type);
    if (kinds.at(-1) !== kind) kinds.push(kind);
  }
  return { first: kinds[0], last: kinds.at(-1), lines: fakeLines(frames) };
}

async function terminalSocket(agentId: number): Promise<WsConn> {
  return connect(board, { path: `/terminal/${agentId}` });
}

async function waitForLine(socket: WsConn, line: string): Promise<void> {
  await eventually(() => fakeLines(socket.messages).includes(line), WAIT_MS);
}

/** Launch, type, attach late, exit: one golden line per step. */
async function session(): Promise<GoldenLine[]> {
  const lines: GoldenLine[] = [];
  const from = conn.messages.length;
  conn.send({ type: 'launchAgent', directoryPath: board.workspace });
  const opened = await conn.waitFor('terminalSessionOpened', from, WAIT_MS);
  const agentId = opened.agentId as number;
  lines.push({
    send: { type: 'launchAgent', directoryPath: '<workspace>' },
    await: ['terminalSessionOpened'],
    replies: [{ type: opened.type }],
  });

  const first = await terminalSocket(agentId);
  // The fake speaks only once this socket has its screen, so its first line is live output: a
  // program that spoke before the attach would rightly be in the replay instead.
  await first.waitFor('replay', 0, WAIT_MS);
  fs.writeFileSync(readyFile, '');
  await waitForLine(first, 'fake claude ready');
  lines.push({ send: { attach: 'first' }, replies: [shape(first.messages)] });

  first.messages.length = 0;
  first.send({ type: 'input', data: 'hello\r' });
  await waitForLine(first, 'fake claude heard [hello]');
  lines.push({ send: { type: 'input', data: 'hello\\r' }, replies: [shape(first.messages)] });

  const late = await terminalSocket(agentId);
  await waitForLine(late, 'fake claude heard [hello]');
  lines.push({ send: { attach: 'late' }, replies: [shape(late.messages)] });

  first.messages.length = 0;
  const closedFrom = conn.messages.length;
  first.send({ type: 'input', data: '/exit\r' });
  const closed = await conn.waitFor('terminalSessionClosed', closedFrom, WAIT_MS);
  await eventually(() => first.messages.some((frame) => frame.type === 'exit'), WAIT_MS);
  lines.push({
    send: { type: 'input', data: '/exit\\r' },
    await: ['terminalSessionClosed'],
    replies: [shape(first.messages), { type: closed.type, exitCode: closed.exitCode }],
  });
  first.close();
  late.close();
  return lines;
}

describe('TC-CONTRACT-TERMINAL-01 a launched agent in the board PTY', () => {
  it('launch, attach, type, late attach and exit match the golden recorded from the Node board', async () => {
    const actual = await session();
    if (RECORD) writeGolden(SESSION, actual);
    expect(actual).toEqual(readGolden(SESSION));
  }, 60_000);
});

describe('TC-CONTRACT-TERMINAL-02 a socket for an agent without a terminal', () => {
  it('is closed by the board', async () => {
    const socket = await terminalSocket(987_654);
    const info = await socket.closed;
    expect(info.reason).toBe('no terminal for agent');
  });
});

// TC-CONTRACT-TERM-ATTACHED-01 (task 3.5a, §12b.1.6): with terminal listed, the PTY must have been
// spawned by the Rust host, which prints its marker line on its own stdout.
describe.runIf(listedRustServices().has('terminal'))('TC-CONTRACT-TERM-ATTACHED-01', () => {
  it('with terminal listed the host printed its attached line after a launch', async () => {
    const from = conn.messages.length;
    conn.send({ type: 'launchAgent', directoryPath: board.workspace });
    const opened = await conn.waitFor('terminalSessionOpened', from, WAIT_MS);
    conn.send({ type: 'closeAgent', id: opened.agentId });
    await eventually(() => board.output().includes('pa-services: terminal attached'), WAIT_MS);
  }, 30_000);
});

function listedRustServices(): Set<string> {
  const raw = process.env.PIXEL_AGENTS_RUST_SERVICES ?? '';
  return new Set(
    raw
      .split(',')
      .map((name) => name.trim())
      .filter(Boolean),
  );
}
