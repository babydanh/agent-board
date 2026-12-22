/**
 * The full-binary launcher (task 0.7): boots the real board command, not the in-process
 * e2e/fixtures/company-host.ts, so the same Company spec drives `node dist/cli.js` today and
 * `pixel-agents --engine rust|node` later. The command comes from PIXEL_AGENTS_BOARD_CMD, split
 * and isolated exactly as the contract launcher does (contract/src/launch.ts resolveCommand and
 * boardEnv, mirrored here because that module is ESM and this suite is CommonJS; the parity is
 * pinned by contract/tests/e2e-binary-launcher.test.ts). OMP is the same scripted
 * mock-omp-company.cjs the in-process host runs.
 */
import { type ChildProcess, spawn, spawnSync } from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';

import { type CompanySmokeHost, seedCompanyWorkspace } from './company.js';

/** The Playwright project that runs the spec through this launcher. */
export const BINARY_PROJECT = 'binary';
export const DEFAULT_BOARD_CMD = 'node dist/cli.js';

const ROOT = path.resolve(__dirname, '../..');
const MOCK_OMP = path.join(ROOT, 'e2e', 'fixtures', 'mock-omp-company.cjs');
const READY_LINE = /Pixel Agents server running at (http:\/\/\S+)\s/;
const START_TIMEOUT_MS = 60_000;
const STOP_GRACE_MS = 10_000;
const POLL_MS = 100;

/** A part of the command line that names a file (a bare word such as `rust` is an argument). */
const looksLikePath = (part: string): boolean =>
  /[\\/]/.test(part) || /\.(js|exe|cmd)$/i.test(part);

/** Splits a command line on spaces, honouring double quotes; repo-relative paths become absolute. */
export function splitBoardCommand(command: string, root = ROOT): { file: string; args: string[] } {
  if (command === DEFAULT_BOARD_CMD && !fs.existsSync(path.join(root, 'dist', 'cli.js'))) {
    throw new Error(`${path.join(root, 'dist', 'cli.js')} is missing: run node esbuild.js first`);
  }
  const parts = [...command.matchAll(/"([^"]*)"|(\S+)/g)].map((m) => m[1] ?? m[2]);
  const absolute = (part: string): string => {
    const candidate = path.resolve(root, part);
    return looksLikePath(part) && !path.isAbsolute(part) && fs.existsSync(candidate)
      ? candidate
      : part;
  };
  const [file, ...args] = parts.map(absolute);
  if (file === undefined) {
    throw new Error('PIXEL_AGENTS_BOARD_CMD is empty');
  }
  return { file: file === 'node' ? process.execPath : file, args };
}

/** The engine that really serves the board, as contract/src/launch.ts servingEngine tells it. */
export function servedBy(
  file: string,
  spawnedPid: number | undefined,
  servingPid: number | undefined,
): 'rust' | 'node' {
  const itself = spawnedPid !== undefined && spawnedPid === servingPid;
  return itself && file !== process.execPath ? 'rust' : 'node';
}

/** The pid in the board's discovery file; undefined when there is none. */
function discoveryPid(home: string): number | undefined {
  try {
    const file = path.join(home, '.pixel-agents', 'server.json');
    return (JSON.parse(fs.readFileSync(file, 'utf8')) as { pid?: number }).pid;
  } catch {
    return undefined;
  }
}

/** A herdr endpoint nothing listens on, so the board never reaches the operator's herdr. */
function unreachableHerdr(home: string): string {
  return process.platform === 'win32'
    ? `\\\\.\\pipe\\${path.basename(home)}-no-herdr`
    : path.join(home, 'no-herdr.sock');
}

/**
 * The board's environment: only the temp home (never the operator's ~/.pixel-agents or ~/.omp),
 * no herdr, an empty git-guard root, no inherited keys or log paths, and the mock OMP run by
 * this Node.
 */
export function companyBoardEnv(
  home: string,
  base: NodeJS.ProcessEnv = process.env,
): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = {
    ...base,
    HOME: home,
    USERPROFILE: home,
    APPDATA: path.join(home, 'AppData', 'Roaming'),
    LOCALAPPDATA: path.join(home, 'AppData', 'Local'),
    XDG_CONFIG_HOME: path.join(home, '.config'),
    OMP_CLI_ENTRY: MOCK_OMP,
    BUN: process.execPath,
    HERDR_SOCKET_PATH: unreachableHerdr(home),
    PIXEL_AGENTS_GIT_GUARD_ROOTS: path.join(home, 'git-guard-roots'),
  };
  fs.mkdirSync(env.PIXEL_AGENTS_GIT_GUARD_ROOTS as string, { recursive: true });
  for (const key of [
    'PIXEL_AGENTS_DEBUG_LOG',
    'PIXEL_AGENTS_BOARD_LOG',
    'GROQ_API_KEY',
    'HERDR_SESSION',
  ]) {
    delete env[key];
  }
  return env;
}

/** True when every --project on the command line is the binary one (it needs no VS Code). */
export function runsOnlyBinaryProject(argv: readonly string[] = process.argv): boolean {
  const projects: string[] = [];
  argv.forEach((arg, i) => {
    if (arg === '--project' && argv[i + 1] !== undefined) {
      projects.push(argv[i + 1]);
    } else if (arg.startsWith('--project=')) {
      projects.push(arg.slice('--project='.length));
    }
  });
  return projects.length > 0 && projects.every((name) => name === BINARY_PROJECT);
}

const running = (child: ChildProcess): boolean =>
  child.exitCode === null && child.signalCode === null;

function waitExit(child: ChildProcess, ms: number): Promise<void> {
  if (!running(child)) {
    return Promise.resolve();
  }
  return new Promise((resolve) => {
    const timer = setTimeout(resolve, ms);
    child.once('exit', () => {
      clearTimeout(timer);
      resolve();
    });
  });
}

/** Signals the board's process group; an already-empty group is not an error. */
function signalGroup(pid: number, signal: NodeJS.Signals): void {
  try {
    process.kill(-pid, signal);
  } catch {
    // ESRCH: every member has exited.
  }
}

/**
 * Stops the board and everything it started. POSIX: SIGTERM to the board (its own graceful
 * shutdown), then SIGKILL to its whole process group. Windows: taskkill /T /F on the tree.
 */
async function stopTree(child: ChildProcess): Promise<void> {
  const pid = child.pid;
  if (pid === undefined) {
    return;
  }
  if (process.platform === 'win32') {
    if (running(child)) {
      const killer = spawn('taskkill', ['/PID', String(pid), '/T', '/F'], {
        stdio: 'ignore',
        windowsHide: true,
      });
      await new Promise((resolve) => killer.once('close', resolve).once('error', resolve));
    }
    await waitExit(child, STOP_GRACE_MS);
    return;
  }
  if (running(child)) {
    child.kill('SIGTERM');
    await waitExit(child, STOP_GRACE_MS);
  }
  signalGroup(pid, 'SIGKILL');
  await waitExit(child, STOP_GRACE_MS);
}

/** The last resort when the worker exits without close() (timeout, crash): kills the tree now. */
function killTreeSync(pid: number): void {
  if (process.platform === 'win32') {
    spawnSync('taskkill', ['/PID', String(pid), '/T', '/F'], {
      stdio: 'ignore',
      windowsHide: true,
    });
  } else {
    signalGroup(pid, 'SIGKILL');
  }
}

async function healthy(origin: string): Promise<boolean> {
  try {
    return (await fetch(`${origin}/api/health`)).ok;
  } catch {
    return false;
  }
}

/** Resolves the URL of the board's ready line once /api/health answers; rejects on exit or timeout. */
async function waitReady(
  child: ChildProcess,
  output: () => string,
  timeoutMs: number,
): Promise<string> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (!running(child)) {
      throw new Error(
        `board exited with ${String(child.exitCode ?? child.signalCode)} before it was ready`,
      );
    }
    const url = READY_LINE.exec(output())?.[1];
    if (url !== undefined && (await healthy(new URL(url).origin))) {
      return url;
    }
    await new Promise((resolve) => setTimeout(resolve, POLL_MS));
  }
  throw new Error(`board was not ready within ${timeoutMs} ms`);
}

/** Boots PIXEL_AGENTS_BOARD_CMD (or options.command) on the seeded Company workspace. */
export async function startCompanyBinaryHost(
  options: { command?: string; startTimeoutMs?: number } = {},
): Promise<CompanySmokeHost & { engine: 'rust' | 'node' }> {
  const command =
    options.command ?? (process.env.PIXEL_AGENTS_BOARD_CMD?.trim() || DEFAULT_BOARD_CMD);
  const { file, args } = splitBoardCommand(command);
  const home = fs.mkdtempSync(path.join(os.tmpdir(), 'pixel-company-bin-e2e-'));
  const removeHome = (): void => {
    try {
      fs.rmSync(home, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
    } catch {
      // A just-killed process can keep a file locked on Windows; the OS temp cleanup takes it.
    }
  };
  let workspacePath: string;
  let child: ChildProcess;
  try {
    workspacePath = await seedCompanyWorkspace(home);
    child = spawn(file, [...args, '--workspace', workspacePath, '--no-browser-reaper'], {
      cwd: workspacePath,
      env: companyBoardEnv(home),
      stdio: ['ignore', 'pipe', 'pipe'],
      // POSIX: its own process group, so stop() reaches every process the board started.
      detached: process.platform !== 'win32',
      windowsHide: true,
    });
  } catch (error) {
    removeHome();
    throw error;
  }
  let raw = '';
  child.stdout?.on('data', (chunk: Buffer) => (raw += chunk.toString()));
  child.stderr?.on('data', (chunk: Buffer) => (raw += chunk.toString()));
  child.once('error', (error) => (raw += `\n[spawn error] ${error.message}\n`));
  // The token never reaches a report: every token query value is redacted.
  const logs = (): string => raw.replace(/token=[^\s&]+/g, 'token=<token>');
  const onWorkerExit = (): void => {
    if (child.pid !== undefined) {
      killTreeSync(child.pid);
    }
  };
  process.once('exit', onWorkerExit);
  let closing: Promise<void> | undefined;
  const close = (): Promise<void> => {
    closing ??= stopTree(child).finally(() => {
      process.removeListener('exit', onWorkerExit);
      removeHome();
    });
    return closing;
  };
  try {
    const url = await waitReady(child, () => raw, options.startTimeoutMs ?? START_TIMEOUT_MS);
    const engine = servedBy(file, child.pid, discoveryPid(home));
    raw += `\n[launcher] board served by the ${engine} engine\n`;
    return { url, workspacePath, child, logs, close, engine };
  } catch (error) {
    await close();
    const reason = error instanceof Error ? error.message : String(error);
    throw new Error(`${reason}\n${logs().slice(-4_000)}`);
  }
}
