/**
 * Launches the board command under test as a black box: a temp HOME and
 * USERPROFILE, discovery read back from ~/.pixel-agents/server.json, readiness
 * from the standard ready line plus /api/health. The command comes from
 * PIXEL_AGENTS_BOARD_CMD (default: the Node CLI bundle), so the same suite
 * runs unchanged against the Rust host.
 */
import { spawn } from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';

import { fakeEnv, type Fakes, installFakes } from './fakes.js';

export const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
export const DEFAULT_BOARD_CMD = 'node dist/cli.js';
const READY_LINE = /Pixel Agents server running at \S+\s/;
const START_TIMEOUT_MS = 30_000;
const RUN_TIMEOUT_MS = 15_000;
const STOP_GRACE_MS = 3_000;
const POLL_MS = 50;

export interface Board {
  /** http://127.0.0.1:<port> */
  url: string;
  port: number;
  /** Never log this. */
  token: string;
  pid: number;
  /** The engine that answers, read from who wrote server.json (not from the command). */
  engine: 'rust' | 'node';
  home: string;
  workspace: string;
  /** The fake programs on the board's PATH, when the launch asked for any. */
  fakes?: Fakes;
  /** stdout + stderr so far, with the token replaced by <token>. */
  output(): string;
  stop(): Promise<void>;
}

export interface LaunchOptions {
  /** Extra board flags, after the harness's own. */
  args?: string[];
  /** Fake programs (contract/fakes/bin/<name>.cjs) to put first on the board's PATH. */
  fakes?: string[];
  /** Extra environment for the board, applied last (undefined removes a variable). */
  env?: Record<string, string | undefined>;
  /** Keep the browser reaper on (the harness turns it off by default). */
  browserReaper?: boolean;
  /** Seeds files into the temp home and workspace before the board starts. */
  setup?: (dirs: { home: string; workspace: string }) => void;
}

export interface RunResult {
  code: number | null;
  stdout: string;
  stderr: string;
}

/** The board command under test. */
export function boardCommand(): string {
  return process.env.PIXEL_AGENTS_BOARD_CMD?.trim() || DEFAULT_BOARD_CMD;
}

/** The engine the board command runs: `rust` only with `--engine rust` or `--engine=rust`. */
export function boardEngine(command = boardCommand()): 'rust' | 'node' {
  const parts = command.split(/\s+/);
  const at = parts.indexOf('--engine');
  const value = at >= 0 ? parts[at + 1] : parts.find((p) => p.startsWith('--engine='))?.slice(9);
  return value === 'rust' ? 'rust' : 'node';
}

/**
 * The engine that really serves a board, whatever its command says: with `--engine rust` the
 * spawned binary writes its own pid to server.json; under `--engine node` its Node child does.
 */
export function servingEngine(
  file: string,
  spawnedPid: number | undefined,
  servingPid: number | undefined,
): 'rust' | 'node' {
  const itself = spawnedPid !== undefined && spawnedPid === servingPid;
  return itself && file !== process.execPath ? 'rust' : 'node';
}

/** The default command runs the CLI bundle; without it every board test would fail obscurely. */
export function assertBoardBuilt(command: string, root = REPO_ROOT): void {
  if (command !== DEFAULT_BOARD_CMD) return;
  const cli = path.join(root, 'dist', 'cli.js');
  if (!fs.existsSync(cli)) throw new Error(`${cli} is missing: run node esbuild.js first`);
}

/** A part of the command line that names a file (a bare word such as `rust` is an argument). */
const looksLikePath = (part: string) => /[\\/]/.test(part) || /\.(js|exe|cmd)$/i.test(part);

/**
 * Splits a command line on spaces, honouring double quotes; repo-relative paths become absolute.
 * Only parts that look like paths are resolved, so `--engine rust` keeps `rust` even though the
 * repo has a `rust/` folder.
 */
export function resolveCommand(command: string): { file: string; args: string[] } {
  assertBoardBuilt(command);
  const parts = [...command.matchAll(/"([^"]*)"|(\S+)/g)].map((m) => m[1] ?? m[2]);
  const absolute = (part: string) => {
    const candidate = path.resolve(REPO_ROOT, part);
    return looksLikePath(part) && !path.isAbsolute(part) && fs.existsSync(candidate)
      ? candidate
      : part;
  };
  const [file, ...args] = parts.map(absolute);
  if (file === undefined) throw new Error('PIXEL_AGENTS_BOARD_CMD is empty');
  return { file: file === 'node' ? process.execPath : file, args };
}

/** A herdr endpoint nothing listens on, so the board never reaches the operator's herdr. */
function unreachableHerdr(home: string): string {
  return process.platform === 'win32'
    ? `\\\\.\\pipe\\${path.basename(home)}-no-herdr`
    : path.join(home, 'no-herdr.sock');
}

/** Isolated environment: the board sees only the temp home, never the operator's. */
export function boardEnv(home: string): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = {
    ...process.env,
    HOME: home,
    USERPROFILE: home,
    APPDATA: path.join(home, 'AppData', 'Roaming'),
    LOCALAPPDATA: path.join(home, 'AppData', 'Local'),
    XDG_CONFIG_HOME: path.join(home, '.config'),
    // A missing OMP entry makes OMP reads fail fast instead of running the machine's real OMP.
    OMP_CLI_ENTRY: path.join(home, 'no-omp'),
    HERDR_SOCKET_PATH: unreachableHerdr(home),
  };
  // The board's local git guard scans only an empty folder: never the operator's repos, whose
  // first scan runs `--fetch --backup` (a push of every unpushed head).
  env.PIXEL_AGENTS_GIT_GUARD_ROOTS = path.join(home, 'git-guard-roots');
  fs.mkdirSync(env.PIXEL_AGENTS_GIT_GUARD_ROOTS, { recursive: true });
  // Adds a debugLog field to server.json; not part of the contract.
  delete env.PIXEL_AGENTS_DEBUG_LOG;
  // The Rust host then logs under the temp LOCALAPPDATA/HOME, never the operator's board.log.
  delete env.PIXEL_AGENTS_BOARD_LOG;
  // The operator's real keys and sessions never reach the board under test.
  delete env.GROQ_API_KEY;
  delete env.HERDR_SESSION;
  return env;
}

/** boardEnv plus the launch's fakes and extra variables. */
function launchEnv(home: string, options: LaunchOptions, fakes?: Fakes): NodeJS.ProcessEnv {
  const base = boardEnv(home);
  const env = fakes ? fakeEnv(base, fakes) : base;
  for (const [key, value] of Object.entries(options.env ?? {})) {
    if (value === undefined) delete env[key];
    else env[key] = value;
  }
  return env;
}

/** Resolves once check() holds, polling; rejects after timeoutMs. */
export async function eventually(
  check: () => boolean | Promise<boolean>,
  timeoutMs = 5_000,
): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (await check()) return;
    await new Promise((resolve) => setTimeout(resolve, POLL_MS));
  }
  throw new Error(`condition not met within ${timeoutMs} ms`);
}

/** Keeps a stopped board's output (token redacted) for a CI artifact, when a folder is named. */
function keepLog(name: string, output: string): void {
  const dir = process.env.PIXEL_AGENTS_CONTRACT_LOG_DIR;
  if (!dir) return;
  fs.mkdirSync(dir, { recursive: true });
  // An older token (--rotate-token) can still be in there: every token query value goes.
  const safe = output.replace(/token=[^\s&<]+/g, 'token=<token>');
  fs.writeFileSync(path.join(dir, `${name}.log`), safe);
}

function removeDir(dir: string): void {
  try {
    fs.rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
  } catch {
    // A just-killed process can keep a file locked on Windows; the OS temp cleanup takes it.
  }
}

/** Runs the board command to completion (for flags that exit, such as --help). */
export async function runBoard(args: string[]): Promise<RunResult> {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), 'pxl-contract-home-'));
  const { file, args: baseArgs } = resolveCommand(boardCommand());
  try {
    return await new Promise<RunResult>((resolve, reject) => {
      const child = spawn(file, [...baseArgs, ...args], {
        cwd: home,
        env: boardEnv(home),
        stdio: ['ignore', 'pipe', 'pipe'],
        timeout: RUN_TIMEOUT_MS,
      });
      let stdout = '';
      let stderr = '';
      child.stdout.on('data', (chunk: Buffer) => (stdout += chunk.toString()));
      child.stderr.on('data', (chunk: Buffer) => (stderr += chunk.toString()));
      child.on('error', reject);
      child.on('close', (code) => resolve({ code, stdout, stderr }));
    });
  } finally {
    removeDir(home);
  }
}

interface Discovery {
  port: number;
  pid: number;
  token: string;
}

function readDiscovery(home: string): Discovery | null {
  try {
    const raw = JSON.parse(
      fs.readFileSync(path.join(home, '.pixel-agents', 'server.json'), 'utf-8'),
    ) as Partial<Discovery>;
    const valid =
      Number.isInteger(raw.port) && Number.isInteger(raw.pid) && typeof raw.token === 'string';
    return valid ? (raw as Discovery) : null;
  } catch {
    return null; // absent or mid-write
  }
}

async function healthy(port: number): Promise<boolean> {
  try {
    return (await fetch(`http://127.0.0.1:${port}/api/health`)).ok;
  } catch {
    return false;
  }
}

/** Starts the board on an OS-assigned port and waits until it is ready. */
export async function launch(options: LaunchOptions = {}): Promise<Board> {
  // Canonical spellings: the board reports real paths, and the OS temp dir may not be one
  // (an 8.3 short name such as RUNNER~1 on Windows runners, /var -> /private/var on macOS).
  const home = fs.realpathSync.native(fs.mkdtempSync(path.join(os.tmpdir(), 'pxl-contract-home-')));
  const workspace = fs.realpathSync.native(
    fs.mkdtempSync(path.join(os.tmpdir(), 'pxl-contract-ws-')),
  );
  const { file, args } = resolveCommand(boardCommand());
  const fakes = options.fakes?.length
    ? installFakes(path.join(home, '.contract-fakes'), options.fakes)
    : undefined;
  options.setup?.({ home, workspace });
  const reaperFlag = options.browserReaper ? [] : ['--no-browser-reaper'];
  const child = spawn(
    file,
    [...args, '--workspace', workspace, ...reaperFlag, ...(options.args ?? [])],
    { cwd: workspace, env: launchEnv(home, options, fakes), stdio: ['ignore', 'pipe', 'pipe'] },
  );
  let raw = '';
  let discovery: Discovery | null = null;
  child.stdout.on('data', (chunk: Buffer) => (raw += chunk.toString()));
  child.stderr.on('data', (chunk: Buffer) => (raw += chunk.toString()));
  const output = () =>
    discovery
      ? raw.replaceAll(discovery.token, '<token>')
      : raw.replace(/token=[^\s&]+/g, 'token=<token>');

  const stop = async (): Promise<void> => {
    if (child.exitCode === null && child.signalCode === null) {
      const closed = new Promise<void>((resolve) => child.once('close', () => resolve()));
      child.kill('SIGTERM');
      await Promise.race([closed, new Promise((resolve) => setTimeout(resolve, STOP_GRACE_MS))]);
      if (child.exitCode === null && child.signalCode === null) child.kill('SIGKILL');
    }
    keepLog(path.basename(home), output());
    removeDir(home);
    removeDir(workspace);
  };

  try {
    await eventually(async () => {
      if (child.exitCode !== null)
        throw new Error(`board exited with ${child.exitCode} before it was ready`);
      discovery ??= readDiscovery(home);
      return discovery !== null && READY_LINE.test(raw) && (await healthy(discovery.port));
    }, START_TIMEOUT_MS);
  } catch (error) {
    await stop();
    throw new Error(
      `${error instanceof Error ? error.message : String(error)}\n${output().slice(-4_000)}`,
    );
  }
  const { port, pid, token } = discovery as unknown as Discovery;
  const engine = servingEngine(file, child.pid, pid);
  if (boardEngine() === 'rust' && engine !== 'rust') {
    await stop();
    throw new Error('the board command names --engine rust but another process serves the board');
  }
  return {
    url: `http://127.0.0.1:${port}`,
    port,
    pid,
    engine,
    token,
    home,
    workspace,
    fakes,
    output,
    stop,
  };
}
