/**
 * Conformance suite of the usage reader (`UsageControl`, design §5.7, §5.8.7; task 2.8a): one set
 * of cases run against every implementation of what the usage page's commands call. Each runs
 * the real OMP process path against the contract's fake omp (run by this Node), and reads one
 * shared fake home: a stats.db fixture and one Claude transcript. Node's replies are the
 * reference the other implementations must equal (`generatedAt` aside).
 */
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';

import { cliUsageReader } from '../../src/cli.js';
import { handleCompanyCommand } from '../../src/company/clientCommands.js';
import { CompanyError } from '../../src/company/companyError.js';
import type { OmpRunnerCommand } from '../../src/company/ompRunner.js';
import { createUsageReader, type UsageControl } from '../../src/company/usagePage.js';
import { type RustRpcEnv, rustUsage, USAGE_SERVICE } from '../../src/rust/services.js';
import { BUILD_TIMEOUT_MS, hasRust, type RustServe, startServe, stopServe } from './rustServe.js';

// Passes through to Node's reader; the swap test checks it is never built.
vi.mock('../../src/company/usagePage.js', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../src/company/usagePage.js')>();
  return { ...actual, createUsageReader: vi.fn(actual.createUsageReader) };
});

const FAKE_OMP = fileURLToPath(new URL('../../../contract/fakes/bin/omp.cjs', import.meta.url));
/** The fake omp's `generatedAt`; every time in its payloads derives from it. */
const T0 = 1_790_914_741_315;
const BUCKETS = [Date.UTC(2026, 0, 5, 12), Date.UTC(2026, 0, 12, 12)];
const NUMERIC = [
  'requests',
  'failed',
  'input_tokens',
  'output_tokens',
  'cache_read_tokens',
  'cache_write_tokens',
  'total_tokens',
  'premium_requests',
  'cost_total',
  'cost_input',
  'cost_output',
  'cost_cache_read',
  'cost_cache_write',
  'unpriced',
  'cached_prompt_cost',
  'no_cache_input_cost',
  'duration_sum',
  'duration_n',
  'ttft_sum',
  'ttft_n',
  'tps_sum',
  'tps_n',
  'first_ts',
  'last_ts',
];

/** The stats roll-up the page reads: two buckets a week apart. */
function writeStatsDb(home: string): void {
  fs.mkdirSync(path.join(home, '.omp'), { recursive: true });
  const db = new DatabaseSync(path.join(home, '.omp', 'stats.db'));
  const text = ['model', 'provider', 'folder', 'agent_type'];
  db.exec(
    `CREATE TABLE message_rollup (bucket REAL NOT NULL, ${text.map((c) => `${c} TEXT NOT NULL`).join(', ')}, ${NUMERIC.map((c) => `${c} REAL NOT NULL`).join(', ')})`,
  );
  const columns = ['bucket', ...text, ...NUMERIC];
  const insert = db.prepare(
    `INSERT INTO message_rollup (${columns.join(', ')}) VALUES (${columns.map(() => '?').join(', ')})`,
  );
  for (const [i, bucket] of BUCKETS.entries()) {
    const counts = NUMERIC.map((c) =>
      c === 'first_ts' ? bucket + 1000 : c === 'last_ts' ? bucket + 2000 : (i + 1) * 4,
    );
    insert.run(
      bucket,
      i === 0 ? 'fake-model-a' : 'fake-model-b',
      'fake-provider',
      '/fake/folder',
      'main',
      ...counts,
    );
  }
  db.close();
}

/** Two assistant turns of one fake Claude session, at local noon one and two days ago. */
function writeClaudeTranscript(home: string): void {
  const dir = path.join(home, '.claude', 'projects', '-fake-folder');
  fs.mkdirSync(dir, { recursive: true });
  const noon = (days: number) => {
    const at = new Date();
    at.setHours(12, 0, 0, 0);
    at.setDate(at.getDate() - days);
    return at.toISOString();
  };
  const turn = (n: number) =>
    JSON.stringify({
      type: 'assistant',
      sessionId: 'fake-session-1',
      requestId: `req_fake_${n}`,
      timestamp: noon(n),
      message: {
        id: `msg_fake_${n}`,
        usage: {
          input_tokens: 10 * n,
          output_tokens: 5 * n,
          cache_read_input_tokens: 100 * n,
          cache_creation_input_tokens: n,
        },
      },
    });
  fs.writeFileSync(path.join(dir, 'fake-session-1.jsonl'), `${turn(1)}\n${turn(2)}\n`);
}

/** What one implementation runs against. */
interface UsageSetup {
  /** The fake home (stats.db, ~/.claude/projects). */
  home: string;
  /** The fake omp's state: its call log and per-command payload overrides (omp.json). */
  state: string;
  /** Workspace the OMP reads run in. */
  cwd: string;
  /** The OMP command; resolved on every read. */
  command: () => OmpRunnerCommand;
}

interface UsageImplementation {
  name: string;
  /** Node's replies are recorded as the reference; every other implementation must equal them. */
  reference: boolean;
  start(setup: UsageSetup): Promise<UsageControl>;
  stop(): Promise<void>;
}

function nodeImplementation(): UsageImplementation {
  let saved: string | undefined;
  return {
    name: 'Node (company/usagePage.ts)',
    reference: true,
    start: async (setup) => {
      saved = process.env.CONTRACT_FAKES_STATE;
      process.env.CONTRACT_FAKES_STATE = setup.state;
      return createUsageReader({ command: setup.command, cwd: setup.cwd, home: setup.home });
    },
    stop: async () => {
      if (saved === undefined) delete process.env.CONTRACT_FAKES_STATE;
      else process.env.CONTRACT_FAKES_STATE = saved;
    },
  };
}

const reference = new Map<string, unknown>();

/** Drops the read time, the only field two implementations may differ in. */
function comparable(reply: unknown): unknown {
  const { generatedAt: _generatedAt, ...rest } = reply as Record<string, unknown>;
  return rest;
}

function failure(error: unknown): unknown {
  expect(error).toBeInstanceOf(CompanyError);
  const { code, message } = error as CompanyError;
  return { code, message };
}

const ISO = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z$/;

function usageConformance(implementation: UsageImplementation): void {
  /** Records the reference reply, or checks this one equals it. */
  const parity = (key: string, value: unknown) => {
    if (implementation.reference) reference.set(key, value);
    else expect(value).toEqual(reference.get(key));
  };

  describe(`usage conformance: ${implementation.name}`, () => {
    let root: string;
    let setup: UsageSetup;
    let usage: UsageControl;
    const ompCalls = () => {
      const log = path.join(setup.state, 'calls.jsonl');
      return (fs.existsSync(log) ? fs.readFileSync(log, 'utf-8') : '')
        .split('\n')
        .filter((line) => line.trim() !== '')
        .map((line) => (JSON.parse(line) as { args: string[] }).args.join(' '));
    };

    beforeAll(async () => {
      root = fs.mkdtempSync(path.join(os.tmpdir(), 'pa-conformance-usage-'));
      const home = path.join(root, 'home');
      const state = path.join(root, 'state');
      const cwd = path.join(root, 'workspace');
      for (const dir of [home, state, cwd]) fs.mkdirSync(dir, { recursive: true });
      writeStatsDb(home);
      writeClaudeTranscript(home);
      setup = { home, state, cwd, command: () => ({ file: process.execPath, args: [FAKE_OMP] }) };
      usage = await implementation.start(setup);
    }, 600_000);

    afterAll(async () => {
      await implementation.stop();
      fs.rmSync(root, { recursive: true, force: true });
    });

    it('TC-CONF-USAGE-01 limits: runs omp usage once and maps the accounts', async () => {
      const reply = await usage.limits(false);
      expect(reply.generatedAt).toMatch(ISO);
      expect(reply).toMatchObject({
        status: 'available',
        cached: false,
        capacity: [],
        snapshots: [
          {
            provider: 'openai-codex',
            accountId: 'ke*',
            accountLabel: 'fa*',
            fetchedAt: new Date(T0 - 56_814).toISOString(),
            status: 'available',
            windows: [
              {
                id: 'openai-codex:primary',
                label: '7 days',
                windowLabel: '7 days',
                durationMs: 604_800_000,
                used: 27,
                limit: 100,
                remaining: 73,
                usedFraction: 0.27,
                resetAt: new Date(T0 + 440_235_685).toISOString(),
                reportedUnit: 'percent',
                status: 'ok',
              },
            ],
          },
        ],
      });
      expect(ompCalls()).toEqual(['usage --json --redact']);
      parity('limits', comparable(reply));
    });

    it('TC-CONF-USAGE-02 limits: a second read inside the window is the cached reply', async () => {
      const reply = await usage.limits(true);
      expect(reply.cached).toBe(true);
      expect(ompCalls()).toEqual(['usage --json --redact']);
      parity('limits cached', comparable(reply));
    });

    it('TC-CONF-USAGE-03 history: limit snapshots and per-client burn for the window', async () => {
      const reply = await usage.history(7, false);
      expect(reply).toMatchObject({
        days: 7,
        sinceAt: new Date(T0 - 7 * 86_400_000).toISOString(),
        entries: [
          { provider: 'openai-codex', limitId: 'openai-codex:primary', usedFraction: 0.27 },
        ],
        clients: [{ name: 'fake-host' }],
      });
      expect(ompCalls().slice(1).sort()).toEqual([
        'usage --history --days 7 --json --redact',
        'usage clients --days 7 --json --redact',
      ]);
      parity('history', comparable(reply));
    });

    it('TC-CONF-USAGE-04 stats: the roll-up read from stats.db', async () => {
      const reply = await usage.stats('all', false);
      expect(reply).toMatchObject({ range: 'all', overall: { totalRequests: 12 } });
      parity('stats all', comparable(reply));
    });

    it('TC-CONF-USAGE-05 claude: usage per account from the transcripts', async () => {
      const reply = await usage.claude(7, false);
      expect(reply).toMatchObject({
        days: 7,
        complete: true,
        accounts: [{ sessions: 1, requests: 2 }],
      });
      parity('claude', comparable(reply));
    });

    it('TC-CONF-USAGE-06 history: output without a JSON line is usage_payload_invalid', async () => {
      fs.writeFileSync(path.join(setup.state, 'omp.json'), JSON.stringify({ history: 'not json' }));
      try {
        const error = await usage.history(30, false).catch((e: unknown) => e);
        const seen = failure(error);
        expect(seen).toEqual({
          code: 'usage_payload_invalid',
          message:
            'Dữ liệu sử dụng token không đúng định dạng tại usage history: không phải JSON (no JSON object line in output)',
        });
        parity('history invalid', seen);
      } finally {
        fs.rmSync(path.join(setup.state, 'omp.json'), { force: true });
      }
    });

    it('TC-CONF-USAGE-07 a failed read is not cached: the next one runs omp again', async () => {
      const before = ompCalls().length;
      await expect(usage.history(30, false)).resolves.toMatchObject({ days: 30 });
      expect(ompCalls().length - before).toBe(2);
    });
  });

  describe(`usage conformance: ${implementation.name}, OMP command unavailable`, () => {
    let root: string;
    let usage: UsageControl;

    beforeAll(async () => {
      root = fs.mkdtempSync(path.join(os.tmpdir(), 'pa-conformance-usage-'));
      for (const dir of ['home', 'state', 'workspace']) fs.mkdirSync(path.join(root, dir));
      usage = await implementation.start({
        home: path.join(root, 'home'),
        state: path.join(root, 'state'),
        cwd: path.join(root, 'workspace'),
        command: () => {
          throw new Error('no bundled omp');
        },
      });
    }, 600_000);

    afterAll(async () => {
      await implementation.stop();
      fs.rmSync(root, { recursive: true, force: true });
    });

    it('TC-CONF-USAGE-08 a read that cannot resolve the command is usage_unavailable', async () => {
      const seen = failure(await usage.history(7, false).catch((e: unknown) => e));
      expect(seen).toEqual({
        code: 'usage_unavailable',
        message: 'Không chạy được lệnh OMP: no bundled omp',
      });
      parity('unavailable', seen);
    });
  });

  describe(`usage conformance: ${implementation.name}, history and clients both run first`, () => {
    let root: string;
    let usage: UsageControl;

    beforeAll(async () => {
      root = fs.mkdtempSync(path.join(os.tmpdir(), 'pa-conformance-usage-'));
      for (const dir of ['home', 'state', 'workspace']) fs.mkdirSync(path.join(root, dir));
      // History prints no JSON while clients fails: the run failure must win over the parse.
      const omp = path.join(root, 'omp-clients-down.cjs');
      fs.writeFileSync(
        omp,
        [
          "if (process.argv[3] === 'clients') {",
          "  process.stderr.write('clients down\\n');",
          '  process.exitCode = 3;',
          "} else process.stdout.write('not json');",
        ].join('\n'),
      );
      usage = await implementation.start({
        home: path.join(root, 'home'),
        state: path.join(root, 'state'),
        cwd: path.join(root, 'workspace'),
        command: () => ({ file: process.execPath, args: [omp] }),
      });
    }, 600_000);

    afterAll(async () => {
      await implementation.stop();
      fs.rmSync(root, { recursive: true, force: true });
    });

    it('TC-CONF-USAGE-10 history: a failed run is reported before either output is parsed', async () => {
      const seen = failure(await usage.history(7, false).catch((e: unknown) => e));
      expect(seen).toEqual({
        code: 'usage_read_failed',
        message: 'Không đọc được dữ liệu sử dụng token: usage clients thoát với mã 3: clients down',
      });
      parity('history run first', seen);
    });
  });
}

/** The serve example, with the fake home as its home and the fake omp's state. */
function rustImplementation(): UsageImplementation {
  let rust: RustServe | undefined;
  return {
    name: 'stub + Rust (pa-services usage)',
    reference: false,
    start: async (setup) => {
      rust = await startServe(rustEnv(setup), USAGE_SERVICE);
      return rustUsage(rust.client, { command: setup.command, cwd: setup.cwd });
    },
    stop: async () => {
      await stopServe(rust);
      rust = undefined;
    },
  };
}

function rustEnv(setup: UsageSetup): NodeJS.ProcessEnv {
  return {
    ...process.env,
    HOME: setup.home,
    USERPROFILE: setup.home,
    CONTRACT_FAKES_STATE: setup.state,
  };
}

usageConformance(nodeImplementation());
if (hasRust) usageConformance(rustImplementation());

describe.runIf(hasRust)('swap: usage listed', () => {
  let root: string;
  let setup: UsageSetup;
  let rust: RustServe | undefined;

  beforeAll(async () => {
    root = fs.mkdtempSync(path.join(os.tmpdir(), 'pa-conformance-usage-'));
    for (const dir of ['home', 'state', 'workspace']) fs.mkdirSync(path.join(root, dir));
    setup = {
      home: path.join(root, 'home'),
      state: path.join(root, 'state'),
      cwd: path.join(root, 'workspace'),
      command: () => ({ file: process.execPath, args: [FAKE_OMP] }),
    };
    rust = await startServe(rustEnv(setup), USAGE_SERVICE);
  }, BUILD_TIMEOUT_MS);

  afterAll(async () => {
    await stopServe(rust);
    fs.rmSync(root, { recursive: true, force: true });
  });

  it('TC-CONF-USAGE-09 a usage command is answered through Rust and never builds the Node reader', async () => {
    const actual = await vi.importActual<typeof import('../../src/company/usagePage.js')>(
      '../../src/company/usagePage.js',
    );
    vi.mocked(createUsageReader)
      .mockClear()
      .mockImplementation(() => {
        throw new Error('the Node usage reader was built');
      });
    try {
      const replies: unknown[] = [];
      const requestId = 'conformance-usage-1';
      handleCompanyCommand(
        { type: 'usageLimitsRequest', requestId, force: false },
        (reply) => replies.push(reply),
        {
          services: null,
          privileged: true,
          executionAllowed: true,
          // The reader cli.ts builds when the host lists usage.
          usage: cliUsageReader(listed([USAGE_SERVICE]), (rust as RustServe).client, {
            command: setup.command,
            cwd: setup.cwd,
          }),
        },
      );
      const deadline = Date.now() + 20_000;
      while (replies.length === 0 && Date.now() < deadline)
        await new Promise((resolve) => setTimeout(resolve, 20));
      expect(replies).toEqual([
        expect.objectContaining({
          type: 'usageLimits',
          requestId,
          status: 'available',
          cached: false,
        }),
      ]);
      expect(vi.mocked(createUsageReader)).not.toHaveBeenCalled();
      const log = fs.readFileSync(path.join(setup.state, 'calls.jsonl'), 'utf-8');
      expect(
        log
          .trim()
          .split('\n')
          .map((line) => (JSON.parse(line) as { args: string[] }).args.join(' ')),
      ).toEqual(['usage --json --redact']);
    } finally {
      vi.mocked(createUsageReader).mockImplementation(actual.createUsageReader);
    }
  });

  it('TC-CONF-USAGE-11 usage not listed: cli.ts builds the Node reader', () => {
    vi.mocked(createUsageReader).mockClear();
    cliUsageReader(listed(['voice']), (rust as RustServe).client, {
      command: setup.command,
      cwd: setup.cwd,
    });
    expect(vi.mocked(createUsageReader)).toHaveBeenCalledTimes(1);
  });
});

/** The host's RPC settings with `services` listed (the endpoint and secret are unused here). */
function listed(services: string[]): RustRpcEnv {
  return { endpoint: 'unused', secret: 'unused', services: new Set(services) };
}
