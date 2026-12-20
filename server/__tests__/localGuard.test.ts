/**
 * The local git guard's roots (task 3.5b): a board started by a test never scans the operator's
 * repos, whose first scan runs `--fetch --backup` (a push of every unpushed head).
 */
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { localGuardRoots, LocalGuardScanner } from '../src/fleet/localGuard.js';

const ROOTS_ENV = 'PIXEL_AGENTS_GIT_GUARD_ROOTS';
const saved = process.env[ROOTS_ENV];
const scanners: LocalGuardScanner[] = [];

// A scan is followed by `~/.omp/scripts/who.py prune --yes`: the home is a temp one, never the operator's.
beforeEach(() => {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), 'pa-local-guard-home-'));
  vi.stubEnv('HOME', home);
  vi.stubEnv('USERPROFILE', home);
});

afterEach(() => {
  vi.unstubAllEnvs();
  if (saved === undefined) delete process.env[ROOTS_ENV];
  else process.env[ROOTS_ENV] = saved;
  for (const scanner of scanners.splice(0)) scanner.stop();
});

/** A git-guard that records each run (with its argv) and prints a good report. */
function recordingGuard(): { script: string; runs: () => string[] } {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'pa-local-guard-'));
  const log = path.join(dir, 'runs.log');
  const script = path.join(dir, 'git-guard.cjs');
  fs.writeFileSync(
    script,
    [
      "const fs = require('node:fs');",
      `fs.appendFileSync(${JSON.stringify(log)}, JSON.stringify(process.argv.slice(2)) + '\\n');`,
      "process.stdout.write(JSON.stringify({ machine: 'local', repos: [], risks: [] }));",
    ].join('\n'),
  );
  const runs = (): string[] =>
    fs.existsSync(log) ? fs.readFileSync(log, 'utf8').split('\n').filter(Boolean) : [];
  return { script, runs };
}

describe('local git guard roots', () => {
  it('TC-GUARD-ROOTS-01: under a test runner, no roots set means no roots, never the defaults', () => {
    delete process.env[ROOTS_ENV];
    expect(localGuardRoots()).toEqual([]);
  });

  it('TC-GUARD-ROOTS-02: roots set explicitly are still used under a test runner', () => {
    const roots = ['a-root', 'b-root'];
    process.env[ROOTS_ENV] = roots.join(path.delimiter);
    expect(localGuardRoots()).toEqual(roots);
  });

  it('TC-GUARD-ROOTS-03: a scanner without roots runs no scan (the script would scan its cwd)', async () => {
    const control = recordingGuard();
    const withRoot = new LocalGuardScanner(control.script, [os.tmpdir()]);
    scanners.push(withRoot);
    withRoot.start();
    // The script itself works: a scanner with a root runs it at once.
    await vi.waitFor(() => expect(control.runs()).toHaveLength(1), { timeout: 15_000 });
    await vi.waitFor(() => expect(withRoot.snapshot()).not.toBeNull(), { timeout: 15_000 });

    const empty = recordingGuard();
    const without = new LocalGuardScanner(empty.script, []);
    scanners.push(without);
    without.start();
    await new Promise((resolve) => setTimeout(resolve, 2_000));
    expect({ runs: empty.runs(), report: without.snapshot() }).toEqual({ runs: [], report: null });
  });
});
