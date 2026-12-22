import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';

import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import { ensureSpawnHelperExecutable } from '../src/company/ptyHost.js';

// Windows has no exec bit to observe.
describe.skipIf(process.platform === 'win32')('node-pty spawn-helper', () => {
  let root: string;
  let helper: string;
  const mode = () => fs.statSync(helper).mode & 0o777;

  beforeEach(() => {
    root = fs.mkdtempSync(path.join(os.tmpdir(), 'pa-spawn-helper-'));
    helper = path.join(root, 'prebuilds', 'darwin-arm64', 'spawn-helper');
    fs.mkdirSync(path.dirname(helper), { recursive: true });
    fs.writeFileSync(helper, '');
    fs.chmodSync(helper, 0o644);
  });
  afterEach(() => fs.rmSync(root, { recursive: true, force: true }));

  it('TC-PTY-HELPER-01 gets its exec bit on macOS, where the package ships it without one', () => {
    ensureSpawnHelperExecutable(root, 'darwin', 'arm64');
    expect(mode()).toBe(0o755);
  });

  it('TC-PTY-HELPER-02 is left alone on other platforms, and a missing one never throws', () => {
    ensureSpawnHelperExecutable(root, 'linux', 'arm64');
    expect(mode()).toBe(0o644);
    expect(() => ensureSpawnHelperExecutable(root, 'darwin', 'x64')).not.toThrow();
  });
});
