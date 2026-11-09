import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';

import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import {
  accountsFromHomeNames,
  buildClaudeAccounts,
  ClaudeUsageScanner,
  parseClaudeUsageLine,
  parseSessionAccounts,
} from '../src/company/claudeUsage.js';
import { createUsageReader } from '../src/company/usagePage.js';
import { localDayKey, windowStartMs } from '../src/company/usageWindow.js';

// Local noon keeps every timestamp on the same calendar day whatever the test machine's zone.
const NOW = new Date(2026, 10, 9, 12, 0, 0).getTime();
const DAY_MS = 86_400_000;
const SESSION_A = '11111111-1111-4111-8111-111111111111';
const SESSION_B = '22222222-2222-4222-8222-222222222222';
const SESSION_C = '33333333-3333-4333-8333-333333333333';

interface LineSpec {
  session: string;
  id: string;
  request?: string;
  at: number;
  input?: number;
  output?: number;
  cacheRead?: number;
  cacheWrite?: number;
}

function assistantLine(spec: LineSpec): string {
  return JSON.stringify({
    parentUuid: null,
    isSidechain: false,
    type: 'assistant',
    sessionId: spec.session,
    requestId: spec.request ?? `req_${spec.id}`,
    timestamp: new Date(spec.at).toISOString(),
    message: {
      id: spec.id,
      model: 'claude-opus-5-5',
      content: [{ type: 'text', text: 'hi' }],
      usage: {
        input_tokens: spec.input ?? 10,
        output_tokens: spec.output ?? 20,
        cache_read_input_tokens: spec.cacheRead ?? 300,
        cache_creation_input_tokens: spec.cacheWrite ?? 40,
      },
    },
  });
}

let home: string;
let projects: string;

beforeEach(() => {
  home = fs.mkdtempSync(path.join(os.tmpdir(), 'usage-claude-'));
  projects = path.join(home, '.claude', 'projects');
  fs.mkdirSync(path.join(projects, 'proj-a'), { recursive: true });
});

afterEach(() => {
  fs.rmSync(home, { recursive: true, force: true });
});

function writeTranscript(rel: string, lines: string[], mtimeMs = NOW): string {
  const file = path.join(projects, rel);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, lines.map((line) => `${line}\n`).join(''));
  fs.utimesSync(file, mtimeMs / 1000, mtimeMs / 1000);
  return file;
}

const scanAll = (scanner: ClaudeUsageScanner, budgetBytes = 1 << 30) =>
  scanner.scan({
    projectsDir: projects,
    minMtimeMs: NOW - 30 * DAY_MS,
    windowMinMtimeMs: windowStartMs(7, NOW),
    budgetBytes,
    chunkBytes: 64,
  });

function requestsOf(scanner: ClaudeUsageScanner): number {
  return buildClaudeAccounts(scanner.buckets(), new Map(), [], '0000-00-00').reduce(
    (sum, row) => sum + row.requests,
    0,
  );
}

describe('TC-USAGE-01 parseClaudeUsageLine', () => {
  it('reads the four token buckets, the session, the time and a dedupe key', () => {
    const entry = parseClaudeUsageLine(
      assistantLine({ session: SESSION_A, id: 'msg_1', request: 'req_1', at: NOW }),
    );
    expect(entry).toEqual({
      key: 'msg_1:req_1',
      sessionId: SESSION_A,
      timestampMs: NOW,
      tokens: { input: 10, output: 20, cacheRead: 300, cacheWrite: 40 },
    });
  });

  it('ignores user lines, malformed JSON and all-zero synthetic usage', () => {
    expect(parseClaudeUsageLine(JSON.stringify({ type: 'user', sessionId: SESSION_A }))).toBeNull();
    expect(parseClaudeUsageLine('{"type":"assistant","usage": {')).toBeNull();
    const zero = { session: SESSION_A, id: 'msg_0', at: NOW, input: 0, output: 0 };
    expect(
      parseClaudeUsageLine(assistantLine({ ...zero, cacheRead: 0, cacheWrite: 0 })),
    ).toBeNull();
  });

  it('ignores an assistant line without a message id or a readable timestamp', () => {
    const noId = JSON.parse(assistantLine({ session: SESSION_A, id: 'x', at: NOW }));
    delete noId.message.id;
    expect(parseClaudeUsageLine(JSON.stringify(noId))).toBeNull();
    const badTime = JSON.parse(assistantLine({ session: SESSION_A, id: 'x', at: NOW }));
    badTime.timestamp = 'yesterday';
    expect(parseClaudeUsageLine(JSON.stringify(badTime))).toBeNull();
  });
});

describe('TC-USAGE-02 parseSessionAccounts', () => {
  it('reads both the {acc, pid} shape and the older plain-value shape', () => {
    const map = parseSessionAccounts(
      JSON.stringify({
        [SESSION_A]: { acc: '3', pid: 1234 },
        [SESSION_B]: '1',
        [SESSION_C]: { acc: 2, pid: 9 },
      }),
    );
    expect([...map.entries()]).toEqual([
      [SESSION_A, '3'],
      [SESSION_B, '1'],
      [SESSION_C, '2'],
    ]);
  });

  it('drops entries whose account is not a number and survives a malformed file', () => {
    const junk = JSON.stringify({ a: { acc: 'acc1' }, b: { pid: 1 }, c: null });
    expect(parseSessionAccounts(junk).size).toBe(0);
    expect(parseSessionAccounts('{ not json').size).toBe(0);
    expect(parseSessionAccounts('[1,2]').size).toBe(0);
  });
});

describe('TC-USAGE-03 accountsFromHomeNames', () => {
  it('lists configured accounts from the account file names only, numerically', () => {
    expect(
      accountsFromHomeNames([
        '.claude-acc2.xml',
        '.claude-acc10.xml',
        '.claude-acc1.xml',
        '.claude-active-acc',
        '.claude-acc.xml',
        '.claude.json',
      ]),
    ).toEqual(['1', '2', '10']);
  });
});

describe('TC-USAGE-04 ClaudeUsageScanner dedupe', () => {
  it('counts a message written on several lines, or into two files, once', async () => {
    const line = assistantLine({ session: SESSION_A, id: 'msg_1', at: NOW });
    writeTranscript(`proj-a/${SESSION_A}.jsonl`, [line, line, line]);
    writeTranscript(`proj-a/${SESSION_A}/subagents/agent-1.jsonl`, [
      line,
      assistantLine({ session: SESSION_A, id: 'msg_2', at: NOW, input: 5 }),
    ]);
    const scanner = new ClaudeUsageScanner();
    await scanAll(scanner);
    const tokens = { input: 15, output: 40, cacheRead: 600, cacheWrite: 80 };
    expect(buildClaudeAccounts(scanner.buckets(), new Map(), [], localDayKey(NOW))).toEqual([
      { sessions: 1, requests: 2, tokens, daily: [{ day: localDayKey(NOW), requests: 2, tokens }] },
    ]);
  });
});

describe('TC-USAGE-05 ClaudeUsageScanner incremental reads', () => {
  it('reads only the appended bytes and finishes a line split across two writes', async () => {
    const file = writeTranscript(`proj-a/${SESSION_A}.jsonl`, [
      assistantLine({ session: SESSION_A, id: 'msg_1', at: NOW }),
    ]);
    const scanner = new ClaudeUsageScanner();
    await scanAll(scanner);

    const next = assistantLine({ session: SESSION_A, id: 'msg_2', at: NOW, input: 1000 });
    fs.appendFileSync(file, next.slice(0, 30));
    await scanAll(scanner);
    expect(requestsOf(scanner)).toBe(1);

    fs.appendFileSync(file, `${next.slice(30)}\n`);
    const progress = await scanAll(scanner);
    expect(requestsOf(scanner)).toBe(2);
    expect(progress.complete).toBe(true);
    expect(progress.scannedBytes).toBe(fs.statSync(file).size);
  });

  it('starts a file over when it shrinks, without counting what it already saw twice', async () => {
    const file = writeTranscript(`proj-a/${SESSION_A}.jsonl`, [
      assistantLine({ session: SESSION_A, id: 'msg_1', at: NOW }),
      assistantLine({ session: SESSION_A, id: 'msg_2', at: NOW }),
    ]);
    const scanner = new ClaudeUsageScanner();
    await scanAll(scanner);
    fs.writeFileSync(file, `${assistantLine({ session: SESSION_A, id: 'msg_1', at: NOW })}\n`);
    await scanAll(scanner);
    expect(requestsOf(scanner)).toBe(2);
  });
});

describe('TC-USAGE-06 ClaudeUsageScanner work cap and window', () => {
  it('stops at the byte budget and reports the rest as unread until a later pass', async () => {
    const lines = Array.from({ length: 6 }, (_, index) =>
      assistantLine({ session: SESSION_A, id: `msg_${index}`, at: NOW }),
    );
    const file = writeTranscript(`proj-a/${SESSION_A}.jsonl`, lines);
    const size = fs.statSync(file).size;
    const scanner = new ClaudeUsageScanner();

    const first = await scanAll(scanner, Math.ceil(size / 3));
    expect(first.complete).toBe(false);
    expect(first.totalBytes).toBe(size);
    expect(first.scannedBytes).toBeLessThan(size);

    let progress = first;
    for (let pass = 0; pass < 5 && !progress.complete; pass += 1) {
      progress = await scanAll(scanner, Math.ceil(size / 3));
    }
    expect(progress.complete).toBe(true);
    expect(requestsOf(scanner)).toBe(6);
  });

  it('never opens a transcript last written before the oldest window', async () => {
    writeTranscript(
      `proj-a/${SESSION_B}.jsonl`,
      [assistantLine({ session: SESSION_B, id: 'old', at: NOW - 40 * DAY_MS })],
      NOW - 40 * DAY_MS,
    );
    const recent = writeTranscript(`proj-a/${SESSION_A}.jsonl`, [
      assistantLine({ session: SESSION_A, id: 'new', at: NOW }),
    ]);
    const scanner = new ClaudeUsageScanner();
    const progress = await scanAll(scanner);
    expect(progress.totalBytes).toBe(fs.statSync(recent).size);
    expect(requestsOf(scanner)).toBe(1);
  });

  it('answers an empty, complete scan when the projects folder does not exist', async () => {
    const scanner = new ClaudeUsageScanner();
    const progress = await scanner.scan({
      projectsDir: path.join(home, 'missing'),
      minMtimeMs: 0,
      windowMinMtimeMs: 0,
      budgetBytes: 1024,
      chunkBytes: 64,
    });
    expect(progress).toEqual({ complete: true, scannedBytes: 0, totalBytes: 0 });
  });
});

describe('TC-USAGE-07 buildClaudeAccounts', () => {
  it('maps sessions to accounts, keeps idle accounts at zero and puts unmapped sessions last', async () => {
    writeTranscript(`proj-a/${SESSION_A}.jsonl`, [
      assistantLine({ session: SESSION_A, id: 'a1', at: NOW - DAY_MS }),
      assistantLine({ session: SESSION_A, id: 'a2', at: NOW }),
    ]);
    writeTranscript(`proj-a/${SESSION_B}.jsonl`, [
      assistantLine({ session: SESSION_B, id: 'b1', at: NOW }),
    ]);
    writeTranscript(`proj-a/${SESSION_C}.jsonl`, [
      assistantLine({ session: SESSION_C, id: 'c-old', at: NOW - 10 * DAY_MS }),
    ]);
    const scanner = new ClaudeUsageScanner();
    await scanAll(scanner);

    const accounts = buildClaudeAccounts(
      scanner.buckets(),
      new Map([
        [SESSION_A, '3'],
        [SESSION_C, '1'],
      ]),
      ['1', '2'],
      localDayKey(windowStartMs(7, NOW)),
    );

    expect(accounts.map((row) => [row.account, row.requests, row.sessions])).toEqual([
      ['1', 0, 0],
      ['2', 0, 0],
      ['3', 2, 1],
      [undefined, 1, 1],
    ]);
    expect(accounts[2].daily.map((day) => day.day)).toEqual([
      localDayKey(NOW - DAY_MS),
      localDayKey(NOW),
    ]);
    expect(Object.keys(accounts[3])).not.toContain('account');
  });
});

describe('TC-USAGE-08 usage reader: Claude Code accounts', () => {
  const reader = () =>
    createUsageReader({
      command: () => ({ file: 'omp', args: [] }),
      cwd: home,
      home,
      now: () => NOW,
      logger: () => {},
    });

  it('scans the home transcripts, reads the session map and reports the window', async () => {
    writeTranscript(`proj-a/${SESSION_A}.jsonl`, [
      assistantLine({ session: SESSION_A, id: 'a1', at: NOW }),
    ]);
    writeTranscript(`proj-a/${SESSION_B}.jsonl`, [
      assistantLine({ session: SESSION_B, id: 'b1', at: NOW }),
    ]);
    fs.writeFileSync(
      path.join(home, '.claude-session-acc.json'),
      JSON.stringify({ [SESSION_A]: { acc: '2', pid: 1 } }),
    );
    fs.writeFileSync(path.join(home, '.claude-acc1.xml'), 'never read');
    fs.writeFileSync(path.join(home, '.claude-acc2.xml'), 'never read');

    const reply = await reader().claude(7, false);

    expect(reply).toMatchObject({
      generatedAt: new Date(NOW).toISOString(),
      days: 7,
      sinceAt: new Date(windowStartMs(7, NOW)).toISOString(),
      complete: true,
      lastActivityAt: new Date(NOW).toISOString(),
    });
    expect(reply.accounts.map((row) => [row.account, row.requests])).toEqual([
      ['1', 0],
      ['2', 1],
      [undefined, 1],
    ]);
  });

  it('treats a missing session map as no mapping: every session is unmapped', async () => {
    writeTranscript(`proj-a/${SESSION_A}.jsonl`, [
      assistantLine({ session: SESSION_A, id: 'a1', at: NOW }),
    ]);
    const reply = await reader().claude(30, false);
    expect(reply.accounts).toEqual([expect.objectContaining({ requests: 1 })]);
    expect(reply.accounts[0]).not.toHaveProperty('account');
  });
});

describe('TC-USAGE-09 usage windows', () => {
  it('starts a 7-day window at local midnight six days before today', () => {
    const start = new Date(windowStartMs(7, NOW));
    expect([start.getDate(), start.getHours(), start.getMinutes()]).toEqual([3, 0, 0]);
    expect(localDayKey(NOW)).toBe('2026-11-09');
  });
});
