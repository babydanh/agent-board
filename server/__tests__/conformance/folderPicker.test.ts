/**
 * Conformance suite of the folder picker (design §5.5.6, §5.8.9; task 2.8a): one set of cases
 * run against every implementation of the picker the client commands call. Each implementation
 * runs its real dialog launcher against a fake `pwsh`/`powershell.exe` on a PATH that holds
 * nothing else, so no real dialog can ever open. Windows runs the dialog; every other platform
 * refuses with folder_pick_unsupported and runs nothing.
 */
import { type ChildProcess, execFile, spawn, spawnSync } from 'node:child_process';
import { randomBytes, randomUUID } from 'node:crypto';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';

import { fakeEnv, type Fakes, installFakes } from '../../../contract/src/fakes.js';
import {
  type FolderPicker,
  handleCompanyCommand,
  useFolderPicker,
} from '../../src/company/clientCommands.js';
import { CompanyError } from '../../src/company/companyError.js';
import {
  NODE_FOLDER_FS,
  type PickerRun,
  pickFolder,
  runPickerProcess,
} from '../../src/company/folderPicker.js';
import { RustRpcClient } from '../../src/rust/rpcClient.js';
import { FOLDER_PICKER_SERVICE, rustFolderPicker } from '../../src/rust/services.js';

// Passes through to the real picker; the swap test checks it is never reached.
vi.mock('../../src/company/folderPicker.js', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../src/company/folderPicker.js')>();
  return { ...actual, pickFolder: vi.fn(actual.pickFolder) };
});

const RUST_DIR = fileURLToPath(new URL('../../../rust', import.meta.url));
const BUILD_TIMEOUT_MS = 600_000;
const READY_TIMEOUT_MS = 15_000;
/** PA_SERVICES_SERVE_BIN may name a prebuilt \`pa-services\` serve example. */
const hasRust =
  Boolean(process.env.PA_SERVICES_SERVE_BIN) || spawnSync('cargo', ['--version']).status === 0;

/** The fake dialog's next answer; `holdUntil` keeps it open until that file exists. */
interface DialogAnswer {
  stdout?: string;
  stderr?: string;
  exitCode?: number;
  holdUntil?: string;
}

interface DialogCall {
  name: string;
  args: string[];
  title: string | null;
}

/**
 * The fake dialog program (pwsh.cjs and powershell.cjs): logs its argv and the title variable,
 * then answers as dialog.json says. The contract harness's shim exe runs it by its own name.
 */
const FAKE_DIALOG = `'use strict';
const fs = require('node:fs');
const path = require('node:path');
const state = process.env.CONTRACT_FAKES_STATE;
const name = path.basename(__filename, '.cjs');
const call = { name, args: process.argv.slice(2), title: process.env.PIXEL_AGENTS_PICK_TITLE ?? null };
fs.appendFileSync(path.join(state, 'calls.jsonl'), JSON.stringify(call) + '\\n');
let config = {};
try {
  config = JSON.parse(fs.readFileSync(path.join(state, 'dialog.json'), 'utf8'));
} catch {}
const finish = () => {
  process.stdout.write(config.stdout ?? '');
  process.stderr.write(config.stderr ?? '');
  process.exitCode = config.exitCode ?? 0;
};
if (!config.holdUntil) finish();
else {
  const timer = setInterval(() => {
    if (!fs.existsSync(config.holdUntil)) return;
    clearInterval(timer);
    finish();
  }, 20);
}
`;

const MESSAGES = {
  folder_path_invalid: 'Đường dẫn không hợp lệ.',
  folder_not_found: 'Thư mục không tồn tại.',
  folder_pick_unsupported:
    'Hộp chọn thư mục chỉ có khi board chạy trên Windows. Hãy dán đường dẫn thư mục.',
  folder_pick_busy: 'Hộp chọn thư mục đang mở. Chọn xong hoặc đóng nó trước.',
  folder_pick_failed: 'Không mở được hộp chọn thư mục của Windows.',
} as const;

/** The fake programs, their scripts and the environment that makes them the only ones found. */
interface DialogFakes {
  root: string;
  fakes: Fakes;
  /** Variables to lay over the environment of whatever launches the dialog. */
  env: Record<string, string>;
  answer(answer: DialogAnswer): void;
  calls(): DialogCall[];
  /** Hides one fake program (e.g. 'pwsh') until the returned function puts it back. */
  hide(name: string): () => void;
}

function pathKey(env: NodeJS.ProcessEnv): string {
  return Object.keys(env).find((key) => key.toUpperCase() === 'PATH') ?? 'PATH';
}

function installDialogFakes(): DialogFakes {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'pa-conformance-picker-'));
  const fakes = installFakes(root, ['pwsh', 'powershell']);
  const scripts = path.join(root, 'scripts');
  fs.mkdirSync(scripts);
  for (const name of ['pwsh', 'powershell'])
    fs.writeFileSync(path.join(scripts, `${name}.cjs`), FAKE_DIALOG);
  const base = fakeEnv({}, fakes);
  const env: Record<string, string> = {
    // Only the fakes are on PATH: a missing fake can never fall through to a real dialog.
    [pathKey(process.env)]: fakes.bin,
    CONTRACT_FAKES_DIR: scripts,
    CONTRACT_FAKES_NODE: base.CONTRACT_FAKES_NODE as string,
    CONTRACT_FAKES_STATE: fakes.state,
  };
  const log = path.join(fakes.state, 'calls.jsonl');
  const entry = (name: string) =>
    path.join(fakes.bin, process.platform === 'win32' ? `${name}.exe` : name);
  return {
    root,
    fakes,
    env,
    answer: (answer) =>
      fs.writeFileSync(path.join(fakes.state, 'dialog.json'), JSON.stringify(answer)),
    calls: () =>
      (fs.existsSync(log) ? fs.readFileSync(log, 'utf-8') : '')
        .split('\n')
        .filter((line) => line.trim() !== '')
        .map((line) => JSON.parse(line) as DialogCall),
    hide: (name) => {
      fs.renameSync(entry(name), `${entry(name)}.off`);
      return () => fs.renameSync(`${entry(name)}.off`, entry(name));
    },
  };
}

/** One implementation under test, launching its dialog with `dialog.env` laid over its own. */
interface Implementation {
  name: string;
  start(dialog: DialogFakes): Promise<FolderPicker>;
  stop(): Promise<void>;
}

const nodeImplementation: Implementation = {
  name: 'Node (company/folderPicker.ts)',
  start: async (dialog) => {
    const run: PickerRun = (program, args, env) =>
      runPickerProcess(program, args, { ...env, ...dialog.env });
    return { pickFolder: () => pickFolder(run, NODE_FOLDER_FS) };
  },
  stop: async () => {},
};

/** The argv, title and program the Node picker hands its launcher: what every implementation must run. */
async function nodeDialogLaunch(): Promise<{ program: string; args: string[]; title: string }> {
  let seen: { program: string; args: string[]; title: string } | undefined;
  const run: PickerRun = async (program, args, env) => {
    seen ??= { program, args: [...args], title: env.PIXEL_AGENTS_PICK_TITLE };
    return { kind: 'ran', ok: true, stdout: '', stderr: '' };
  };
  await pickFolder(run, {
    platform: 'win32',
    realpath: async (target) => target,
    stat: async () => ({ isDirectory: () => true }),
  });
  if (!seen) throw new Error('the Node picker ran no dialog');
  return seen;
}

async function waitFor(check: () => boolean, timeoutMs = 10_000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (!check()) {
    if (Date.now() > deadline) throw new Error(`condition not met within ${timeoutMs} ms`);
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
}

function refusal(code: keyof typeof MESSAGES) {
  return { name: 'CompanyError', code, message: MESSAGES[code] };
}

function folderPickerConformance(implementation: Implementation): void {
  describe(`folder picker conformance: ${implementation.name}`, () => {
    let dialog: DialogFakes;
    let picker: FolderPicker;
    let workspace: string;

    beforeAll(async () => {
      dialog = installDialogFakes();
      workspace = fs.mkdtempSync(path.join(os.tmpdir(), 'pa-conformance-ws-'));
      fs.mkdirSync(path.join(workspace, 'picked'));
      picker = await implementation.start(dialog);
    }, 600_000);

    afterAll(async () => {
      await implementation.stop();
      fs.rmSync(dialog.root, { recursive: true, force: true });
      fs.rmSync(workspace, { recursive: true, force: true });
    });

    const pick = async (answer: DialogAnswer) => {
      dialog.answer(answer);
      return picker.pickFolder();
    };

    describe.runIf(process.platform === 'win32')('on Windows', () => {
      it('TC-CONF-PICK-01 returns the canonical path of the folder chosen', async () => {
        const chosen = path.join(workspace, 'picked');
        await expect(pick({ stdout: `${chosen}\r\n` })).resolves.toBe(
          await fs.promises.realpath(chosen),
        );
      });

      it('TC-CONF-PICK-02 returns null when the dialog is cancelled', async () => {
        await expect(pick({ stdout: '' })).resolves.toBeNull();
      });

      it('TC-CONF-PICK-03 refuses a relative path with folder_path_invalid', async () => {
        const error = await pick({ stdout: 'relative\\folder' }).catch((e: unknown) => e);
        expect(error).toBeInstanceOf(CompanyError);
        expect(error).toMatchObject(refusal('folder_path_invalid'));
      });

      it('TC-CONF-PICK-04 refuses a folder that does not exist with folder_not_found', async () => {
        const error = await pick({ stdout: path.join(workspace, 'missing') }).catch(
          (e: unknown) => e,
        );
        expect(error).toBeInstanceOf(CompanyError);
        expect(error).toMatchObject(refusal('folder_not_found'));
      });

      it('TC-CONF-PICK-05 refuses with folder_pick_failed when the dialog program fails', async () => {
        const error = await pick({ exitCode: 1, stderr: 'dialog failed' }).catch((e: unknown) => e);
        expect(error).toBeInstanceOf(CompanyError);
        expect(error).toMatchObject(refusal('folder_pick_failed'));
      });

      it('TC-CONF-PICK-06 runs the Node picker argv and title, pwsh first', async () => {
        const before = dialog.calls().length;
        await pick({ stdout: '' });
        const expected = await nodeDialogLaunch();
        const [call] = dialog.calls().slice(before);
        expect(call).toEqual({
          name: expected.program,
          args: expected.args,
          title: expected.title,
        });
      });

      it('TC-CONF-PICK-07 falls back to powershell.exe when pwsh is missing', async () => {
        const restore = dialog.hide('pwsh');
        try {
          const before = dialog.calls().length;
          await expect(pick({ stdout: '' })).resolves.toBeNull();
          expect(
            dialog
              .calls()
              .slice(before)
              .map((call) => call.name),
          ).toEqual(['powershell']);
        } finally {
          restore();
        }
      });

      it('TC-CONF-PICK-08 refuses with folder_pick_failed when neither program exists', async () => {
        const restorePwsh = dialog.hide('pwsh');
        const restorePowershell = dialog.hide('powershell');
        try {
          const error = await pick({ stdout: '' }).catch((e: unknown) => e);
          expect(error).toBeInstanceOf(CompanyError);
          expect(error).toMatchObject(refusal('folder_pick_failed'));
        } finally {
          restorePowershell();
          restorePwsh();
        }
      });

      it('TC-CONF-PICK-09 refuses a second pick with folder_pick_busy while a dialog is open', async () => {
        const release = path.join(dialog.fakes.state, 'release');
        const before = dialog.calls().length;
        const chosen = path.join(workspace, 'picked');
        const first = pick({ stdout: chosen, holdUntil: release });
        await waitFor(() => dialog.calls().length > before);
        const second = await picker.pickFolder().catch((e: unknown) => e);
        fs.writeFileSync(release, '');
        expect(second).toBeInstanceOf(CompanyError);
        expect(second).toMatchObject(refusal('folder_pick_busy'));
        await expect(first).resolves.toBe(await fs.promises.realpath(chosen));
        expect(dialog.calls().length - before).toBe(1);
        // The flag is cleared once the dialog closed.
        await expect(pick({ stdout: '' })).resolves.toBeNull();
      });
    });

    describe.skipIf(process.platform === 'win32')('on other platforms', () => {
      it('TC-CONF-PICK-10 refuses with folder_pick_unsupported and runs nothing', async () => {
        const error = await pick({ stdout: '' }).catch((e: unknown) => e);
        expect(error).toBeInstanceOf(CompanyError);
        expect(error).toMatchObject(refusal('folder_pick_unsupported'));
        expect(dialog.calls()).toEqual([]);
      });
    });
  });
}

/** Builds the pa-services serve example once and returns the executable path. */
function buildServe(): Promise<string> {
  const prebuilt = process.env.PA_SERVICES_SERVE_BIN;
  if (prebuilt) return Promise.resolve(prebuilt);
  return new Promise((resolve, reject) => {
    execFile(
      'cargo',
      ['build', '-p', 'pa-services', '--example', 'serve', '--message-format=json'],
      { cwd: RUST_DIR, maxBuffer: 64 * 1024 * 1024 },
      (error, stdout, stderr) => {
        if (error) return reject(new Error(`cargo build failed: ${stderr}`));
        const artifact = stdout
          .split('\n')
          .filter(Boolean)
          .map(
            (line) =>
              JSON.parse(line) as {
                reason?: string;
                target?: { name?: string };
                executable?: string;
              },
          )
          .find(
            (m) => m.reason === 'compiler-artifact' && m.target?.name === 'serve' && m.executable,
          );
        if (!artifact?.executable)
          return reject(new Error('cargo build did not report the serve executable'));
        resolve(artifact.executable);
      },
    );
  });
}

function freshEndpoint(): string {
  if (process.platform === 'win32') return `\\\\.\\pipe\\pa-conformance-${randomUUID()}`;
  return path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'pa-rpc-')), 'rpc.sock');
}

/** Starts the serve example with only the folder picker listed and the dialog fakes on PATH. */
async function startRust(
  dialog: DialogFakes,
): Promise<{ child: ChildProcess; client: RustRpcClient }> {
  const endpoint = freshEndpoint();
  const secret = randomBytes(32).toString('hex');
  const child = spawn(await buildServe(), [], {
    env: {
      ...process.env,
      ...dialog.env,
      PIXEL_AGENTS_RPC: endpoint,
      PIXEL_AGENTS_RPC_SECRET: secret,
      PIXEL_AGENTS_RUST_SERVICES: FOLDER_PICKER_SERVICE,
    },
    stdio: ['pipe', 'pipe', 'inherit'],
  });
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('serve did not get ready')), READY_TIMEOUT_MS);
    let out = '';
    child.stdout?.on('data', (chunk: Buffer) => {
      out += chunk.toString();
      if (!out.includes('READY ')) return;
      clearTimeout(timer);
      resolve();
    });
    child.once('exit', (code) => reject(new Error(`serve exited early with ${code}`)));
  });
  return { child, client: await RustRpcClient.connect({ endpoint, secret }) };
}

async function stopRust(rust: { child: ChildProcess; client: RustRpcClient } | undefined) {
  if (!rust) return;
  rust.client.close();
  if (rust.child.exitCode !== null) return;
  const exited = new Promise((resolve) => rust.child.once('exit', resolve));
  rust.child.kill();
  await exited;
}

function rustImplementation(): Implementation {
  let rust: { child: ChildProcess; client: RustRpcClient } | undefined;
  return {
    name: 'stub + Rust (pa-services folder_picker)',
    start: async (dialog) => {
      rust = await startRust(dialog);
      return rustFolderPicker(rust.client);
    },
    stop: () => stopRust(rust),
  };
}

folderPickerConformance(nodeImplementation);
if (hasRust) folderPickerConformance(rustImplementation());

describe.runIf(hasRust && process.platform === 'win32')('swap: folder picker listed', () => {
  let dialog: DialogFakes;
  let rust: { child: ChildProcess; client: RustRpcClient } | undefined;
  let workspace: string;

  beforeAll(async () => {
    dialog = installDialogFakes();
    workspace = fs.mkdtempSync(path.join(os.tmpdir(), 'pa-conformance-ws-'));
    fs.mkdirSync(path.join(workspace, 'picked'));
    rust = await startRust(dialog);
  }, BUILD_TIMEOUT_MS);

  afterAll(async () => {
    await stopRust(rust);
    fs.rmSync(dialog.root, { recursive: true, force: true });
    fs.rmSync(workspace, { recursive: true, force: true });
  });

  it('TC-CONF-PICK-11 a pick is answered through Rust and never reaches the Node picker', async () => {
    const previous = useFolderPicker(rustFolderPicker((rust as { client: RustRpcClient }).client));
    try {
      const chosen = path.join(workspace, 'picked');
      dialog.answer({ stdout: chosen });
      // Rejects instead of opening a real dialog if the swap ever regresses.
      vi.mocked(pickFolder)
        .mockClear()
        .mockImplementation(() => Promise.reject(new Error('the Node picker ran')));
      const requestId = randomUUID();
      const replies: unknown[] = [];
      handleCompanyCommand(
        { type: 'companyFolderPick', requestId },
        (reply) => replies.push(reply),
        {
          services: null,
          privileged: true,
          executionAllowed: true,
        },
      );
      await waitFor(() => replies.length > 0);
      expect(replies).toEqual([
        {
          type: 'companyCommandResult',
          requestId,
          ok: true,
          workspacePath: await fs.promises.realpath(chosen),
        },
      ]);
      expect(vi.mocked(pickFolder)).not.toHaveBeenCalled();
      expect(dialog.calls()).toHaveLength(1);
    } finally {
      useFolderPicker(previous);
      const actual = await vi.importActual<typeof import('../../src/company/folderPicker.js')>(
        '../../src/company/folderPicker.js',
      );
      vi.mocked(pickFolder).mockImplementation(actual.pickFolder);
    }
  });
});
