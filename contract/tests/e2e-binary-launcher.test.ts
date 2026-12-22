/**
 * TC-E2E-BIN-01..05 (task 0.7): the full-binary Playwright launcher (e2e/helpers/companyBinary.ts),
 * checked without a browser against a fake board script: command splitting as contract's
 * resolveCommand, the isolated environment as contract's boardEnv plus the mock omp, the standard
 * ready line, a whole-tree stop, and the binary-only run that skips the VS Code download.
 */
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';

import { afterEach, describe, expect, it } from 'vitest';

import {
  BINARY_PROJECT,
  companyBoardEnv,
  runsOnlyBinaryProject,
  servedBy,
  splitBoardCommand,
  startCompanyBinaryHost,
} from '../../e2e/helpers/companyBinary.js';
import { boardEnv, eventually, REPO_ROOT, resolveCommand, servingEngine } from '../src/launch.js';

const MOCK_OMP = path.join(REPO_ROOT, 'e2e', 'fixtures', 'mock-omp-company.cjs');
const TOKEN = 'SECRET-e2e-bin-token';

/** A board stand-in: one grandchild, a health route, then the standard ready line. */
const FAKE_BOARD = `
const fs = require('node:fs');
const http = require('node:http');
const path = require('node:path');
const { spawn } = require('node:child_process');
const args = process.argv.slice(2);
if (args[0] === 'fail') {
  console.error('fake board cannot start token=${TOKEN}');
  process.exit(3);
}
// Detached on Windows so it leaves Node's kill-on-close job, as a Rust host's children do.
const grandchild = spawn(process.execPath, ['-e', 'setInterval(() => {}, 1000)'], {
  stdio: 'ignore',
  detached: process.platform === 'win32',
});
const server = http.createServer((req, res) => res.end(req.url === '/api/health' ? 'ok' : ''));
server.listen(0, '127.0.0.1', () => {
  const workspace = args[args.indexOf('--workspace') + 1];
  const pick = ['HOME', 'USERPROFILE', 'OMP_CLI_ENTRY', 'BUN', 'PIXEL_AGENTS_GIT_GUARD_ROOTS'];
  const env = Object.fromEntries(pick.map((k) => [k, process.env[k] ?? null]));
  fs.writeFileSync(path.join(workspace, 'board-seen.json'),
    JSON.stringify({ args, env, pid: process.pid, grandchild: grandchild.pid }));
  console.log('\\n  Pixel Agents server running at http://127.0.0.1:' + server.address().port +
    '/?token=${TOKEN}\\n');
});
`;

const temps: string[] = [];
function tempDir(prefix: string): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  temps.push(dir);
  return dir;
}

function fakeBoard(): string {
  const file = path.join(tempDir('pxl-e2e-bin-fake-'), 'fake-board.cjs');
  fs.writeFileSync(file, FAKE_BOARD);
  return file;
}

function alive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

afterEach(() => {
  for (const dir of temps.splice(0)) fs.rmSync(dir, { recursive: true, force: true });
});

describe('TC-E2E-BIN-01 the board command splits as the contract launcher splits it', () => {
  it.each([
    'pixel-agents.exe --engine rust',
    '"C:/Program Files/pa/pixel-agents.exe" --engine=node --hide-token',
    'node contract/src/launch.ts --engine node',
  ])('%s', (command) => {
    expect(splitBoardCommand(command)).toEqual(resolveCommand(command));
  });

  it('runs the default Node CLI bundle with this Node', () => {
    const root = tempDir('pxl-e2e-bin-root-');
    fs.mkdirSync(path.join(root, 'dist'));
    fs.writeFileSync(path.join(root, 'dist', 'cli.js'), '');
    expect(splitBoardCommand('node dist/cli.js', root)).toEqual({
      file: process.execPath,
      args: [path.join(root, 'dist', 'cli.js')],
    });
  });

  it('refuses the default command before the bundle is built', () => {
    const root = tempDir('pxl-e2e-bin-root-');
    expect(() => splitBoardCommand('node dist/cli.js', root)).toThrow(/node esbuild\.js/);
  });
});

describe('TC-E2E-BIN-02 the board sees only the temp home and the mock omp', () => {
  it("is the contract's boardEnv with OMP_CLI_ENTRY on the mock and BUN on this Node", () => {
    const home = tempDir('pxl-e2e-bin-home-');
    const base = { ...process.env, BUN: '/real/bun', GROQ_API_KEY: 'real-key' };
    const env = companyBoardEnv(home, base);
    const contract = boardEnv(home);
    expect([env.OMP_CLI_ENTRY, env.BUN, env.GROQ_API_KEY]).toEqual([
      MOCK_OMP,
      process.execPath,
      undefined,
    ]);
    const { OMP_CLI_ENTRY: _a, BUN: _b, ...rest } = env;
    const { OMP_CLI_ENTRY: _c, BUN: _d, ...contractRest } = contract;
    expect(rest).toEqual(contractRest);
    expect(fs.readdirSync(env.PIXEL_AGENTS_GIT_GUARD_ROOTS ?? '')).toEqual([]);
  });
});

describe('TC-E2E-BIN-08 the engine that serves the board', () => {
  it.each([
    ['/t/pixel-agents', 10, 10],
    ['/t/pixel-agents', 10, 11],
    ['/t/pixel-agents', 10, undefined],
    [process.execPath, 10, 10],
  ])('%s spawned as %s, served by %s: as the contract launcher tells it', (file, spawned, pid) => {
    expect(servedBy(file, spawned, pid)).toBe(servingEngine(file, spawned, pid));
  });
});

describe('TC-E2E-BIN-03 ready line, isolation and a whole-tree stop', () => {
  it('opens the ready URL from PIXEL_AGENTS_BOARD_CMD and leaves no process behind', async () => {
    const saved = process.env.PIXEL_AGENTS_BOARD_CMD;
    process.env.PIXEL_AGENTS_BOARD_CMD = `"${process.execPath}" "${fakeBoard()}"`;
    let host;
    try {
      host = await startCompanyBinaryHost();
    } finally {
      if (saved === undefined) delete process.env.PIXEL_AGENTS_BOARD_CMD;
      else process.env.PIXEL_AGENTS_BOARD_CMD = saved;
    }
    const seen = JSON.parse(
      fs.readFileSync(path.join(host.workspacePath, 'board-seen.json'), 'utf8'),
    ) as {
      args: string[];
      env: Record<string, string | null>;
      pid: number;
      grandchild: number;
    };
    const home = path.dirname(host.workspacePath);
    expect(host.url).toMatch(new RegExp(`^http://127\\.0\\.0\\.1:\\d+/\\?token=${TOKEN}$`));
    expect(seen.args).toEqual(['--workspace', host.workspacePath, '--no-browser-reaper']);
    expect(seen.env).toMatchObject({ HOME: home, USERPROFILE: home, OMP_CLI_ENTRY: MOCK_OMP });
    expect(home).not.toBe(os.homedir());
    expect(fs.existsSync(path.join(host.workspacePath, 'package.json'))).toBe(true);
    expect(host.logs()).toContain('Pixel Agents server running at');
    expect(host.logs()).not.toContain(TOKEN);

    await host.close();
    await eventually(() => !alive(seen.pid) && !alive(seen.grandchild), 10_000);
    expect(fs.existsSync(home)).toBe(false);
  }, 30_000);
});

describe('TC-E2E-BIN-04 a board that dies before it is ready', () => {
  it('rejects with its exit code and output, the token redacted', async () => {
    const command = `"${process.execPath}" "${fakeBoard()}" fail`;
    const error = await startCompanyBinaryHost({ command }).then(
      () => undefined,
      (e: unknown) => e as Error,
    );
    expect(error?.message).toMatch(/exited with 3/);
    expect(error?.message).toContain('fake board cannot start');
    expect(error?.message).not.toContain(TOKEN);
  }, 30_000);
});

describe('TC-E2E-BIN-06 a board command that cannot start', () => {
  it('rejects at once with the spawn error, not after the start timeout', async () => {
    const command = path.join(tempDir('pxl-e2e-bin-missing-'), 'no-such-board.exe');
    const started = Date.now();
    const error = await startCompanyBinaryHost({ command, startTimeoutMs: 20_000 }).then(
      () => undefined,
      (e: unknown) => e as Error,
    );
    expect(error?.message).toMatch(/ENOENT/);
    expect(Date.now() - started).toBeLessThan(5_000);
  }, 30_000);
});

describe('TC-E2E-BIN-07 a worker that exits without close()', () => {
  it('takes the board and its children with it', async () => {
    const driver = path.join(tempDir('pxl-e2e-bin-driver-'), 'driver.mjs');
    const helper = path.join(REPO_ROOT, 'e2e', 'helpers', 'companyBinary.ts');
    fs.writeFileSync(
      driver,
      [
        "import { pathToFileURL } from 'node:url';",
        `const m = await import(pathToFileURL(${JSON.stringify(helper)}).href);`,
        'const { startCompanyBinaryHost } = m.default ?? m;',
        'const host = await startCompanyBinaryHost({ command: process.argv[2] });',
        'console.log(JSON.stringify({ workspace: host.workspacePath }));',
        'process.exit(0);',
      ].join('\n'),
    );
    const command = `"${process.execPath}" "${fakeBoard()}"`;
    const { execFileSync } = await import('node:child_process');
    const out = execFileSync(process.execPath, ['--import', 'tsx', driver, command], {
      cwd: REPO_ROOT,
      encoding: 'utf8',
      timeout: 25_000,
    });
    const { workspace } = JSON.parse(out.trim().split('\n').pop() ?? '{}') as { workspace: string };
    temps.push(path.dirname(workspace));
    const seen = JSON.parse(fs.readFileSync(path.join(workspace, 'board-seen.json'), 'utf8')) as {
      pid: number;
      grandchild: number;
    };
    try {
      await eventually(() => !alive(seen.pid) && !alive(seen.grandchild), 10_000);
    } finally {
      for (const pid of [seen.pid, seen.grandchild]) {
        if (alive(pid)) process.kill(pid, 'SIGKILL');
      }
    }
  }, 40_000);
});

describe('TC-E2E-BIN-05 only a binary-only run skips the VS Code download', () => {
  it.each([
    [['node', 'cli.js', 'test', '--project', BINARY_PROJECT], true],
    [['node', 'cli.js', 'test', `--project=${BINARY_PROJECT}`], true],
    [['node', 'cli.js', 'test'], false],
    [['node', 'cli.js', 'test', '--project', 'in-process'], false],
    [['node', 'cli.js', 'test', '--project', BINARY_PROJECT, '--project', 'in-process'], false],
  ])('%j -> %s', (argv, expected) => {
    expect(runsOnlyBinaryProject(argv)).toBe(expected);
  });
});
