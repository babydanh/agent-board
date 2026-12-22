/**
 * Fake external programs for the board under test. Each fake is a script in
 * contract/fakes/bin/<name>.cjs; installFakes() puts a same-named entry point
 * in a temp bin directory (a copy of a compiled shim exe on Windows, a sh
 * script elsewhere), and fakeEnv() puts that directory first on PATH in the
 * environment handed to the board only. The real PATH is never changed.
 */
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as os from 'node:os';
import * as path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const FAKES_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', 'fakes');
const FAKES_BIN = path.join(FAKES_ROOT, 'bin');
const SHIM_SOURCE = path.join(FAKES_ROOT, 'shim.cs');
const CSC = path.join(
  process.env.WINDIR ?? 'C:\\Windows',
  'Microsoft.NET',
  'Framework64',
  'v4.0.30319',
  'csc.exe',
);

/** One file per P3 slice, `contract/fakes/slices/<slice>.ts`, so slice lanes never edit this file. */
const SLICE_FAKES_DIR = path.join(FAKES_ROOT, 'slices');

/** What one slice adds to the fakes: the fake programs its contract tests install. */
export interface SliceFakes {
  readonly programs: readonly string[];
}

/** Every slice's fakes file, keyed by file name (the slice), found by a directory scan. */
export async function loadSliceFakes(): Promise<Record<string, SliceFakes>> {
  const files = fs
    .readdirSync(SLICE_FAKES_DIR)
    .filter((name) => name.endsWith('.ts'))
    .sort();
  const loaded: Record<string, SliceFakes> = {};
  for (const name of files) {
    const module = (await import(pathToFileURL(path.join(SLICE_FAKES_DIR, name)).href)) as {
      fakes?: SliceFakes;
    };
    if (module.fakes) loaded[name.slice(0, -'.ts'.length)] = module.fakes;
  }
  return loaded;
}

/** The fake omp entry point: set OMP_CLI_ENTRY to it and BUN to a Node executable. */
export const OMP_FAKE_ENTRY = path.join(FAKES_BIN, 'omp.cjs');

const common = createRequire(import.meta.url)(path.join(FAKES_BIN, '_common.cjs')) as {
  PNG_1X1_BASE64: string;
};
export const PNG_1X1 = Buffer.from(common.PNG_1X1_BASE64, 'base64');

export interface FakeCall {
  args: string[];
}

export interface Fakes {
  /** Directory put first on the board's PATH. */
  bin: string;
  /** Directory of the fakes' config files and call log. */
  state: string;
  /** The calls made so far, in order, optionally of one program only. */
  calls(name?: string): FakeCall[];
  /** Scripted behaviour for one program, read by the fake at each call. */
  configure(name: string, config: unknown): void;
}

/** Compiles the Windows shim once per shim source, shared by all test files. */
function windowsShim(): string {
  const source = fs.readFileSync(SHIM_SOURCE);
  const hash = createHash('sha256').update(source).digest('hex').slice(0, 16);
  const exe = path.join(os.tmpdir(), `pxl-contract-shim-${hash}.exe`);
  if (fs.existsSync(exe)) return exe;
  const scratch = `${exe}.${process.pid}.tmp.exe`;
  execFileSync(CSC, ['/nologo', '/target:exe', `/out:${scratch}`, SHIM_SOURCE], {
    windowsHide: true,
  });
  try {
    fs.renameSync(scratch, exe);
  } catch {
    fs.rmSync(scratch, { force: true }); // another worker compiled it first
  }
  return exe;
}

function installEntry(bin: string, name: string): void {
  if (!fs.existsSync(path.join(FAKES_BIN, `${name}.cjs`))) throw new Error(`no fake named ${name}`);
  if (process.platform === 'win32') {
    fs.copyFileSync(windowsShim(), path.join(bin, `${name}.exe`));
    return;
  }
  const entry = path.join(bin, name);
  const script = `#!/bin/sh\nexec "$CONTRACT_FAKES_NODE" "$CONTRACT_FAKES_DIR/${name}.cjs" "$@"\n`;
  fs.writeFileSync(entry, script, { mode: 0o755 });
}

/** Installs the named fakes under root (bin/ and state/). */
export function installFakes(root: string, names: readonly string[]): Fakes {
  const bin = path.join(root, 'bin');
  const state = path.join(root, 'state');
  fs.mkdirSync(bin, { recursive: true });
  fs.mkdirSync(state, { recursive: true });
  for (const name of names) installEntry(bin, name);
  const log = path.join(state, 'calls.jsonl');
  return {
    bin,
    state,
    calls: (name) =>
      (fs.existsSync(log) ? fs.readFileSync(log, 'utf-8') : '')
        .split('\n')
        .filter((line) => line.trim() !== '')
        .map((line) => JSON.parse(line) as { name: string; args: string[] })
        .filter((call) => name === undefined || call.name === name)
        .map(({ args }) => ({ args })),
    configure: (name, config) =>
      fs.writeFileSync(path.join(state, `${name}.json`), JSON.stringify(config)),
  };
}

/**
 * Programs the Rust services run by absolute system path instead of PATH, and the variable that
 * points each at another file (`pa-services` `Settings::from_env`).
 */
const SYSTEM_PROGRAM_ENV: Readonly<Record<string, string>> = {
  reg: 'PIXEL_AGENTS_REG_EXE',
  powershell: 'PIXEL_AGENTS_POWERSHELL_EXE',
};

/** A copy of env with the fakes first on PATH (whatever the key's case) and their own variables. */
export function fakeEnv(env: NodeJS.ProcessEnv, fakes: Fakes): NodeJS.ProcessEnv {
  const key = Object.keys(env).find((k) => k.toUpperCase() === 'PATH') ?? 'PATH';
  const overrides: Record<string, string> = {};
  for (const [name, variable] of Object.entries(SYSTEM_PROGRAM_ENV)) {
    const entry = path.join(fakes.bin, process.platform === 'win32' ? `${name}.exe` : name);
    if (fs.existsSync(entry)) overrides[variable] = entry;
  }
  return {
    ...env,
    [key]: [fakes.bin, env[key]].filter(Boolean).join(path.delimiter),
    CONTRACT_FAKES_DIR: FAKES_BIN,
    CONTRACT_FAKES_NODE: process.execPath,
    CONTRACT_FAKES_STATE: fakes.state,
    ...overrides,
  };
}
