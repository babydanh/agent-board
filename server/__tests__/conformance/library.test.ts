/**
 * Conformance suite of the Library family (design §12b.2 F, §12b.4.4; task 3.4): one set of cases
 * run against every implementation of the library seam (`handle`, `socketClosed`,
 * `resolveProofPath`). Node's replies are the reference the stub + Rust must equal. Every case
 * reads one fake home (skills, MCP files, Claude roles and settings, agent.db, activity.db, a few
 * transcripts) and runs the CLIs the Library calls (claude, agy, ov) as contract fakes on a PATH
 * that holds nothing else, so nothing of the operator's machine is touched.
 */
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { DatabaseSync } from 'node:sqlite';

import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';

import { fakeEnv, type Fakes, installFakes } from '../../../contract/src/fakes.js';
import type { ServerMessage } from '../../../core/src/messages.js';
import { librarySlice } from '../../src/clientMessageHandler.js';
import { handleLibraryMessage } from '../../src/library/handler.js';
import { registerWorkItemService } from '../../src/library/workItemRegistry.js';
import { type LibrarySeam, rustLibrary } from '../../src/rust/library.js';
import { RustRpcClient, RustRpcError } from '../../src/rust/rpcClient.js';
import { setRustSlices } from '../../src/rust/slices.js';
import { hasRust, type RustServe, startServe, stopServe } from './rustServe.js';

// Passes through to Node's handler; the swap test checks it is never called when `library` is listed.
vi.mock('../../src/library/handler.js', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../src/library/handler.js')>();
  return { ...actual, handleLibraryMessage: vi.fn(actual.handleLibraryMessage) };
});

type Reply = Record<string, unknown>;
const rid = (n: number) => `00000000-0000-4000-8000-0000000003${n.toString().padStart(2, '0')}`;
const GENERIC_FAILURE = 'Không thể hoàn thành yêu cầu Thư viện.';

function pathKey(env: NodeJS.ProcessEnv): string {
  return Object.keys(env).find((key) => key.toUpperCase() === 'PATH') ?? 'PATH';
}

/** What one implementation runs against. */
interface LibraryWorld {
  root: string;
  home: string;
  fakes: Fakes;
  /** The environment of whoever runs the Library: the fake home, the fakes as the only PATH. */
  env: NodeJS.ProcessEnv;
}

/** A work item service as the Library's archive search and restore see it. */
interface FakeArchive {
  archivedItems(): readonly Record<string, unknown>[];
  restore(id: string): Promise<void>;
}

interface LibraryImplementation {
  name: string;
  /** Node's replies are recorded as the reference; every other implementation must equal them. */
  reference: boolean;
  start(world: LibraryWorld): Promise<LibrarySeam>;
  /** Registers a work item service in the registry the implementation's archive calls read. */
  registerArchive(service: FakeArchive): Promise<void>;
  stop(): Promise<void>;
}

function write(file: string, content: string): void {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, content);
}

function skill(home: string, root: string, dir: string, front: string, body = 'Body\n'): string {
  const file = path.join(home, root, dir, 'SKILL.md');
  write(file, `---\n${front}\n---\n${body}`);
  return file;
}

/** Skills, plugins, roles, MCP files and databases of the read-only cases. */
function buildReadHome(home: string): void {
  skill(
    home,
    '.omp/agent/skills',
    'alpha',
    'name: alpha\ndescription: >\n  Folded alpha\n  description.',
  );
  skill(
    home,
    '.omp/agent/skills',
    'beta',
    'name: "Beta Skill"\ndescription: "Quoted beta\n  continues here"',
  );
  skill(
    home,
    '.claude/skills',
    'alpha',
    'name: alpha\ndescription: Alpha for Claude',
    'Different body\n',
  );
  skill(
    home,
    '.claude/skills',
    'big',
    'name: big\ndescription: Big one',
    'x'.repeat(70 * 1024) + '\n',
  );
  skill(
    home,
    '.agents/skills',
    'ignored-tool',
    'name: ignored-tool\ndescription: Ignored by omp config',
  );
  skill(
    home,
    '.claude/skills/synced/acct1',
    'synced-skill',
    'name: synced-skill\ndescription: Synced from Claude.ai',
  );
  skill(
    home,
    '.claude/plugins/cache/market/plug/1.0.0/skills',
    'pskill',
    'name: pskill\ndescription: From a plugin',
  );
  write(path.join(home, '.omp/agent/config.yml'), 'skills:\n  ignoredSkills:\n    - "ignored-*"\n');
  write(
    path.join(home, '.claude/settings.json'),
    JSON.stringify(
      {
        enabledPlugins: { 'plug@market': true, 'off@market': false },
        skillOverrides: { alpha: { mode: 'name-only' } },
        permissions: { deny: ['Agent(Plan)'] },
        model: 'sonnet',
      },
      null,
      2,
    ),
  );
  write(
    path.join(home, '.claude/plugins/installed_plugins.json'),
    JSON.stringify({ plugins: { 'plug@market': [{ version: '1.0.0' }] } }),
  );
  write(
    path.join(home, '.claude/agents/custom.md'),
    '---\nname: custom\ndescription: A custom role\nmodel: sonnet\neffort: high\ntools: Read, Grep\n---\nBody\n',
  );
  write(
    path.join(home, '.claude/plugins/cache/market/plug/1.0.0/agents/helper.md'),
    '---\nname: helper\ndescription: Plugin helper\ntools:\n  - Read\n  - Write\n---\nBody\n',
  );
  write(
    path.join(home, '.omp/agent/mcp.json'),
    JSON.stringify({
      mcpServers: {
        fs: { command: 'C:\\tools\\fs-server.exe', args: [] },
        web: { url: 'https://user:secret@example.com:8443/mcp?token=abc' },
        events: { url: 'https://example.com/sse' },
        bad: { foo: 1 },
      },
    }),
  );
  write(
    path.join(home, '.claude.json'),
    JSON.stringify({
      mcpServers: {
        fs: { command: '/usr/bin/fs-server' },
        docs: { type: 'http', url: 'http://localhost:3000/docs' },
      },
      projects: { 'C:/work/app': { mcpServers: { local: { command: 'node' } } } },
    }),
  );
  write(
    path.join(home, '.claude/plugins/cache/market/plug/1.0.0/.mcp.json'),
    JSON.stringify({ mcpServers: { plugmcp: { command: 'plug-mcp' } } }),
  );
  write(path.join(home, '.gemini/config/mcp_config.json'), '{not json');
  writeAgentDb(home);
  writeActivityDb(home);
  write(path.join(home, '.omp/agent/sessions/proj/2026-01-05_s1.jsonl'), '{}\n');
  write(path.join(home, '.claude/projects/p/s2.jsonl'), '{}\n');
}

function writeAgentDb(home: string): void {
  const file = path.join(home, '.omp/agent/agent.db');
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const db = new DatabaseSync(file);
  db.exec(
    'CREATE TABLE auth_credentials (id INTEGER PRIMARY KEY, provider TEXT NOT NULL, credential_type TEXT NOT NULL, disabled_cause TEXT, updated_at);' +
      'CREATE TABLE auth_credential_blocks (credential_id INTEGER, blocked_until_ms INTEGER);',
  );
  db.exec(
    "INSERT INTO auth_credentials VALUES (1, 'anthropic', 'oauth', NULL, '2026-01-02T00:00:00Z');" +
      "INSERT INTO auth_credentials VALUES (2, 'openai', 'api_key', 'revoked', 1700000000);" +
      'INSERT INTO auth_credential_blocks VALUES (1, 1790000000000);',
  );
  db.close();
}

function writeActivityDb(home: string): void {
  const file = path.join(home, '.omp/agent/activity.db');
  const db = new DatabaseSync(file);
  db.exec(
    'CREATE TABLE sessions (session_id TEXT PRIMARY KEY, pid INTEGER, cwd TEXT, agent_kind TEXT, agent_name TEXT, parent_id TEXT, session_file TEXT, started_at TEXT, last_seen TEXT, ended_at TEXT, state TEXT, heartbeat TEXT);' +
      'CREATE TABLE events (id INTEGER PRIMARY KEY, ts TEXT, session_id TEXT, kind TEXT, tool TEXT, path TEXT, path_key TEXT, repo TEXT, checkout TEXT, is_main_checkout INTEGER, branch TEXT, intent TEXT);',
  );
  db.exec(
    "INSERT INTO sessions VALUES ('s1', 10, 'C:/work/app', 'main', 'Main', NULL, NULL, '2026-01-05T10:00:00.000Z', '2026-01-05T11:00:00.000Z', '2026-01-05T11:30:00.000Z', 'ended', NULL);" +
      "INSERT INTO sessions VALUES ('s2', 11, 'C:/work/other', 'claude', 'Helper', 'Main', NULL, '2026-02-01T09:00:00.000Z', '2026-02-01T09:30:00.000Z', NULL, 'running', NULL);" +
      "INSERT INTO sessions VALUES ('s3', 12, NULL, 'sub', NULL, 'Main', NULL, NULL, '2026-03-01T00:00:00.000Z', NULL, NULL, NULL);" +
      "INSERT INTO events VALUES (1, '2026-01-05T10:01:00.000Z', 's1', 'edit', 'edit', 'a.ts', 'k:a.ts', 'app', 'C:/work/app', 1, 'main', NULL);" +
      "INSERT INTO events VALUES (2, '2026-01-05T10:02:00.000Z', 's1', 'write', 'write', 'b.ts', 'k:b.ts', 'app', 'C:/work/app', 1, 'main', NULL);" +
      "INSERT INTO events VALUES (3, '2026-01-05T10:03:00.000Z', 's1', 'read', 'read', 'a.ts', 'k:a.ts', 'app', 'C:/work/app', 1, 'main', NULL);" +
      "INSERT INTO events VALUES (4, '2026-02-01T09:05:00.000Z', 's2', 'edit', 'edit', 'c.ts', 'k:c.ts', 'other', 'C:/work/other', 0, 'feat', NULL);",
  );
  db.close();
}

const RUN_ROOT = path.join(os.tmpdir(), `pa-conformance-library-${process.pid}`);

async function createWorld(): Promise<LibraryWorld> {
  // The same path for every world of this run: skill source ids and file paths hash or print it, so a
  // second implementation only equals Node's replies when it runs under the same folder.
  fs.rmSync(RUN_ROOT, { recursive: true, force: true });
  fs.mkdirSync(RUN_ROOT, { recursive: true });
  const root = fs.realpathSync(RUN_ROOT);
  const home = path.join(root, 'home');
  fs.mkdirSync(home, { recursive: true });
  const fakes = installFakes(path.join(root, 'fake'), ['claude', 'agy', 'ov']);
  const base = { ...process.env };
  delete base[pathKey(base)];
  const env = { ...fakeEnv({ ...base, HOME: home, USERPROFILE: home }, fakes) };
  return { root, home, fakes, env };
}

/** Applies env to this process while one Node implementation runs; the returned function undoes it. */
function applyEnv(env: NodeJS.ProcessEnv): () => void {
  const saved = new Map<string, string | undefined>();
  for (const key of [
    'HOME',
    'USERPROFILE',
    pathKey(process.env),
    'CONTRACT_FAKES_DIR',
    'CONTRACT_FAKES_NODE',
    'CONTRACT_FAKES_STATE',
  ]) {
    saved.set(key, process.env[key]);
    process.env[key] = env[key];
  }
  return () => {
    for (const [key, value] of saved) {
      if (value === undefined) delete process.env[key];
      else process.env[key] = value;
    }
  };
}

/** One socket's conversation with a seam. */
function socket(seam: LibrarySeam, socketId: string, privileged = true) {
  const inbox: Reply[] = [];
  const send = (message: ServerMessage) => void inbox.push(message as unknown as Reply);
  return {
    inbox,
    send,
    claims: (msg: Record<string, unknown>) => seam.handle(msg, send, { privileged, socketId }),
    /** Sends a request and waits for `count` more replies. */
    async ask(msg: Record<string, unknown>, count = 1): Promise<Reply[]> {
      const before = inbox.length;
      expect(seam.handle(msg, send, { privileged, socketId })).toBe(true);
      await vi.waitFor(() => expect(inbox.length - before).toBeGreaterThanOrEqual(count), {
        timeout: 20_000,
        interval: 25,
      });
      return inbox.slice(before, before + count);
    },
  };
}

/** `startServe` for `library`, its client reconnected as Node generation `generation` (the host
 * always names one; Rust runs no request for a peer without it). */
async function startLibraryServe(env: NodeJS.ProcessEnv, generation = 1): Promise<RustServe> {
  const rust = await startServe(env, 'library');
  rust.client.close();
  const client = await RustRpcClient.connect({
    endpoint: rust.endpoint,
    secret: rust.secret,
    generation,
  });
  return { ...rust, client };
}

function libraryConformance(implementation: LibraryImplementation): void {
  /** Records the reference value, or checks this one equals it. */
  const same = (key: string, value: unknown) => {
    if (implementation.reference) reference.set(key, value);
    else expect(value).toEqual(reference.get(key));
  };

  describe(`library conformance: ${implementation.name}, reads`, () => {
    let world: LibraryWorld;
    let seam: LibrarySeam;
    let sock: ReturnType<typeof socket>;
    const claudeCalls = () => world.fakes.calls('claude').map((call) => call.args.join(' '));

    beforeAll(async () => {
      world = await createWorld();
      buildReadHome(world.home);
      world.fakes.configure('claude', {
        authStatus: {
          loggedIn: true,
          authMethod: 'oauth',
          subscriptionType: 'max',
          orgName: 'Acme',
          email: 'abcd@example.com',
        },
        mcpList: [
          'Checking MCP server health...',
          '',
          'fs: C:\\tools\\fs-server.exe - √ Connected',
          'plugmcp: plug-mcp - ✗ Failed to connect',
          'docs: http://localhost:3000/docs (HTTP) - ! Needs authentication',
        ],
      });
      world.fakes.configure('agy', { models: ['MODEL', '-----', 'gemini-a', 'gemini-b', ''] });
      seam = await implementation.start(world);
      sock = socket(seam, 'sock-reads');
    }, 600_000);

    afterAll(async () => {
      await implementation.stop();
      fs.rmSync(world.root, { recursive: true, force: true });
    });

    it('TC-CONF-LIB-01 accounts: claude from its CLI, agy from its models, omp from agent.db', async () => {
      const [reply] = await sock.ask({
        type: 'librarySnapshotRequest',
        requestId: rid(1),
        section: 'accounts',
      });
      expect(reply).toMatchObject({
        type: 'libraryAccountsSnapshot',
        requestId: rid(1),
        accounts: [
          {
            tool: 'claude',
            loggedIn: true,
            authMethod: 'oauth',
            subscriptionType: 'max',
            orgName: 'Acme',
            email: 'ab***@example.com',
          },
          { tool: 'agy', loggedIn: true, modelCount: 2 },
          {
            tool: 'omp',
            loggedIn: true,
            providers: ['anthropic', 'openai'],
            updatedAt: '2026-01-02T00:00:00Z',
            credentials: [
              {
                provider: 'anthropic',
                credentialType: 'oauth',
                disabled: false,
                updatedAt: '2026-01-02T00:00:00Z',
                blockedUntilMs: 1790000000000,
              },
              {
                provider: 'openai',
                credentialType: 'api_key',
                disabled: true,
                disabledCause: 'revoked',
                updatedAt: '1700000000',
              },
            ],
          },
        ],
      });
      expect(JSON.stringify(reply)).not.toContain('abcd@');
      same('accounts', reply);
    });

    it('TC-CONF-LIB-02 accounts: a second read inside the window is cached, refresh reads again', async () => {
      const before = claudeCalls().length;
      await sock.ask({ type: 'librarySnapshotRequest', requestId: rid(2), section: 'accounts' });
      expect(claudeCalls().length).toBe(before);
      await sock.ask({
        type: 'librarySnapshotRequest',
        requestId: rid(3),
        section: 'accounts',
        refresh: true,
      });
      expect(claudeCalls().length).toBe(before + 1);
    });

    it('TC-CONF-LIB-03 accounts: a claude that fails, an agy without models, a missing agent.db', async () => {
      world.fakes.configure('claude', { authExit: 1 });
      world.fakes.configure('agy', { models: [] });
      fs.renameSync(
        path.join(world.home, '.omp/agent/agent.db'),
        path.join(world.home, '.omp/agent/agent.db.off'),
      );
      try {
        const [reply] = await sock.ask({
          type: 'librarySnapshotRequest',
          requestId: rid(4),
          section: 'accounts',
          refresh: true,
        });
        expect(reply).toMatchObject({
          accounts: [
            {
              tool: 'claude',
              loggedIn: false,
              reason: 'Không thể đọc trạng thái đăng nhập Claude Code.',
            },
            { tool: 'agy', loggedIn: false },
            { tool: 'omp', loggedIn: false, providers: [], credentials: [] },
          ],
        });
        same('accounts failing', reply);
      } finally {
        fs.renameSync(
          path.join(world.home, '.omp/agent/agent.db.off'),
          path.join(world.home, '.omp/agent/agent.db'),
        );
        world.fakes.configure('claude', {
          authStatus: {
            loggedIn: true,
            authMethod: 'oauth',
            subscriptionType: 'max',
            orgName: 'Acme',
            email: 'abcd@example.com',
          },
          mcpList: [
            'Checking MCP server health...',
            '',
            'fs: C:\\tools\\fs-server.exe - √ Connected',
            'plugmcp: plug-mcp - ✗ Failed to connect',
            'docs: http://localhost:3000/docs (HTTP) - ! Needs authentication',
          ],
        });
        world.fakes.configure('agy', { models: ['MODEL', '-----', 'gemini-a', 'gemini-b', ''] });
      }
    });

    it('TC-CONF-LIB-04 skills: grouped by name across omp, Claude, agents, synced and plugins', async () => {
      const [reply] = await sock.ask({
        type: 'librarySnapshotRequest',
        requestId: rid(5),
        section: 'skills',
      });
      const skills = reply.skills as Reply[];
      expect(skills.map((s) => s.name)).toEqual([
        'alpha',
        'Beta Skill',
        'big',
        'ignored-tool',
        'pskill',
        'synced-skill',
      ]);
      expect(skills[0]).toMatchObject({
        name: 'alpha',
        description: 'Folded alpha description.',
        tools: ['omp', 'claude'],
        claudeMode: 'name-only',
        hasContentDifferences: true,
        preferredSource: 'omp',
      });
      expect(skills[1]).toMatchObject({
        description: 'Quoted beta continues here',
        tools: ['omp'],
      });
      expect(skills[3]).toMatchObject({ tools: [], ignoredTools: ['omp'] });
      expect(skills[4]).toMatchObject({ plugin: 'plug', tools: ['claude'] });
      expect(skills[5].sources).toMatchObject([{ tool: 'claude', kind: 'claude-ai-sync' }]);
      expect(reply.reason).toBeUndefined();
      same('skills', reply);
    });

    it('TC-CONF-LIB-05 skill preview: by id, by source, cut at 64 KiB, unknown id refused', async () => {
      const [list] = await sock.ask({
        type: 'librarySnapshotRequest',
        requestId: rid(6),
        section: 'skills',
      });
      const skills = list.skills as { id: string; name: string; sources: { id: string }[] }[];
      const alpha = skills.find((s) => s.name === 'alpha')!;
      const big = skills.find((s) => s.name === 'big')!;
      const [plain] = await sock.ask({
        type: 'librarySkillPreviewRequest',
        requestId: rid(7),
        id: alpha.id,
      });
      expect(plain).toMatchObject({ type: 'librarySkillPreview', id: alpha.id, truncated: false });
      expect(String(plain.content)).toContain('Folded alpha');
      const [source] = await sock.ask({
        type: 'librarySkillPreviewRequest',
        requestId: rid(8),
        id: alpha.id,
        sourceId: alpha.sources[1].id,
      });
      expect(source).toMatchObject({ sourceId: alpha.sources[1].id, truncated: false });
      expect(String(source.content)).toContain('Alpha for Claude');
      const [cut] = await sock.ask({
        type: 'librarySkillPreviewRequest',
        requestId: rid(9),
        id: big.id,
      });
      expect(cut).toMatchObject({ truncated: true });
      expect(String(cut.content).length).toBe(64 * 1024);
      const [unknown] = await sock.ask({
        type: 'librarySkillPreviewRequest',
        requestId: rid(10),
        id: 'nope',
      });
      expect(unknown).toEqual({
        type: 'librarySkillPreview',
        requestId: rid(10),
        id: 'nope',
        content: '',
        truncated: false,
        reason: 'Không tìm thấy skill để xem trước.',
      });
      same('preview', [plain, source, cut, unknown]);
    });

    it('TC-CONF-LIB-06 claude roles: built-ins, user roles and the plugin roles', async () => {
      const [reply] = await sock.ask({
        type: 'librarySnapshotRequest',
        requestId: rid(11),
        section: 'claudeRoles',
      });
      const roles = reply.roles as Reply[];
      expect(roles.map((r) => r.id)).toEqual([
        'builtin:Explore',
        'builtin:Plan',
        'builtin:general-purpose',
        'user:custom',
        'plugin:plug:helper',
      ]);
      expect(roles[1]).toMatchObject({ enabled: false });
      expect(roles[3]).toMatchObject({ model: 'sonnet', effort: 'high', writesFiles: false });
      expect(roles[4]).toMatchObject({
        name: 'plug:helper',
        source: 'plugin',
        writesFiles: true,
        editable: false,
      });
      same('roles', reply);
    });

    it('TC-CONF-LIB-07 mcp: merged servers, the endpoint without credentials, one bad file reported', async () => {
      const [reply] = await sock.ask({
        type: 'librarySnapshotRequest',
        requestId: rid(12),
        section: 'mcp',
      });
      const servers = reply.servers as Reply[];
      expect(servers.map((s) => s.name)).toEqual([
        'fs',
        'web',
        'events',
        'docs',
        'local (app)',
        'plugmcp',
      ]);
      expect(servers[0]).toMatchObject({
        tools: ['omp', 'claude'],
        transport: 'stdio',
        commandName: 'fs-server.exe',
        status: 'unchecked',
      });
      expect(servers[1]).toMatchObject({
        transport: 'http',
        endpoint: 'https://example.com:8443/mcp',
      });
      expect(servers[2]).toMatchObject({ transport: 'sse' });
      expect(JSON.stringify(reply)).not.toContain('secret');
      expect(reply.reason).toBe(
        'Đã bỏ qua cấu hình MCP không hợp lệ: ~/.gemini/config/mcp_config.json.',
      );
      same('mcp', reply);
    });

    it('TC-CONF-LIB-08 mcp check: claude mcp list sets the status of its servers, the next snapshot shows it', async () => {
      const [ok] = await sock.ask({
        type: 'libraryMcpCheckRequest',
        requestId: rid(13),
        name: 'fs',
      });
      expect(ok).toEqual({
        type: 'libraryCommandResult',
        requestId: rid(13),
        command: 'checkMcp',
        ok: true,
        target: 'fs',
      });
      const [reply] = await sock.ask({
        type: 'librarySnapshotRequest',
        requestId: rid(14),
        section: 'mcp',
      });
      const status = Object.fromEntries((reply.servers as Reply[]).map((s) => [s.name, s.status]));
      expect(status).toMatchObject({
        fs: 'connected',
        docs: 'error',
        plugmcp: 'error',
        'local (app)': 'unchecked',
      });
      const [missing] = await sock.ask({
        type: 'libraryMcpCheckRequest',
        requestId: rid(15),
        name: 'ghost',
      });
      expect(missing).toEqual({
        type: 'libraryCommandResult',
        requestId: rid(15),
        command: 'checkMcp',
        ok: false,
        reason: 'Không tìm thấy máy chủ MCP cần kiểm tra.',
      });
      world.fakes.configure('claude', { mcpExit: 1 });
      const [failed] = await sock.ask({
        type: 'libraryMcpCheckRequest',
        requestId: rid(16),
        name: 'fs',
      });
      expect(failed).toMatchObject({
        ok: false,
        reason: 'Không thể kiểm tra kết nối MCP bằng Claude.',
      });
      same('mcp check', [ok, reply, missing, failed]);
    });

    it('TC-CONF-LIB-09 storage: no archived work item service registered means no results', async () => {
      const [reply] = await sock.ask({
        type: 'librarySnapshotRequest',
        requestId: rid(17),
        section: 'storage',
      });
      expect(reply).toEqual({
        type: 'libraryStorageSearchResult',
        requestId: rid(17),
        kind: 'workItems',
        results: [],
      });
    });

    it('TC-CONF-LIB-10 storage: archive search through the registered services, then restore', async () => {
      const restored: string[] = [];
      const old = '2025-01-01T00:00:00.000Z';
      await implementation.registerArchive({
        archivedItems: () => [
          {
            id: 'w1',
            text: 'Old finished job',
            status: 'done',
            updatedAt: old,
            repo: 'app',
            agent: 'Helper',
            assignee: { kind: 'pane', paneId: 'p1' },
            reason: 'finished',
          },
          {
            id: 'w2',
            text: 'Fresh job',
            status: 'done',
            updatedAt: new Date().toISOString(),
            repo: 'app',
            assignee: { kind: 'pane', paneId: 'p2' },
            reason: 'fresh',
          },
          {
            id: 'w3',
            text: 'Restored job',
            status: 'failed',
            updatedAt: old,
            restoredAt: '2025-06-01T00:00:00.000Z',
            assignee: { kind: 'session', sessionId: 'sess-9' },
            reason: 'x',
          },
          {
            id: 'w4',
            text: 'Another old one',
            status: 'dismissed',
            updatedAt: old,
            repo: 'other',
            assignee: { kind: 'session', sessionId: 'sess-4' },
            reason: 'dropped',
          },
        ],
        restore: async (id) => void restored.push(id),
      });
      const [all] = await sock.ask({
        type: 'libraryStorageSearchRequest',
        requestId: rid(18),
        kind: 'workItems',
      });
      expect((all.results as Reply[]).map((r) => r.id)).toEqual(['w1', 'w4']);
      expect((all.results as Reply[])[0]).toEqual({
        id: 'w1',
        kind: 'workItems',
        title: 'Old finished job',
        description: 'finished',
        repo: 'app',
        assignee: 'Helper',
        status: 'done',
        timestamp: old,
      });
      const [byQuery] = await sock.ask({
        type: 'libraryStorageSearchRequest',
        requestId: rid(19),
        kind: 'workItems',
        query: 'SESS-4',
      });
      expect((byQuery.results as Reply[]).map((r) => r.id)).toEqual(['w4']);
      const [byRepo] = await sock.ask({
        type: 'libraryStorageSearchRequest',
        requestId: rid(20),
        kind: 'workItems',
        repo: 'APP',
      });
      expect((byRepo.results as Reply[]).map((r) => r.id)).toEqual(['w1']);
      const [done] = await sock.ask({
        type: 'libraryWorkItemRestore',
        requestId: rid(21),
        workItemId: 'w4',
      });
      expect(done).toEqual({
        type: 'libraryCommandResult',
        requestId: rid(21),
        command: 'restoreWorkItem',
        ok: true,
        target: 'w4',
      });
      expect(restored).toEqual(['w4']);
      const [missing] = await sock.ask({
        type: 'libraryWorkItemRestore',
        requestId: rid(22),
        workItemId: 'w-none',
      });
      expect(missing).toEqual({
        type: 'libraryCommandResult',
        requestId: rid(22),
        command: 'restoreWorkItem',
        ok: false,
        reason: 'Không tìm thấy việc đã lưu trữ để khôi phục.',
      });
      same('archive', [all, byQuery, byRepo, done, missing]);
    });

    it('TC-CONF-LIB-11 storage: a restore that fails answers the generic reason', async () => {
      await implementation.registerArchive({
        archivedItems: () => [
          {
            id: 'w9',
            text: 'Broken',
            status: 'done',
            updatedAt: '2025-01-01T00:00:00.000Z',
            assignee: { kind: 'pane' },
            reason: 'r',
          },
        ],
        restore: async () => {
          throw new Error('disk full');
        },
      });
      const [reply] = await sock.ask({
        type: 'libraryWorkItemRestore',
        requestId: rid(23),
        workItemId: 'w9',
      });
      expect(reply).toEqual({
        type: 'libraryCommandResult',
        requestId: rid(23),
        command: 'restoreWorkItem',
        ok: false,
        reason: GENERIC_FAILURE,
      });
    });

    it('TC-CONF-LIB-12 storage: sessions from activity.db with filters and transcript paths', async () => {
      const [all] = await sock.ask({
        type: 'libraryStorageSearchRequest',
        requestId: rid(24),
        kind: 'sessions',
      });
      const results = all.results as Reply[];
      expect(results.map((r) => r.id)).toEqual(['session:s3', 'session:s2', 'session:s1']);
      const s1 = results.find((r) => r.id === 'session:s1')!;
      expect(s1).toMatchObject({
        kind: 'sessions',
        title: 'main · Main',
        repo: 'app',
        cwd: 'C:/work/app',
        editedFileCount: 2,
        status: 'ended',
        timestamp: '2026-01-05T10:00:00.000Z',
        description: '2026-01-05T10:00:00.000Z — 2026-01-05T11:30:00.000Z',
      });
      expect(String(s1.transcriptPath)).toContain('2026-01-05_s1.jsonl');
      const [byType] = await sock.ask({
        type: 'libraryStorageSearchRequest',
        requestId: rid(25),
        kind: 'sessions',
        agentType: 'claude',
      });
      expect((byType.results as Reply[]).map((r) => r.id)).toEqual(['session:s2']);
      const [byRange] = await sock.ask({
        type: 'libraryStorageSearchRequest',
        requestId: rid(26),
        kind: 'sessions',
        from: '2026-01-01',
        to: '2026-01-31',
      });
      expect((byRange.results as Reply[]).map((r) => r.id)).toEqual(['session:s1']);
      const [byRepo] = await sock.ask({
        type: 'libraryStorageSearchRequest',
        requestId: rid(27),
        kind: 'sessions',
        repo: 'OTHER',
        query: 'helper',
      });
      expect((byRepo.results as Reply[]).map((r) => r.id)).toEqual(['session:s2']);
      const [badDate] = await sock.ask({
        type: 'libraryStorageSearchRequest',
        requestId: rid(28),
        kind: 'sessions',
        from: 'not-a-date',
      });
      expect(badDate.results).toEqual([]);
      same('sessions', [all, byType, byRange, byRepo, badDate]);
    });

    it('TC-CONF-LIB-13 storage: OpenViking through the ov CLI, JSON and plain lines, a failing ov', async () => {
      world.fakes.configure('ov', {
        find: {
          result: {
            results: [
              { uri: 'viking://a', summary: 'About a Bearer abc.def', score: 0.5 },
              { id: 7 },
            ],
          },
        },
      });
      const [json] = await sock.ask({
        type: 'libraryStorageSearchRequest',
        requestId: rid(29),
        kind: 'openViking',
        query: ' alpha ',
      });
      expect(json.results).toEqual([
        {
          id: 'ov:0:viking://a',
          kind: 'openViking',
          title: 'viking://a',
          uri: 'viking://a',
          description: 'About a Bearer [redacted]',
          score: 0.5,
        },
      ]);
      world.fakes.configure('ov', {
        noJson: true,
        findLines: ['first line', 'password=hunter2 here', ''],
      });
      const [lines] = await sock.ask({
        type: 'libraryStorageSearchRequest',
        requestId: rid(30),
        kind: 'openViking',
        query: 'beta',
      });
      expect(lines.results).toEqual([
        {
          id: 'ov:0:first line',
          kind: 'openViking',
          title: 'first line',
          description: 'first line',
        },
        {
          id: 'ov:1:password=[redacted] here',
          kind: 'openViking',
          title: 'password=[redacted] here',
          description: 'password=[redacted] here',
        },
      ]);
      const [empty] = await sock.ask({
        type: 'libraryStorageSearchRequest',
        requestId: rid(31),
        kind: 'openViking',
        query: '   ',
      });
      expect(empty.results).toEqual([]);
      world.fakes.configure('ov', { exit: 3 });
      const [failed] = await sock.ask({
        type: 'libraryStorageSearchRequest',
        requestId: rid(32),
        kind: 'openViking',
        query: 'gamma',
      });
      expect(failed).toMatchObject({
        results: [],
        reason: 'Không thể tìm trong OpenViking. Hãy kiểm tra công cụ ov rồi thử lại.',
      });
      same('openviking', [json, lines, empty, failed]);
    });

    it('TC-CONF-LIB-14 storage: proofs with no match, an unknown kind, an unknown proof id', async () => {
      const [none] = await sock.ask({
        type: 'libraryStorageSearchRequest',
        requestId: rid(33),
        kind: 'proofs',
        query: '__no_such_proof_file__',
      });
      expect(none).toEqual({
        type: 'libraryStorageSearchResult',
        requestId: rid(33),
        kind: 'proofs',
        results: [],
      });
      const [odd] = await sock.ask({
        type: 'libraryStorageSearchRequest',
        requestId: rid(34),
        kind: 'bogus',
      });
      expect(odd).toEqual({
        type: 'libraryStorageSearchResult',
        requestId: rid(34),
        kind: 'bogus',
      });
      await expect(
        seam.resolveProofPath('00000000-0000-4000-8000-00000000dead'),
      ).rejects.toBeDefined();
      await expect(seam.resolveProofPath('../../etc/passwd')).rejects.toBeDefined();
      same('proofs', [none, odd]);
    });

    it('TC-CONF-LIB-15 login: refused before anything runs for a tool or provider it does not know', async () => {
      const [badTool] = await sock.ask({
        type: 'libraryAccountLogin',
        requestId: rid(35),
        tool: 'bogus',
      });
      const [noProvider] = await sock.ask({
        type: 'libraryAccountLogin',
        requestId: rid(36),
        tool: 'omp',
      });
      const [unlisted] = await sock.ask({
        type: 'libraryAccountLogin',
        requestId: rid(37),
        tool: 'omp',
        provider: 'nobody',
      });
      const reasons = [badTool, noProvider, unlisted].map((reply) => reply.reason);
      expect(reasons.every((reason) => typeof reason === 'string')).toBe(true);
      if (process.platform === 'win32') {
        expect(reasons).toEqual([
          'Công cụ đăng nhập không hợp lệ.',
          'Nhà cung cấp omp không hợp lệ.',
          'Nhà cung cấp omp không có trong danh sách đã cấu hình.',
        ]);
      } else {
        expect(new Set(reasons)).toEqual(
          new Set(['Mở cửa sổ đăng nhập chỉ được hỗ trợ trên Windows.']),
        );
      }
      same('login', [badTool, noProvider, unlisted]);
    });

    it('TC-CONF-LIB-16 an unprivileged socket and a message of another family are not claimed', () => {
      const guest = socket(seam, 'sock-guest', false);
      expect(
        guest.claims({ type: 'librarySnapshotRequest', requestId: rid(38), section: 'skills' }),
      ).toBe(false);
      expect(sock.claims({ type: 'companyPrompt' })).toBe(false);
      expect(sock.claims({ type: 7 })).toBe(false);
      expect(guest.inbox).toEqual([]);
    });

    it('TC-CONF-LIB-17 a snapshot of an unknown section gets no reply; a request without an id uses the fallback id', async () => {
      const before = sock.inbox.length;
      expect(
        sock.claims({ type: 'librarySnapshotRequest', requestId: rid(39), section: 'nothing' }),
      ).toBe(true);
      const [fallback] = await sock.ask({ type: 'librarySkillPreviewRequest', id: 'nope' });
      expect(fallback).toMatchObject({
        requestId: '00000000-0000-4000-8000-000000000000',
        reason: 'Không tìm thấy skill để xem trước.',
      });
      expect(sock.inbox.length - before).toBe(1);
    });
  });

  describe(`library conformance: ${implementation.name}, writes`, () => {
    let world: LibraryWorld;
    let seam: LibrarySeam;
    let sock: ReturnType<typeof socket>;
    const settingsFile = () => path.join(world.home, '.claude/settings.json');
    const readSettings = () => fs.readFileSync(settingsFile(), 'utf8');
    const ORIGINAL =
      '{\n  "permissions": {\n    "allow": ["Bash(ls)"]\n  },\n  "skillOverrides": {\n    "existing": "off"\n  }\n}';

    beforeAll(async () => {
      world = await createWorld();
      for (const name of ['s1', 's2', 'existing'])
        skill(world.home, '.claude/skills', name, `name: ${name}`);
      write(settingsFile(), ORIGINAL);
      write(
        path.join(world.home, '.claude/agents/custom.md'),
        '---\nname: custom\nmodel: sonnet\n---\nBody\n',
      );
      seam = await implementation.start(world);
      sock = socket(seam, 'sock-writes');
    }, 600_000);

    afterAll(async () => {
      await implementation.stop();
      fs.rmSync(world.root, { recursive: true, force: true });
    });

    it('TC-CONF-LIB-SETTINGS-01 skill mode: one backup of the original, writes keep what another writer added', async () => {
      const [first] = await sock.ask({
        type: 'librarySkillModeSet',
        requestId: rid(50),
        mode: 'name-only',
        names: ['s1', 'nope', '../x', 's1'],
      });
      expect(first).toEqual({
        type: 'libraryCommandResult',
        requestId: rid(50),
        command: 'setSkillMode',
        ok: true,
        target: 's1',
      });
      const backup = `${settingsFile()}.pixel-agents.backup`;
      expect(fs.readFileSync(backup, 'utf8')).toBe(ORIGINAL);
      const afterFirst = readSettings();
      expect(JSON.parse(afterFirst).skillOverrides).toEqual({ existing: 'off', s1: 'name-only' });
      // Another writer (Node's hook installer) adds a key; the next write must keep it.
      const { mutateClaudeSettings } =
        await import('../../src/providers/hook/claude/claudeHookInstaller.js');
      await mutateClaudeSettings((settings) => {
        settings.nodeKey = 1;
        return true;
      }, world.home);
      const [second] = await sock.ask({
        type: 'librarySkillModeSet',
        requestId: rid(51),
        mode: 'name-only',
        names: ['s1', 's2', 'existing'],
      });
      expect(second).toMatchObject({ ok: true, target: 's2' });
      const afterSecond = readSettings();
      expect(JSON.parse(afterSecond)).toEqual({
        permissions: { allow: ['Bash(ls)'] },
        skillOverrides: { existing: 'off', s1: 'name-only', s2: 'name-only' },
        nodeKey: 1,
      });
      expect(fs.readFileSync(backup, 'utf8')).toBe(ORIGINAL);
      const [nothing] = await sock.ask({
        type: 'librarySkillModeSet',
        requestId: rid(52),
        mode: 'name-only',
        names: ['s1'],
      });
      expect(nothing).toMatchObject({ ok: true, target: '' });
      expect(readSettings()).toBe(afterSecond);
      same('skill mode', [first, afterFirst, second, afterSecond, nothing]);
    });

    it('TC-CONF-LIB-SETTINGS-02 skill mode: refusals leave settings.json as it was', async () => {
      const before = readSettings();
      const [badMode] = await sock.ask({
        type: 'librarySkillModeSet',
        requestId: rid(53),
        mode: 'off',
        names: ['s1'],
      });
      const [noNames] = await sock.ask({
        type: 'librarySkillModeSet',
        requestId: rid(54),
        mode: 'name-only',
        names: [],
      });
      const [noMatch] = await sock.ask({
        type: 'librarySkillModeSet',
        requestId: rid(55),
        mode: 'name-only',
        names: ['plugin-only'],
      });
      expect(badMode).toMatchObject({
        ok: false,
        reason: 'Yêu cầu đổi chế độ skill không hợp lệ.',
      });
      expect(noNames).toMatchObject({
        ok: false,
        reason: 'Yêu cầu đổi chế độ skill không hợp lệ.',
      });
      expect(noMatch).toMatchObject({
        ok: false,
        reason: 'Không có skill nào trong ~/.claude/skills khớp tên đã chọn.',
      });
      write(settingsFile(), '{"skillOverrides": []}');
      const [invalid] = await sock.ask({
        type: 'librarySkillModeSet',
        requestId: rid(56),
        mode: 'name-only',
        names: ['s1'],
      });
      expect(invalid).toMatchObject({
        ok: false,
        reason: 'Không thể cập nhật vì skillOverrides trong settings.json không hợp lệ.',
      });
      write(settingsFile(), '{ not json');
      const [broken] = await sock.ask({
        type: 'librarySkillModeSet',
        requestId: rid(57),
        mode: 'name-only',
        names: ['s1'],
      });
      expect(broken).toMatchObject({ ok: false, reason: GENERIC_FAILURE });
      expect(readSettings()).toBe('{ not json');
      write(settingsFile(), before);
      same('skill mode refused', [badMode, noNames, noMatch, invalid, broken]);
    });

    it('TC-CONF-LIB-ROLES-01 a built-in role gets an override file, and the reset removes it', async () => {
      const file = path.join(world.home, '.claude/agents/Explore.md');
      const [set, snapshot] = await sock.ask(
        { type: 'libraryClaudeRoleSet', requestId: rid(60), name: 'Explore', model: 'sonnet' },
        2,
      );
      expect(set).toEqual({
        type: 'libraryCommandResult',
        requestId: rid(60),
        command: 'setClaudeRole',
        ok: true,
        target: 'Explore',
      });
      expect(snapshot).toMatchObject({ type: 'libraryClaudeRolesSnapshot', requestId: rid(60) });
      const created = fs.readFileSync(file, 'utf8');
      expect(created).toContain('model: sonnet');
      expect(created).toContain('board-override');
      await sock.ask(
        { type: 'libraryClaudeRoleSet', requestId: rid(61), name: 'Explore', effort: 'high' },
        2,
      );
      const withEffort = fs.readFileSync(file, 'utf8');
      expect(withEffort).toContain('model: sonnet\neffort: high\n');
      await sock.ask(
        { type: 'libraryClaudeRoleSet', requestId: rid(62), name: 'Explore', effort: null },
        2,
      );
      expect(fs.readFileSync(file, 'utf8')).toBe(created);
      const [, afterReset] = await sock.ask(
        { type: 'libraryClaudeRoleSet', requestId: rid(63), name: 'Explore', reset: true },
        2,
      );
      expect(fs.existsSync(file)).toBe(false);
      expect((afterReset.roles as Reply[])[0]).toMatchObject({
        id: 'builtin:Explore',
        overridden: false,
        model: 'inherit',
      });
      same('role files', [created, withEffort, snapshot, afterReset]);
    });

    it('TC-CONF-LIB-ROLES-02 a user role edits its model in place; the enabled flag is a deny rule in settings.json', async () => {
      const custom = path.join(world.home, '.claude/agents/custom.md');
      await sock.ask(
        {
          type: 'libraryClaudeRoleSet',
          requestId: rid(64),
          name: 'custom',
          model: 'opus',
          effort: 'max',
        },
        2,
      );
      const edited = fs.readFileSync(custom, 'utf8');
      expect(edited).toBe('---\nname: custom\nmodel: opus\neffort: max\n---\nBody\n');
      const before = readSettings();
      await sock.ask(
        { type: 'libraryClaudeRoleSet', requestId: rid(65), name: 'Plan', enabled: false },
        2,
      );
      const denied = JSON.parse(readSettings()) as { permissions: { deny: string[] } };
      expect(denied.permissions.deny).toEqual(['Agent(Plan)']);
      const afterDeny = readSettings();
      await sock.ask(
        { type: 'libraryClaudeRoleSet', requestId: rid(66), name: 'Plan', enabled: true },
        2,
      );
      expect(JSON.parse(readSettings()).permissions.deny).toEqual([]);
      expect(before).not.toBe(afterDeny);
      same('role edits', [edited, afterDeny, readSettings()]);
    });

    it('TC-CONF-LIB-ROLES-03 role refusals: bad model, bad effort, unknown role, reset of a user role', async () => {
      const replies = [
        await sock.ask({
          type: 'libraryClaudeRoleSet',
          requestId: rid(67),
          name: 'Explore',
          model: 'gpt-9',
        }),
        await sock.ask({
          type: 'libraryClaudeRoleSet',
          requestId: rid(68),
          name: 'Explore',
          effort: 'turbo',
        }),
        await sock.ask({
          type: 'libraryClaudeRoleSet',
          requestId: rid(69),
          name: 'ghost',
          model: 'sonnet',
        }),
        await sock.ask({
          type: 'libraryClaudeRoleSet',
          requestId: rid(70),
          name: 'custom',
          reset: true,
        }),
        await sock.ask({
          type: 'libraryClaudeRoleSet',
          requestId: rid(71),
          name: '../evil',
          model: 'sonnet',
        }),
        await sock.ask(
          {
            type: 'libraryClaudeRoleSet',
            requestId: rid(72),
            name: 'Explore',
            model: 'sonnet',
            requestIdExtra: 1,
          },
          2,
        ),
      ].map((r) => r.map((m) => (m.type === 'libraryClaudeRolesSnapshot' ? { type: m.type } : m)));
      expect(replies.slice(0, 5).map(([r]) => (r as Reply).reason)).toEqual([
        'Model không hợp lệ.',
        'Effort không hợp lệ.',
        'Không tìm thấy role.',
        'Chỉ có thể khôi phục role có sẵn của Claude.',
        'Không tìm thấy role.',
      ]);
      same('role refusals', replies);
    });
  });
}

/** Node's handler, a fresh module graph per start so its caches and registries begin empty. */
function nodeImplementation(): LibraryImplementation {
  let restore: (() => void) | undefined;
  let registry: { registerWorkItemService(key: string, service: never): () => void } | undefined;
  let counter = 0;
  return {
    name: 'Node (library/handler.ts)',
    reference: true,
    start: async (world) => {
      restore = applyEnv(world.env);
      vi.resetModules();
      const handler = await vi.importActual<typeof import('../../src/library/handler.js')>(
        '../../src/library/handler.js',
      );
      const storage = await vi.importActual<typeof import('../../src/library/storage.js')>(
        '../../src/library/storage.js',
      );
      registry = await vi.importActual<NonNullable<typeof registry>>(
        '../../src/library/workItemRegistry.js',
      );
      return {
        handle: handler.handleLibraryMessage,
        resolveProofPath: storage.resolveProofPath,
        socketClosed: () => undefined,
      };
    },
    registerArchive: async (service) =>
      void registry?.registerWorkItemService(`archive-${counter++}`, service as never),
    stop: async () => {
      restore?.();
      restore = undefined;
    },
  };
}

function rustImplementation(): LibraryImplementation {
  let rust: RustServe | undefined;
  let restore: (() => void) | undefined;
  let counter = 0;
  const unregister: (() => void)[] = [];
  return {
    name: 'stub + Rust (pa-services library)',
    reference: false,
    start: async (world) => {
      // The stub's reverse calls read this process's registry; the Library itself runs in the child.
      restore = applyEnv(world.env);
      rust = await startLibraryServe(world.env);
      return (rustLibrary as NonNullable<typeof rustLibrary>)(rust.client);
    },
    registerArchive: async (service) => {
      // The module the stub itself imported, not a fresh copy after Node's `vi.resetModules()`.
      unregister.push(registerWorkItemService(`archive-${counter++}`, service as never));
    },
    stop: async () => {
      for (const undo of unregister.splice(0)) undo();
      await stopServe(rust);
      rust = undefined;
      restore?.();
      restore = undefined;
    },
  };
}

const reference = new Map<string, unknown>();

libraryConformance(nodeImplementation());
if (hasRust) libraryConformance(rustImplementation());

/** The host's RPC settings with `library` listed (the endpoint and secret are unused here). */
function listed(services: string[]) {
  return { endpoint: 'unused', secret: 'unused', services: new Set(services) };
}

describe.runIf(hasRust)('swap: library listed', () => {
  let world: LibraryWorld;
  let rust: RustServe | undefined;
  let restore: (() => void) | undefined;

  beforeAll(async () => {
    world = await createWorld();
    write(
      path.join(world.home, '.claude.json'),
      JSON.stringify({ mcpServers: { fs: { command: 'fs-server' } } }),
    );
    world.fakes.configure('claude', { mcpList: ['fs: fs-server - √ Connected'], sleepMs: 1500 });
    restore = applyEnv(world.env);
    rust = await startLibraryServe(world.env);
  }, 600_000);

  afterAll(async () => {
    setRustSlices(null, null);
    await stopServe(rust);
    restore?.();
    fs.rmSync(world.root, { recursive: true, force: true });
  });

  it('TC-CONF-LIB-SWAP-01 listed: the seam is the Rust stub and Node never handles a library message', async () => {
    const client = (rust as RustServe).client;
    vi.mocked(handleLibraryMessage).mockClear();
    setRustSlices(listed(['library']), client);
    const replies: Reply[] = [];
    expect(
      librarySlice().handle(
        { type: 'librarySkillPreviewRequest', requestId: rid(80), id: 'nope' },
        (message) => void replies.push(message as unknown as Reply),
        { privileged: true, socketId: 'swap-1' },
      ),
    ).toBe(true);
    await vi.waitFor(() => expect(replies).toHaveLength(1), { timeout: 15_000 });
    expect(replies[0]).toMatchObject({
      type: 'librarySkillPreview',
      reason: 'Không tìm thấy skill để xem trước.',
    });
    expect(vi.mocked(handleLibraryMessage)).not.toHaveBeenCalled();
  });

  it("TC-CONF-LIB-SWAP-02 not listed: the seam is Node's handler", () => {
    setRustSlices(listed(['usage']), (rust as RustServe).client);
    vi.mocked(handleLibraryMessage).mockClear();
    const replies: Reply[] = [];
    expect(
      librarySlice().handle(
        { type: 'librarySkillPreviewRequest', requestId: rid(81), id: 'nope' },
        (m) => void replies.push(m as unknown as Reply),
        {
          privileged: true,
          socketId: 'swap-2',
        },
      ),
    ).toBe(true);
    expect(vi.mocked(handleLibraryMessage)).toHaveBeenCalledTimes(1);
  });

  it('TC-CONF-LIB-CLOSED-01 a reply for a socket that closed meanwhile is dropped', async () => {
    const seam = (rustLibrary as NonNullable<typeof rustLibrary>)((rust as RustServe).client);
    const open = socket(seam, 'closing-socket');
    const stay = socket(seam, 'staying-socket');
    expect(open.claims({ type: 'libraryMcpCheckRequest', requestId: rid(82), name: 'fs' })).toBe(
      true,
    );
    expect(stay.claims({ type: 'libraryMcpCheckRequest', requestId: rid(83), name: 'fs' })).toBe(
      true,
    );
    seam.socketClosed('closing-socket');
    await vi.waitFor(() => expect(stay.inbox).toHaveLength(1), { timeout: 15_000 });
    expect(stay.inbox[0]).toMatchObject({ requestId: rid(83), ok: true });
    await new Promise((resolve) => setTimeout(resolve, 300));
    expect(open.inbox).toEqual([]);
  });

  it('TC-CONF-LIB-BLINK-02 a reply lost while the pipe was down becomes one correlated error after the reconnect', async () => {
    const client = (rust as RustServe).client;
    const seam = (rustLibrary as NonNullable<typeof rustLibrary>)(client);
    const sock = socket(seam, 'blink-socket');
    expect(sock.claims({ type: 'libraryMcpCheckRequest', requestId: rid(85), name: 'fs' })).toBe(
      true,
    );
    await new Promise((resolve) => setTimeout(resolve, 300));
    // The fake claude answers after 1.5 s: Rust's reply falls in a 3 s gap and is lost with the pipe.
    const internals = client as unknown as {
      reconnectDelay: number;
      socket: { destroy(): void } | null;
    };
    const resynced = new Promise<void>((resolve) => {
      const off = client.onResync(() => {
        off();
        resolve();
      });
    });
    internals.reconnectDelay = 3_000;
    internals.socket?.destroy();
    await resynced;
    await vi.waitFor(() => expect(sock.inbox).toHaveLength(1), { timeout: 5_000 });
    expect(sock.inbox[0]).toMatchObject({ requestId: rid(85), ok: false, reason: GENERIC_FAILURE });
  }, 20_000);

  it('TC-CONF-LIB-GEN-01 requests of a Node generation that ended are cancelled, with no reply', async () => {
    const serve = rust as RustServe;
    serve.client.close();
    const client = await RustRpcClient.connect({
      endpoint: serve.endpoint,
      secret: serve.secret,
      generation: 7,
    });
    const seam = (rustLibrary as NonNullable<typeof rustLibrary>)(client);
    const sock = socket(seam, 'gen-socket');
    expect(sock.claims({ type: 'libraryMcpCheckRequest', requestId: rid(84), name: 'fs' })).toBe(
      true,
    );
    await client.call('serve.closeGeneration', [7]);
    await new Promise((resolve) => setTimeout(resolve, 2_200));
    expect(sock.inbox).toEqual([]);
    client.close();
  });
});

/** A client the test drives: the stub's own bookkeeping, without Rust. */
function fakeClient(answer: () => Promise<unknown>) {
  const listeners = new Map<string, (params: unknown) => void>();
  const resyncs: (() => void)[] = [];
  const client = {
    call: () => answer(),
    onNotification(method: string, listener: (params: unknown) => void) {
      listeners.set(method, listener);
      return () => listeners.delete(method);
    },
    onResync(listener: () => void) {
      resyncs.push(listener);
      return () => undefined;
    },
    handle: () => () => undefined,
  };
  return {
    seam: (rustLibrary as NonNullable<typeof rustLibrary>)(client as unknown as RustRpcClient),
    reply: (socketId: string, message: Reply) =>
      listeners.get('library.reply')?.({ socketId, message }),
    resync: () => {
      for (const listener of resyncs) listener();
    },
  };
}

const settleStub = () => new Promise((resolve) => setTimeout(resolve, 10));
const preview = (n: number) => ({ type: 'librarySkillPreviewRequest', requestId: rid(n), id: 'x' });
const previewReply = (n: number) => ({ type: 'librarySkillPreview', requestId: rid(n), ok: true });

describe('library stub: one reply per request', () => {
  it('TC-CONF-LIB-ONCE-01 a handle that timed out answers the error once and drops the late reply', async () => {
    const fake = fakeClient(() => Promise.reject(new RustRpcError('timeout', 'timed out')));
    const sock = socket(fake.seam, 'once-1');
    expect(sock.claims(preview(86))).toBe(true);
    await settleStub();
    fake.reply('once-1', previewReply(86));
    expect(sock.inbox).toHaveLength(1);
    expect(sock.inbox[0]).toMatchObject({ requestId: rid(86), reason: GENERIC_FAILURE });
  });

  it('TC-CONF-LIB-ONCE-02 a handle lost with the pipe waits: the reply that still comes is the only one', async () => {
    const fake = fakeClient(() => Promise.reject(new RustRpcError('disconnected', 'gone')));
    const sock = socket(fake.seam, 'once-2');
    expect(sock.claims(preview(87))).toBe(true);
    await settleStub();
    expect(sock.inbox).toEqual([]);
    fake.reply('once-2', previewReply(87));
    expect(sock.inbox).toEqual([previewReply(87)]);
  });

  it('TC-CONF-LIB-BLINK-01 a resync answers each request still without a reply once, and later replies are dropped', async () => {
    const fake = fakeClient(() => Promise.resolve({}));
    const sock = socket(fake.seam, 'blink-1');
    expect(sock.claims(preview(88))).toBe(true);
    expect(sock.claims(preview(89))).toBe(true);
    await settleStub();
    fake.reply('blink-1', previewReply(89));
    fake.resync();
    fake.resync();
    fake.reply('blink-1', previewReply(88));
    expect(sock.inbox).toHaveLength(2);
    expect(sock.inbox[0]).toEqual(previewReply(89));
    expect(sock.inbox[1]).toMatchObject({ requestId: rid(88), reason: GENERIC_FAILURE });
  });
});
