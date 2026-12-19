/**
 * TC-CONTRACT-LIBRARY-01..03: the Library page (server/src/library/) over a seeded temp home, fake
 * claude / agy / ov programs and the proof route. Every skill, role, MCP file and session row is made
 * up here. Login is covered by refusals only (a real login opens a console window), on Windows.
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import {
  collectReplies,
  connect,
  type GoldenLine,
  httpRequest,
  type Message,
  type WsConn,
} from '../src/client.js';
import { type Board, launch } from '../src/launch.js';
import { normalize } from '../src/normalize.js';
import { readGolden, writeGolden } from '../src/record.js';

const GOLDEN_DIR = fileURLToPath(new URL('../golden/library/', import.meta.url));
const REQUESTS = path.join(GOLDEN_DIR, 'requests.jsonl');
const LOGIN = path.join(GOLDEN_DIR, 'login.jsonl');
const PROOFS = path.join(GOLDEN_DIR, 'proofs.jsonl');
const rid = (n: number) => `00000000-0000-4000-8000-0000000005${n.toString().padStart(2, '0')}`;
const RECORD = process.env.CONTRACT_RECORD === '1';
/** Skill group and source ids hash the temp home: they are never pinned, only their shape. */
const HASH24 = /\b[0-9a-f]{24}\b/g;

let board: Board;
let conn: WsConn;

function write(file: string, content: string): void {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, content);
}

function skill(
  home: string,
  root: string,
  name: string,
  description: string,
  body = 'Body\n',
): void {
  write(
    path.join(home, root, name, 'SKILL.md'),
    `---\nname: ${name}\ndescription: ${description}\n---\n${body}`,
  );
}

/** The home the board reads: skills, a role, MCP files, settings, credentials and sessions. */
function seed(home: string): void {
  skill(home, '.omp/agent/skills', 'alpha', 'Alpha for omp');
  skill(home, '.claude/skills', 'alpha', 'Alpha for Claude', 'Different body\n');
  skill(home, '.claude/skills', 'beta', 'Beta for Claude');
  write(
    path.join(home, '.claude/settings.json'),
    JSON.stringify(
      { permissions: { allow: ['Bash(ls)'], deny: ['Agent(Plan)'] }, model: 'sonnet' },
      null,
      2,
    ),
  );
  write(
    path.join(home, '.claude/agents/custom.md'),
    '---\nname: custom\ndescription: A custom role\nmodel: sonnet\neffort: high\ntools: Read, Grep\n---\nBody\n',
  );
  write(
    path.join(home, '.omp/agent/mcp.json'),
    JSON.stringify({
      mcpServers: { web: { url: 'https://user:secret@example.com:8443/mcp?token=abc' } },
    }),
  );
  write(
    path.join(home, '.claude.json'),
    JSON.stringify({ mcpServers: { fs: { command: '/usr/bin/fs-server' } } }),
  );
  write(path.join(home, '.claude/projects/p/s2.jsonl'), '{}\n');
  const agent = path.join(home, '.omp/agent');
  const credentials = new DatabaseSync(path.join(agent, 'agent.db'));
  credentials.exec(
    'CREATE TABLE auth_credentials (id INTEGER PRIMARY KEY, provider TEXT NOT NULL, credential_type TEXT NOT NULL, disabled_cause TEXT, updated_at);' +
      'CREATE TABLE auth_credential_blocks (credential_id INTEGER, blocked_until_ms INTEGER);' +
      "INSERT INTO auth_credentials VALUES (1, 'anthropic', 'oauth', NULL, '2026-01-02T00:00:00Z');",
  );
  credentials.close();
  const ledger = new DatabaseSync(path.join(agent, 'activity.db'));
  ledger.exec(
    'CREATE TABLE sessions (session_id TEXT PRIMARY KEY, pid INTEGER, cwd TEXT, agent_kind TEXT, agent_name TEXT, parent_id TEXT, session_file TEXT, started_at TEXT, last_seen TEXT, ended_at TEXT, state TEXT, heartbeat TEXT);' +
      'CREATE TABLE events (id INTEGER PRIMARY KEY, ts TEXT, session_id TEXT, kind TEXT, tool TEXT, path TEXT, path_key TEXT, repo TEXT, checkout TEXT, is_main_checkout INTEGER, branch TEXT, intent TEXT);' +
      "INSERT INTO sessions VALUES ('s2', 11, 'C:/work/other', 'claude', 'Helper', 'Main', NULL, '2026-02-01T09:00:00.000Z', '2026-02-01T09:30:00.000Z', NULL, 'running', NULL);" +
      "INSERT INTO events VALUES (1, '2026-02-01T09:05:00.000Z', 's2', 'edit', 'edit', 'c.ts', 'k:c.ts', 'other', 'C:/work/other', 0, 'feat', NULL);",
  );
  ledger.close();
}

/** A reply as a golden pins it: ids the board hashed from the temp home are masked. */
function mask<T>(value: T): T {
  return JSON.parse(JSON.stringify(value).replace(HASH24, '<hash>')) as T;
}

/** Sends one request and returns it with its normalized replies, as a golden line. */
async function exchange(send: Message, replies = 1): Promise<GoldenLine> {
  const got = await collectReplies(conn, { send }, replies);
  const normalized = normalize(got, {
    home: board.home,
    workspace: board.workspace,
    token: board.token,
    keep: [String(send.requestId)],
  });
  return mask({ send, replies: normalized as unknown[] });
}

/** The ids the live skills snapshot gives, for the preview requests that follow it. */
async function skillIds(): Promise<{ group: string; claudeSource: string }> {
  const [snapshot] = await collectReplies(conn, {
    send: { type: 'librarySnapshotRequest', requestId: rid(90), section: 'skills' },
  });
  const skills = snapshot.skills as {
    id: string;
    name: string;
    sources: { id: string; tool: string }[];
  }[];
  const alpha = skills.find((entry) => entry.name === 'alpha');
  return {
    group: String(alpha?.id),
    claudeSource: String(alpha?.sources.find((source) => source.tool === 'claude')?.id),
  };
}

async function requests(): Promise<GoldenLine[]> {
  const ids = await skillIds();
  const lines: GoldenLine[] = [];
  const ask = async (send: Message, replies = 1) => void lines.push(await exchange(send, replies));
  board.fakes?.configure('claude', {
    authStatus: {
      loggedIn: true,
      authMethod: 'oauth',
      subscriptionType: 'max',
      orgName: 'Acme',
      email: 'abcd@example.com',
    },
    mcpList: ['Checking MCP server health...', '', 'fs: /usr/bin/fs-server - √ Connected'],
  });
  board.fakes?.configure('agy', { models: ['MODEL', '-----', 'gemini-a', 'gemini-b'] });
  board.fakes?.configure('ov', {
    find: {
      result: { results: [{ uri: 'viking://a', summary: 'About a Bearer abc.def', score: 0.5 }] },
    },
  });
  await ask({
    type: 'librarySnapshotRequest',
    requestId: rid(1),
    section: 'accounts',
    refresh: true,
  });
  await ask({ type: 'librarySnapshotRequest', requestId: rid(2), section: 'skills' });
  await ask({ type: 'librarySkillPreviewRequest', requestId: rid(3), id: ids.group });
  await ask({
    type: 'librarySkillPreviewRequest',
    requestId: rid(4),
    id: ids.group,
    sourceId: ids.claudeSource,
  });
  await ask({ type: 'librarySkillPreviewRequest', requestId: rid(5), id: 'nope' });
  await ask({ type: 'librarySnapshotRequest', requestId: rid(6), section: 'claudeRoles' });
  await ask({ type: 'librarySnapshotRequest', requestId: rid(7), section: 'mcp' });
  await ask({ type: 'libraryMcpCheckRequest', requestId: rid(8), name: 'fs' });
  await ask({ type: 'libraryMcpCheckRequest', requestId: rid(9), name: 'missing' });
  await ask({ type: 'librarySnapshotRequest', requestId: rid(10), section: 'mcp' });
  await ask({ type: 'librarySnapshotRequest', requestId: rid(11), section: 'storage' });
  await ask({ type: 'libraryStorageSearchRequest', requestId: rid(12), kind: 'sessions' });
  await ask({
    type: 'libraryStorageSearchRequest',
    requestId: rid(13),
    kind: 'openViking',
    query: 'alpha',
  });
  await ask({
    type: 'libraryStorageSearchRequest',
    requestId: rid(14),
    kind: 'proofs',
    query: '__no_such_proof_file__',
  });
  await ask({ type: 'libraryWorkItemRestore', requestId: rid(15), workItemId: 'w-none' });
  await ask({
    type: 'librarySkillModeSet',
    requestId: rid(16),
    mode: 'name-only',
    names: ['beta'],
  });
  await ask({ type: 'librarySkillModeSet', requestId: rid(17), mode: 'off', names: ['beta'] });
  await ask({ type: 'libraryClaudeRoleSet', requestId: rid(18), name: 'custom', model: 'opus' }, 2);
  await ask({ type: 'libraryClaudeRoleSet', requestId: rid(19), name: 'custom', model: 'nope' });
  return lines;
}

async function loginRequests(): Promise<GoldenLine[]> {
  return [
    await exchange({ type: 'libraryAccountLogin', requestId: rid(40), tool: 'bash' }),
    await exchange({
      type: 'libraryAccountLogin',
      requestId: rid(41),
      tool: 'omp',
      provider: 'Not Valid',
    }),
    await exchange({
      type: 'libraryAccountLogin',
      requestId: rid(42),
      tool: 'omp',
      provider: 'openai',
    }),
  ];
}

interface ProofLine {
  request: { authorization: 'none' | 'wrong' | 'valid'; proofId: string };
  response: { status: number; contentType: string; body: unknown };
}

async function proofRoutes(): Promise<ProofLine[]> {
  const lines: ProofLine[] = [];
  for (const authorization of ['none', 'wrong', 'valid'] as const) {
    const header = { none: undefined, wrong: 'Bearer wrong-token', valid: `Bearer ${board.token}` }[
      authorization
    ];
    const response = await httpRequest(
      board,
      'GET',
      '/api/library/proofs/00000000-0000-4000-8000-00000000dead',
      header === undefined ? {} : { authorization: header },
    );
    lines.push({
      request: { authorization, proofId: '00000000-0000-4000-8000-00000000dead' },
      response: {
        status: response.status,
        contentType: response.contentType.split(';')[0],
        body: response.json,
      },
    });
  }
  return lines;
}

beforeAll(async () => {
  board = await launch({ fakes: ['claude', 'agy', 'ov'], setup: ({ home }) => seed(home) });
  conn = await connect(board);
}, 60_000);
afterAll(async () => {
  conn?.close();
  await board?.stop();
});

describe('TC-CONTRACT-LIBRARY-01 the Library requests against fakes', () => {
  it('replies match the golden recorded from the Node board', async () => {
    const actual = await requests();
    if (RECORD) writeGolden(REQUESTS, actual);
    expect(actual).toEqual(readGolden(REQUESTS));
  }, 60_000);

  it('the golden pins the page: accounts, merged skills, roles, MCP status, refusals and the two writes', () => {
    const golden = readGolden(REQUESTS);
    const types = golden.map((line) => (line.replies as Message[]).map((reply) => reply.type));
    expect(types).toEqual([
      ['libraryAccountsSnapshot'],
      ['librarySkillsSnapshot'],
      ['librarySkillPreview'],
      ['librarySkillPreview'],
      ['librarySkillPreview'],
      ['libraryClaudeRolesSnapshot'],
      ['libraryMcpSnapshot'],
      ['libraryCommandResult'],
      ['libraryCommandResult'],
      ['libraryMcpSnapshot'],
      ['libraryStorageSearchResult'],
      ['libraryStorageSearchResult'],
      ['libraryStorageSearchResult'],
      ['libraryStorageSearchResult'],
      ['libraryCommandResult'],
      ['libraryCommandResult'],
      ['libraryCommandResult'],
      ['libraryCommandResult', 'libraryClaudeRolesSnapshot'],
      ['libraryCommandResult'],
    ]);
    expect(golden[14].replies[0]).toMatchObject({
      ok: false,
      reason: 'Không tìm thấy việc đã lưu trữ để khôi phục.',
    });
    expect(golden[17].replies[0]).toMatchObject({
      command: 'setClaudeRole',
      ok: true,
      target: 'custom',
    });
  });
});

describe.runIf(process.platform === 'win32')(
  'TC-CONTRACT-LIBRARY-02 login refusals (Windows)',
  () => {
    it('replies match the golden recorded from the Node board', async () => {
      const actual = await loginRequests();
      if (RECORD) writeGolden(LOGIN, actual);
      expect(actual).toEqual(readGolden(LOGIN));
    });
  },
);

describe('TC-CONTRACT-LIBRARY-03 the proof route', () => {
  it('refuses a missing or wrong token and answers 404 for an unknown proof, as the golden says', async () => {
    const actual = await proofRoutes();
    if (RECORD) write(PROOFS, actual.map((line) => JSON.stringify(line)).join('\n') + '\n');
    const golden = fs
      .readFileSync(PROOFS, 'utf-8')
      .split('\n')
      .filter((line) => line.trim() !== '')
      .map((line) => JSON.parse(line) as ProofLine);
    expect(actual).toEqual(golden);
    expect(golden.map((line) => line.response.status)).toEqual([401, 401, 404]);
  });
});

// TC-CONTRACT-LIB-ATTACHED-01 (task 3.4, §12b.1.6): with library listed, a library request must have
// been served by the Rust host, which prints its marker line on its own stdout.
describe.runIf(listedRustServices().has('library'))('TC-CONTRACT-LIB-ATTACHED-01', () => {
  it('with library listed the host printed its attached line after a library request', async () => {
    await collectReplies(conn, {
      send: { type: 'librarySkillPreviewRequest', requestId: rid(91), id: 'nope' },
    });
    expect(board.output()).toContain('pa-services: library attached');
  });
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
