/**
 * Conformance suite of the ledger service (`LedgerService`, design §5.7, §5.8.1, §5.8.2,
 * §5.8.7, §5.8.10; task 2.4): one set of cases run against every implementation of what the
 * ledger board, the fleet handler, the project tree and the work items call. Each implementation
 * reads a real activity.db fixture in a fake home (opened read-only), runs a fake git and the
 * contract's fake python (who.py, overlap.py, tool-usage.py) by argv, and asks Node for the
 * extra repo folders and the open folder of a path. Node's replies are the reference the other
 * implementations must equal, local times and the temp root aside.
 */
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';

import type { LedgerSnapshotMessage } from '../../../core/src/messages.js';
import { cliLedger } from '../../src/cli.js';
import {
  LEDGER_OVERLAP_BASE,
  LEDGER_OVERLAP_BUDGET_SECONDS,
  LEDGER_REASON_BAD_SESSION,
  LEDGER_REASON_DIFF_EMPTY,
  LEDGER_REASON_WORKTREE_UNKNOWN,
} from '../../src/ledger/constants.js';
import { createGitRunner } from '../../src/ledger/git.js';
import { openLedgerSource } from '../../src/ledger/ledgerDb.js';
import { createLedgerService, createWhoRunner } from '../../src/ledger/ledgerRuntime.js';
import { type LedgerService, NodeLedgerService } from '../../src/ledger/ledgerService.js';
import { formatLedgerTime } from '../../src/ledger/ledgerTime.js';
import {
  type ProcessRunner,
  runProcess,
  type ScriptRunner,
} from '../../src/ledger/processRunner.js';
import { RustRpcClient } from '../../src/rust/rpcClient.js';
import { LEDGER_SERVICE, rustLedger, type RustRpcEnv } from '../../src/rust/services.js';
import { hasRust, type RustServe, startServe, stopServe } from './rustServe.js';

// Passes through to Node's ledger; the swap test checks it is never built.
vi.mock('../../src/ledger/ledgerRuntime.js', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../src/ledger/ledgerRuntime.js')>();
  return { ...actual, createLedgerService: vi.fn(actual.createLedgerService) };
});

const FAKE_PYTHON = fileURLToPath(
  new URL('../../../contract/fakes/bin/python.cjs', import.meta.url),
);
const SESSION_LIVE = 'session-0123456789abcdef';
const SESSION_ENDED = 'session-fedcba9876543210';

/**
 * A fake git: answers by subcommand for the repos git.json lists (and their `-wt` checkout),
 * logs every argv to git-calls.jsonl beside it, and calls any other folder no repository.
 * `worktrees` in git.json is how many checkouts the repo lists.
 */
const FAKE_GIT = [
  "'use strict';",
  "const fs = require('node:fs');",
  "const path = require('node:path');",
  'const argv = process.argv.slice(2);',
  "fs.appendFileSync(path.join(__dirname, 'git-calls.jsonl'), JSON.stringify(argv) + '\\n');",
  "const config = JSON.parse(fs.readFileSync(path.join(__dirname, 'git.json'), 'utf8'));",
  'const cwd = argv[2];',
  'const args = argv.slice(3);',
  "const key = args.join(' ');",
  'const out = (text, code = 0) => { process.stdout.write(text); process.exit(code); };',
  "if (!config.repos.some((repo) => cwd === repo || cwd === repo + '-wt')) {",
  "  process.stderr.write('fatal: not a git repository\\n');",
  '  process.exit(128);',
  '}',
  "if (key === 'rev-parse --show-prefix') out('\\n');",
  "if (key === 'worktree list --porcelain') {",
  "  let text = 'worktree ' + cwd + '\\nHEAD ' + 'a'.repeat(40) + '\\nbranch refs/heads/main\\n';",
  "  if (config.worktrees > 1) text += '\\nworktree ' + cwd + '-wt\\nHEAD ' + 'b'.repeat(40) + '\\nbranch refs/heads/feat\\n';",
  '  out(text);',
  '}',
  "if (args[0] === 'status') out(' M src/a.ts\\0');",
  "if (args[0] === 'rev-list' && args[1] === '--left-right') out('1\\t2\\n');",
  "if (args[0] === 'merge-base') out('', 1);",
  "if (key.endsWith('@{u}')) out('', 128);",
  "if (args[0] === 'log') out('fake subject\\0' + '2026-12-01T10:00:00+07:00\\n');",
  "if (key === 'rev-parse --git-common-dir') out('.git\\n');",
  "if (args[0] === 'diff') out('');",
  "process.stderr.write('fake git: unsupported ' + key + '\\n');",
  'process.exit(2);',
].join('\n');

/** Local `YYYY-MM-DD HH:MM:SS`, `minutes` ago. */
function ago(minutes: number): string {
  return formatLedgerTime(Date.now() - minutes * 60_000);
}

/** Forward slashes, as the ledger spells paths. */
function slashed(raw: string): string {
  return raw.replace(/\\/g, '/');
}

/** What one implementation runs against. */
interface LedgerSetup {
  root: string;
  home: string;
  /** The contract fakes' state directory (fake python's config and call log). */
  state: string;
  /** The repo recent events name, forward slashes; the fake git answers for it. */
  repo: string;
  /** A folder Node names as an extra repo path; the fake git calls it no repository. */
  extra: string;
  fakeGit: string;
  /** Node's reverse answers: extra repo folders, and the open folder holding a path. */
  extraRepoPaths: () => readonly string[];
  workspaceFor: (target: string) => Promise<string | undefined>;
}

interface LedgerImplementation {
  name: string;
  /** Node's replies are recorded as the reference; every other implementation must equal them. */
  reference: boolean;
  start(setup: LedgerSetup): Promise<LedgerService>;
  stop(): Promise<void>;
}

/** Builds the fake home: activity.db (unless `database` is false), the python scripts, the fake git. */
function makeSetup(options: { database?: boolean; worktrees?: number } = {}): LedgerSetup {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'pa-conformance-ledger-'));
  const home = path.join(root, 'home');
  const state = path.join(root, 'state');
  const repo = slashed(path.join(root, 'repo'));
  const extra = slashed(path.join(root, 'extra'));
  for (const dir of [home, state, repo, extra]) fs.mkdirSync(dir, { recursive: true });
  const scripts = path.join(home, '.omp', 'scripts');
  fs.mkdirSync(scripts, { recursive: true });
  for (const script of ['who.py', 'overlap.py', 'tool-usage.py']) {
    fs.writeFileSync(path.join(scripts, script), '# conformance stand-in\n');
  }
  fs.mkdirSync(path.join(home, '.omp', 'agent'), { recursive: true });
  if (options.database !== false) {
    writeActivityDb(path.join(home, '.omp', 'agent', 'activity.db'), repo);
  }
  const fakeGit = path.join(root, 'fake-git.cjs');
  fs.writeFileSync(fakeGit, FAKE_GIT);
  fs.writeFileSync(
    path.join(root, 'git.json'),
    JSON.stringify({ repos: [repo], worktrees: options.worktrees ?? 1 }),
  );
  fs.writeFileSync(
    path.join(repo, 'HANDOFF.md'),
    '## Mục tiêu\nPort the ledger\n## Trạng thái\nĐang làm\n## Câu hỏi còn mở\nChưa rõ\n',
  );
  const rootKey = slashed(root).toLowerCase();
  return {
    root,
    home,
    state,
    repo,
    extra,
    fakeGit,
    extraRepoPaths: () => [extra],
    workspaceFor: async (target) =>
      slashed(target).toLowerCase().startsWith(rootKey) ? slashed(root) : undefined,
  };
}

const SCHEMA = `
  CREATE TABLE sessions (session_id TEXT PRIMARY KEY, pid INTEGER, cwd TEXT, agent_kind TEXT,
    agent_name TEXT, parent_id TEXT, session_file TEXT, started_at TEXT, last_seen TEXT,
    ended_at TEXT, state TEXT, heartbeat TEXT);
  CREATE TABLE events (id INTEGER PRIMARY KEY, ts TEXT, session_id TEXT, kind TEXT, tool TEXT,
    path TEXT, path_key TEXT, repo TEXT, checkout TEXT, is_main_checkout INTEGER, branch TEXT,
    intent TEXT);
  CREATE TABLE pending (checkout TEXT, session_id TEXT, branch TEXT, dirty INTEGER,
    unpushed INTEGER, not_in_main INTEGER, has_remote INTEGER, ts TEXT);
  CREATE TABLE notices (id INTEGER PRIMARY KEY, ts TEXT, to_session TEXT, from_session TEXT,
    rel_key TEXT, content TEXT, delivered INTEGER);
`;

/** Two sessions (one live, one ended), three events in the repo, a pending row, two notices. */
function writeActivityDb(file: string, repo: string): void {
  const db = new DatabaseSync(file);
  db.exec(SCHEMA);
  const session = db.prepare('INSERT INTO sessions VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)');
  session.run(
    SESSION_LIVE,
    4242,
    repo,
    'main',
    'Main',
    null,
    null,
    ago(30),
    ago(0.5),
    null,
    'working',
    ago(0.5),
  );
  session.run(
    SESSION_ENDED,
    null,
    repo,
    'sub',
    'Helper',
    'Main',
    null,
    ago(50),
    ago(40),
    ago(40),
    'ended',
    null,
  );
  const event = db.prepare('INSERT INTO events VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)');
  event.run(
    1,
    ago(20.5),
    SESSION_LIVE,
    'edit',
    'edit',
    `${repo}/src/a.ts`,
    'src/a.ts',
    repo,
    repo,
    1,
    'main',
    'port ledger',
  );
  event.run(
    2,
    ago(3.5),
    SESSION_LIVE,
    'bash',
    'bash',
    null,
    null,
    repo,
    repo,
    1,
    'main',
    'run tests',
  );
  event.run(
    3,
    ago(45.5),
    SESSION_ENDED,
    'read',
    'read',
    `${repo}/README.md`,
    'readme.md',
    repo,
    repo,
    1,
    'main',
    null,
  );
  db.prepare('INSERT INTO pending VALUES (?, ?, ?, ?, ?, ?, ?, ?)').run(
    repo,
    SESSION_LIVE,
    'main',
    1,
    0,
    2,
    1,
    ago(2),
  );
  const notice = db.prepare('INSERT INTO notices VALUES (?, ?, ?, ?, ?, ?, ?)');
  notice.run(
    1,
    ago(10),
    SESSION_LIVE,
    SESSION_ENDED,
    'msg:1',
    '[Tin từ Helper] xem src/a.ts\n(Trả lời nếu cần: who.py send)',
    0,
  );
  notice.run(2, ago(9), SESSION_ENDED, SESSION_LIVE, 'overlap:src/a.ts', 'both edit src/a.ts', 0);
  db.close();
}

/** The fake git's calls in one folder (all when omitted): the argv after `--no-optional-locks -C <cwd>`. */
function gitCalls(setup: LedgerSetup, cwd?: string): string[] {
  const log = path.join(setup.root, 'git-calls.jsonl');
  return (fs.existsSync(log) ? fs.readFileSync(log, 'utf-8') : '')
    .split('\n')
    .filter((line) => line.trim() !== '')
    .map((line) => JSON.parse(line) as string[])
    .filter((argv) => cwd === undefined || argv[2] === cwd)
    .map((argv) => argv.slice(3).join(' '));
}

/** Full repo reads: each starts with `rev-parse --show-prefix`. */
function topLevelReads(setup: LedgerSetup, cwd = setup.repo): number {
  return gitCalls(setup, cwd).filter((call) => call === 'rev-parse --show-prefix').length;
}

/** The fake python's calls: the script's file name, then its argv. */
function pythonCalls(setup: LedgerSetup): string[][] {
  const log = path.join(setup.state, 'calls.jsonl');
  return (fs.existsSync(log) ? fs.readFileSync(log, 'utf-8') : '')
    .split('\n')
    .filter((line) => line.trim() !== '')
    .map((line) => (JSON.parse(line) as { args: string[] }).args)
    .map(([script, ...argv]) => [path.basename(script ?? ''), ...argv]);
}

const LOCAL_TIME = /^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$/;
const ISO_TIME = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}:\d{2})$/;

/** The reply with local times, ISO times and the temp root replaced, so two fixtures compare. */
function comparable(value: unknown, setup: LedgerSetup): unknown {
  const roots = [slashed(setup.root), setup.root];
  const walk = (node: unknown): unknown => {
    if (typeof node === 'string') {
      if (LOCAL_TIME.test(node)) return '<local-time>';
      if (ISO_TIME.test(node)) return '<iso-time>';
      return roots.reduce((text, root) => text.split(root).join('<root>'), node);
    }
    if (Array.isArray(node)) return node.map(walk);
    if (node !== null && typeof node === 'object') {
      return Object.fromEntries(Object.entries(node).map(([key, entry]) => [key, walk(entry)]));
    }
    return node;
  };
  return walk(value);
}

const reference = new Map<string, unknown>();

function nodeImplementation(): LedgerImplementation {
  let saved: string | undefined;
  let service: LedgerService | undefined;
  return {
    name: 'Node (ledger/ledgerService.ts)',
    reference: true,
    start: async (setup) => {
      saved = process.env.CONTRACT_FAKES_STATE;
      process.env.CONTRACT_FAKES_STATE = setup.state;
      const scripts = path.join(setup.home, '.omp', 'scripts');
      // python <script> argv, with the contract's fake python standing in for python.
      const python: ProcessRunner = (_file, args, options) =>
        runProcess(process.execPath, [FAKE_PYTHON, ...args], options);
      const script =
        (name: string): ScriptRunner =>
        (argv, options) =>
          python('python', [path.join(scripts, name), ...argv], options);
      service = new NodeLedgerService({
        source: openLedgerSource(path.join(setup.home, '.omp', 'agent', 'activity.db')),
        git: createGitRunner((_file, args, options) =>
          runProcess(process.execPath, [setup.fakeGit, ...args], options),
        ),
        overlap: script('overlap.py'),
        who: createWhoRunner(python, path.join(scripts, 'who.py')),
        now: Date.now,
        schedule: { setInterval, clearInterval },
        extraRepoPaths: setup.extraRepoPaths,
        workspaceFor: setup.workspaceFor,
        toolUsage: script('tool-usage.py'),
        toolUsageFile: path.join(setup.home, '.omp', 'agent', 'tool-usage.json'),
      });
      return service;
    },
    stop: async () => {
      service?.dispose();
      service = undefined;
      if (saved === undefined) delete process.env.CONTRACT_FAKES_STATE;
      else process.env.CONTRACT_FAKES_STATE = saved;
    },
  };
}

/** One describe block's fixture: a fresh fake home and a fresh implementation. */
function useLedger(
  implementation: LedgerImplementation,
  options?: Parameters<typeof makeSetup>[0],
): { setup: () => LedgerSetup; ledger: () => LedgerService } {
  let setup: LedgerSetup | undefined;
  let ledger: LedgerService | undefined;
  beforeAll(async () => {
    setup = makeSetup(options);
    ledger = await implementation.start(setup);
  }, 600_000);
  afterAll(async () => {
    await implementation.stop();
    if (setup) fs.rmSync(setup.root, { recursive: true, force: true });
  });
  return { setup: () => setup as LedgerSetup, ledger: () => ledger as LedgerService };
}

const TOOL_USAGE = {
  generated_at: '2026-12-01T10:00:00',
  days: 7,
  transcripts: { claude: 3 },
  rows: [
    {
      cli: 'claude',
      kind: 'skill',
      name: 'tdd',
      calls: 4,
      ok: 3,
      err: 1,
      sessions: 2,
      last: null,
      top_errors: [['boom', 1]],
    },
  ],
  unused_skills: { claude: ['x'] },
  token_usage: {
    total_units: 10,
    rows: [
      {
        kind: 'main',
        name: 'Main',
        input: 1,
        cache_write: 2,
        cache_read: 3,
        output: 4,
        messages: 5,
        units: 10,
        share: 1,
        models: ['m'],
      },
    ],
  },
  name_only_candidates: ['y'],
};

function ledgerConformance(implementation: LedgerImplementation): void {
  /** Records the reference reply, or checks this one equals it. */
  const parity = (key: string, value: unknown, setup: LedgerSetup) => {
    const seen = comparable(value, setup);
    if (implementation.reference) reference.set(key, seen);
    else expect(seen).toEqual(reference.get(key));
  };

  describe(`ledger conformance: ${implementation.name}`, () => {
    const { setup, ledger } = useLedger(implementation);

    it('TC-CONF-LEDGER-01 watched: false until a subscriber or a request, true with a subscriber', () => {
      expect(ledger().watched()).toBe(false);
      const off = ledger().subscribe(() => {});
      expect(ledger().watched()).toBe(true);
      off();
      expect(ledger().watched()).toBe(false);
    });

    it('TC-CONF-LEDGER-02 getView: sessions, the repo with its checkout, the extra folder and the folder tags', async () => {
      const { repo, extra, root } = setup();
      const view = await ledger().getView();
      expect(view.database).toEqual({ state: 'ok' });
      expect(view.repos).toMatchObject([
        {
          repo,
          name: 'repo',
          workspacePath: slashed(root),
          worktrees: [
            {
              path: repo,
              branch: 'main',
              isMain: true,
              ahead: 2,
              behind: 1,
              dirtyCount: 1,
              merged: false,
              hasUpstream: false,
              unpushed: null,
              lastCommitSubject: 'fake subject',
              sessionIds: [SESSION_LIVE],
              workspacePath: slashed(root),
            },
          ],
        },
      ]);
      expect(view.unscannedFolders).toEqual([{ path: extra, workspacePath: slashed(root) }]);
      expect(view.sessions.map((s) => [s.sessionId, s.live, s.open])).toEqual([
        [SESSION_LIVE, true, true],
        [SESSION_ENDED, false, false],
      ]);
      expect(view.notices.map((n) => n.id)).toEqual([2, 1]);
      expect(view.mainWrites).toHaveLength(1);
      expect(view.pending).toHaveLength(1);
      expect(topLevelReads(setup())).toBe(1);
      expect(topLevelReads(setup(), extra)).toBe(1);
      expect(ledger().watched()).toBe(true);
      parity('view', view, setup());
    });

    it('TC-CONF-LEDGER-03 a second getView reuses the cached git scans', async () => {
      await ledger().getView();
      expect(topLevelReads(setup())).toBe(1);
    });

    it('TC-CONF-LEDGER-04 timeline: lanes of the window', async () => {
      const timeline = await ledger().timeline(60);
      expect(timeline.windowMinutes).toBe(60);
      expect(timeline.lanes.map((lane) => [lane.sessionId, lane.total])).toEqual([
        [SESSION_LIVE, 2],
        [SESSION_ENDED, 1],
      ]);
      parity('timeline', timeline, setup());
    });

    it('TC-CONF-LEDGER-05 fileDiff: refuses an unlisted worktree without git, diffs a listed one', async () => {
      const { repo, root } = setup();
      const diffs = () => gitCalls(setup()).filter((call) => call.startsWith('diff'));
      const refused = await ledger().fileDiff(slashed(path.join(root, 'elsewhere')), 'a.ts');
      expect(refused).toMatchObject({ ok: false, reason: LEDGER_REASON_WORKTREE_UNKNOWN });
      expect(diffs()).toEqual([]);
      const diffed = await ledger().fileDiff(repo, 'src/a.ts');
      expect(diffed).toEqual({
        ok: true,
        diff: '',
        truncated: false,
        reason: LEDGER_REASON_DIFF_EMPTY,
      });
      expect(diffs()).toEqual(['diff --no-color --no-ext-diff --no-textconv HEAD -- src/a.ts']);
      parity('fileDiff', [refused, diffed], setup());
    });

    it('TC-CONF-LEDGER-06 fileHistory: the touches of one path key', async () => {
      const history = await ledger().fileHistory('SRC/a.ts');
      expect(history.entries).toMatchObject([
        { sessionId: SESSION_LIVE, agentKind: 'main', agentName: 'Main', tool: 'edit' },
      ]);
      expect(history.reason).toBeUndefined();
      parity('fileHistory', history, setup());
    });

    it('TC-CONF-LEDGER-07 coordination: agent messages and the handoff notes of listed worktrees', async () => {
      const reply = await ledger().coordination('conformance-coordination');
      expect(reply.messages).toMatchObject([
        { id: 1, content: 'xem src/a.ts', fromKind: 'sub', toKind: 'main' },
      ]);
      expect(reply.handoffs).toMatchObject([
        { worktree: setup().repo, path: 'HANDOFF.md', goal: 'Port the ledger', status: 'Đang làm' },
      ]);
      parity('coordination', reply, setup());
    });

    it('TC-CONF-LEDGER-08 toolUsage: reports a missing file, then reads it, and a refresh runs tool-usage.py', async () => {
      const { home } = setup();
      const missing = await ledger().toolUsage('conformance-usage-1', false);
      expect(missing).toMatchObject({ ok: false, running: false });
      fs.writeFileSync(
        path.join(home, '.omp', 'agent', 'tool-usage.json'),
        JSON.stringify(TOOL_USAGE),
      );
      const read = await ledger().toolUsage('conformance-usage-2', false);
      expect(read).toMatchObject({
        ok: true,
        running: false,
        days: 7,
        rows: [{ name: 'tdd', topErrors: [['boom', 1]] }],
      });
      const refreshing = await ledger().toolUsage('conformance-usage-3', true);
      expect(refreshing).toMatchObject({ ok: true, running: true });
      const runs = () => pythonCalls(setup()).filter(([script]) => script === 'tool-usage.py');
      await expect.poll(runs).toEqual([['tool-usage.py']]);
      parity('toolUsage', [missing, read, refreshing], setup());
    });

    it('TC-CONF-LEDGER-09 sendMessage: who.py send with the exact argv, then a background git refresh', async () => {
      const before = topLevelReads(setup());
      const outcome = await ledger().sendMessage(SESSION_LIVE, '  hi  ');
      expect(outcome).toEqual({ ok: true, delivered: ['89abcdef'] });
      expect(pythonCalls(setup()).filter(([script]) => script === 'who.py')).toEqual([
        ['who.py', 'send', SESSION_LIVE, 'hi'],
      ]);
      await expect.poll(() => topLevelReads(setup())).toBe(before + 1);
    });

    it('TC-CONF-LEDGER-10 sendMessage refuses a bad session id without running who.py', async () => {
      const outcome = await ledger().sendMessage('bad id', 'hi');
      expect(outcome).toEqual({ ok: false, reason: LEDGER_REASON_BAD_SESSION });
      expect(pythonCalls(setup()).filter(([script]) => script === 'who.py')).toHaveLength(1);
    });

    it('TC-CONF-LEDGER-11 a snapshot reaches subscribers when the view content changes', async () => {
      const messages: LedgerSnapshotMessage[] = [];
      const off = ledger().subscribe((message) => messages.push(message));
      try {
        await ledger().getView();
        const before = messages.length;
        const db = new DatabaseSync(path.join(setup().home, '.omp', 'agent', 'activity.db'));
        // Wait out the serve's poll read, as the real writer does (Python sqlite3 waits 5 s).
        db.exec('PRAGMA busy_timeout = 5000');
        db.prepare(
          'INSERT INTO sessions (session_id, agent_kind, agent_name, state) VALUES (?, ?, ?, ?)',
        ).run('session-new', 'main', 'New', 'idle');
        db.close();
        await ledger().getView();
        expect(messages.length).toBe(before + 1);
        expect(messages.at(-1)?.type).toBe('ledgerSnapshot');
        expect(messages.at(-1)?.view.sessions.map((s) => s.sessionId)).toContain('session-new');
      } finally {
        off();
      }
    });

    it('TC-CONF-LEDGER-12 rescope never throws', () => {
      expect(() => ledger().rescope()).not.toThrow();
    });
  });

  describe(`ledger conformance: ${implementation.name}, two checkouts`, () => {
    const { setup, ledger } = useLedger(implementation, { worktrees: 2 });

    it('TC-CONF-LEDGER-13 overlapScans: one overlap.py run with the exact argv, without marking the ledger watched', async () => {
      const scans = await ledger().overlapScans();
      expect(scans.map((scan) => scan.repo)).toEqual([setup().repo]);
      expect(ledger().watched()).toBe(false);
      const overlap = () => pythonCalls(setup()).filter(([script]) => script === 'overlap.py');
      await expect.poll(overlap).toHaveLength(1);
      expect(overlap()[0]).toEqual([
        'overlap.py',
        setup().repo,
        '--json',
        '--base',
        LEDGER_OVERLAP_BASE,
        '--budget',
        String(LEDGER_OVERLAP_BUDGET_SECONDS),
      ]);
    });

    it('TC-CONF-LEDGER-14 repoScan and currentOverlapScans: the cached scan and the finished overlap', async () => {
      const scan = await ledger().repoScan(setup().repo);
      expect(scan).toMatchObject({
        kind: 'repo',
        worktrees: [{ isMain: true }, { isMain: false, branch: 'feat' }],
      });
      const states = async () => (await ledger().currentOverlapScans()).map((entry) => entry.state);
      await expect.poll(states).toEqual(['done']);
      parity('repoScan', scan, setup());
      parity('currentOverlapScans', await ledger().currentOverlapScans(), setup());
      expect(ledger().watched()).toBe(false);
    });

    it('TC-CONF-LEDGER-15 repoScan of a folder that is no repository', async () => {
      expect(await ledger().repoScan(setup().extra)).toEqual({ kind: 'not-repo' });
    });
  });

  describe(`ledger conformance: ${implementation.name}, no activity database`, () => {
    const { setup, ledger } = useLedger(implementation, { database: false });

    it('TC-CONF-LEDGER-16 a missing activity.db is reported, never created', async () => {
      const view = await ledger().getView();
      expect(view.database).toEqual({ state: 'missing' });
      const history = await ledger().fileHistory('src/a.ts');
      expect(history).toEqual({ entries: [], reason: 'Không tìm thấy cơ sở dữ liệu hoạt động.' });
      expect(fs.existsSync(path.join(setup().home, '.omp', 'agent', 'activity.db'))).toBe(false);
      parity('missing', [view, history], setup());
    });
  });
}

/** The serve example's environment: the fake home, the fakes' state, and git and python by argv. */
function rustEnv(setup: LedgerSetup, pollMs?: number): NodeJS.ProcessEnv {
  return {
    ...process.env,
    HOME: setup.home,
    USERPROFILE: setup.home,
    CONTRACT_FAKES_STATE: setup.state,
    PA_LEDGER_GIT: JSON.stringify([process.execPath, setup.fakeGit]),
    PA_LEDGER_PYTHON: JSON.stringify([process.execPath, FAKE_PYTHON]),
    ...(pollMs === undefined ? {} : { PA_LEDGER_POLL_MS: String(pollMs) }),
  };
}

function rustImplementation(): LedgerImplementation {
  let rust: RustServe | undefined;
  let service: LedgerService | undefined;
  return {
    name: 'stub + Rust (pa-services ledger)',
    reference: false,
    start: async (setup) => {
      rust = await startServe(rustEnv(setup), LEDGER_SERVICE);
      service = rustLedger(rust.client, {
        extraRepoPaths: setup.extraRepoPaths,
        workspaceFor: setup.workspaceFor,
      });
      return service;
    },
    stop: async () => {
      service?.dispose();
      service = undefined;
      await stopServe(rust);
      rust = undefined;
    },
  };
}

ledgerConformance(nodeImplementation());
if (hasRust) ledgerConformance(rustImplementation());

/** The host's RPC settings with `services` listed (the endpoint and secret are unused here). */
function listed(services: string[]): RustRpcEnv {
  return { endpoint: 'unused', secret: 'unused', services: new Set(services) };
}

/** A new connection to the serve example once it has let the closed one go. */
async function reconnect(serve: RustServe): Promise<RustRpcClient> {
  const deadline = Date.now() + 10_000;
  for (;;) {
    try {
      return await RustRpcClient.connect({ endpoint: serve.endpoint, secret: serve.secret });
    } catch (error) {
      if (Date.now() > deadline) throw error;
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
  }
}

describe.runIf(hasRust)('swap: ledger listed', () => {
  let setup: LedgerSetup;
  let rust: RustServe | undefined;
  const options = () => ({
    extraRepoPaths: setup.extraRepoPaths,
    workspaceFor: setup.workspaceFor,
  });

  beforeAll(async () => {
    setup = makeSetup();
    // A short poll, so a tick finds the dropped connection before the client is back.
    rust = await startServe(rustEnv(setup, 20), LEDGER_SERVICE);
  }, 600_000);

  afterAll(async () => {
    await stopServe(rust);
    fs.rmSync(setup.root, { recursive: true, force: true });
  });

  it('TC-CONF-LEDGER-17 ledger listed: cli.ts serves it from Rust and never builds the Node ledger', async () => {
    vi.mocked(createLedgerService).mockClear();
    const ledger = cliLedger(listed([LEDGER_SERVICE]), (rust as RustServe).client, options());
    const view = await ledger.getView();
    expect(view.database).toEqual({ state: 'ok' });
    expect(vi.mocked(createLedgerService)).not.toHaveBeenCalled();
    ledger.dispose();
  });

  it('TC-CONF-LEDGER-18 ledger not listed: cli.ts builds the Node ledger', () => {
    const stand: LedgerService = { dispose: () => undefined } as unknown as LedgerService;
    vi.mocked(createLedgerService).mockClear().mockReturnValueOnce(stand);
    expect(cliLedger(listed(['usage']), (rust as RustServe).client, options())).toBe(stand);
    expect(vi.mocked(createLedgerService)).toHaveBeenCalledTimes(1);
  });

  it('TC-CONF-LEDGER-19 dispose detaches one Node only: the respawned Node still gets the view', async () => {
    const serve = rust as RustServe;
    const first = rustLedger(serve.client, options());
    await first.getView();
    first.subscribe(() => undefined);
    // Node exits through dispose(); the host starts a new Node, which connects again.
    first.dispose();
    serve.client.close();
    const client = await reconnect(serve);
    try {
      const second = rustLedger(client, options());
      const view = await second.getView();
      expect(view.sessions.map((s) => s.sessionId)).toContain(SESSION_LIVE);
      second.dispose();
    } finally {
      client.close();
    }
  });

  it('TC-CONF-LEDGER-20 the same client reconnecting sends its subscription again, so the poll resumes', async () => {
    const serve = rust as RustServe;
    const client = await reconnect(serve);
    const seen: LedgerSnapshotMessage[] = [];
    try {
      const ledger = rustLedger(client, options());
      ledger.subscribe((message) => seen.push(message));
      // A snapshot goes out when the content changes: a new row, seen by the poll alone.
      const insert = (sessionId: string) => {
        const db = new DatabaseSync(path.join(setup.home, '.omp', 'agent', 'activity.db'));
        // Wait out the serve's poll read, as the real writer does (Python sqlite3 waits 5 s).
        db.exec('PRAGMA busy_timeout = 5000');
        db.prepare(
          'INSERT INTO sessions (session_id, agent_kind, agent_name, state) VALUES (?, ?, ?, ?)',
        ).run(sessionId, 'main', sessionId, 'idle');
        db.close();
      };
      const shows = (sessionId: string) => () =>
        seen.at(-1)?.view.sessions.some((s) => s.sessionId === sessionId) ?? false;
      insert('session-before');
      await expect.poll(shows('session-before'), { timeout: 5_000 }).toBe(true);
      // The pipe drops under the client; it reconnects by itself and resyncs.
      (client as unknown as { socket: { destroy(): void } }).socket.destroy();
      const answers = () =>
        client.call('ledger.currentOverlapScans', []).then(
          () => true,
          () => false,
        );
      await expect.poll(answers, { timeout: 5_000 }).toBe(true);
      insert('session-resync');
      await expect.poll(shows('session-resync'), { timeout: 5_000 }).toBe(true);
      ledger.dispose();
    } finally {
      client.close();
    }
  }, 20_000);

  it('TC-CONF-LEDGER-22 the same client reconnecting gets a snapshot again, even with the content unchanged', async () => {
    const serve = rust as RustServe;
    const client = await reconnect(serve);
    const seen: LedgerSnapshotMessage[] = [];
    try {
      // No open folders: a reverse call lost with the pipe answers what Node would, so the view
      // content stays the same across the drop.
      const ledger = rustLedger(client, {});
      ledger.subscribe((message) => seen.push(message));
      // A new row changes the content, so the first snapshot goes out whatever came before.
      const db = new DatabaseSync(path.join(setup.home, '.omp', 'agent', 'activity.db'));
      // Wait out the serve's poll read, as the real writer does (Python sqlite3 waits 5 s).
      db.exec('PRAGMA busy_timeout = 5000');
      db.prepare(
        'INSERT INTO sessions (session_id, agent_kind, agent_name, state) VALUES (?, ?, ?, ?)',
      ).run('session-unchanged', 'main', 'session-unchanged', 'idle');
      db.close();
      await expect.poll(() => seen.length, { timeout: 5_000 }).toBeGreaterThan(0);
      // A snapshot sent while the pipe was down is lost: the resync must bring the view back.
      (client as unknown as { socket: { destroy(): void } }).socket.destroy();
      const before = seen.length;
      // The client reconnects by itself; the resync re-sends the listener count.
      await expect.poll(() => seen.length, { timeout: 5_000 }).toBeGreaterThan(before);
      ledger.dispose();
    } finally {
      client.close();
    }
  }, 20_000);

  it('TC-CONF-LEDGER-21 rescope, subscribe and dispose never reject when the Rust host is gone', async () => {
    const lost = await startServe(rustEnv(setup), LEDGER_SERVICE);
    const ledger = rustLedger(lost.client, options());
    await stopServe(lost);
    const unhandled = vi.fn();
    const logged = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    process.on('unhandledRejection', unhandled);
    try {
      // cli.ts calls it as `ledger.rescope()` when the open folders change.
      expect(() => ledger.rescope()).not.toThrow();
      const off = ledger.subscribe(() => undefined);
      off();
      ledger.dispose();
      await new Promise((resolve) => setTimeout(resolve, 50));
      expect(unhandled).not.toHaveBeenCalled();
      expect(logged).toHaveBeenCalledWith(expect.stringContaining('rust ledger.rescope'));
    } finally {
      process.off('unhandledRejection', unhandled);
      logged.mockRestore();
    }
  });
});
