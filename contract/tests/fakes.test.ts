/**
 * The fake external programs the board runs (cua-driver, reg, pwsh, python, ...):
 * found by bare name through the launcher's PATH alone, given the exact argv,
 * and every call recorded for the test to read back.
 */
import { execFile } from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { promisify } from 'node:util';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import { type Fakes, fakeEnv, installFakes, PNG_1X1 } from '../src/fakes.js';

const run = promisify(execFile);

let root: string;
let fakes: Fakes;
beforeAll(() => {
  root = fs.mkdtempSync(path.join(os.tmpdir(), 'pxl-contract-fakes-'));
  fakes = installFakes(root, ['cua-driver', 'reg', 'powershell']);
});
afterAll(() => {
  fs.rmSync(root, { recursive: true, force: true });
});

describe('fake programs on the launcher PATH', () => {
  it('a bare name resolves to the fake, which gets the argv verbatim', async () => {
    const out = path.join(root, 'shot dir', 'capture.png');
    const json = JSON.stringify({ max_image_dimension: 1920, screenshot_out_file: out });
    fs.mkdirSync(path.dirname(out), { recursive: true });
    await run('cua-driver', ['call', 'get_desktop_state', json], {
      env: fakeEnv(process.env, fakes),
      windowsHide: true,
    });
    expect(fs.readFileSync(out)).toEqual(PNG_1X1);
    expect(fakes.calls('cua-driver')).toEqual([{ args: ['call', 'get_desktop_state', json] }]);
  });

  it("points the Rust services' absolute reg.exe at the installed fake", () => {
    const entry = path.join(fakes.bin, process.platform === 'win32' ? 'reg.exe' : 'reg');
    expect(fakeEnv(process.env, fakes).PIXEL_AGENTS_REG_EXE).toBe(entry);
  });

  it("points the Rust reaper's absolute powershell.exe at the installed fake", () => {
    const entry = path.join(
      fakes.bin,
      process.platform === 'win32' ? 'powershell.exe' : 'powershell',
    );
    expect(fakeEnv(process.env, fakes).PIXEL_AGENTS_POWERSHELL_EXE).toBe(entry);
  });

  it('reg reports no value and fails, like reg.exe for a missing value', async () => {
    const result = await run('reg', ['query', 'HKCU\\Environment', '/v', 'GROQ_API_KEY'], {
      env: fakeEnv(process.env, fakes),
      windowsHide: true,
    }).catch((error: { code?: number; stdout?: string }) => error);
    expect(result).toMatchObject({ code: 1, stdout: '' });
    expect(fakes.calls('reg')).toEqual([
      { args: ['query', 'HKCU\\Environment', '/v', 'GROQ_API_KEY'] },
    ]);
  });
});
