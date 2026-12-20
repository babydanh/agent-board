/**
 * The launcher's own guards, checked without starting a board.
 */
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';

import { afterEach, describe, expect, it } from 'vitest';

import { assertBoardBuilt, boardEnv, DEFAULT_BOARD_CMD, REPO_ROOT } from '../src/launch.js';

const roots: string[] = [];
function tempRoot(withCli: boolean): string {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'pxl-contract-root-'));
  roots.push(root);
  if (withCli) {
    fs.mkdirSync(path.join(root, 'dist'));
    fs.writeFileSync(path.join(root, 'dist', 'cli.js'), '');
  }
  return root;
}

afterEach(() => {
  for (const root of roots.splice(0)) fs.rmSync(root, { recursive: true, force: true });
});

describe("the board never writes the operator's board.log", () => {
  it('drops an inherited PIXEL_AGENTS_BOARD_LOG and points LOCALAPPDATA at the temp home', () => {
    const home = tempRoot(false);
    const saved = process.env.PIXEL_AGENTS_BOARD_LOG;
    process.env.PIXEL_AGENTS_BOARD_LOG = path.join(os.homedir(), 'board.log');
    try {
      const env = boardEnv(home);
      expect([env.PIXEL_AGENTS_BOARD_LOG, env.LOCALAPPDATA]).toEqual([
        undefined,
        path.join(home, 'AppData', 'Local'),
      ]);
    } finally {
      if (saved === undefined) delete process.env.PIXEL_AGENTS_BOARD_LOG;
      else process.env.PIXEL_AGENTS_BOARD_LOG = saved;
    }
  });
});

describe("the board never scans the operator's repositories", () => {
  it('points PIXEL_AGENTS_GIT_GUARD_ROOTS at an empty folder of the temp home, whatever was inherited', () => {
    const home = tempRoot(false);
    const saved = process.env.PIXEL_AGENTS_GIT_GUARD_ROOTS;
    process.env.PIXEL_AGENTS_GIT_GUARD_ROOTS = REPO_ROOT;
    try {
      const roots = boardEnv(home).PIXEL_AGENTS_GIT_GUARD_ROOTS;
      expect(roots).toBe(path.join(home, 'git-guard-roots'));
      expect(fs.readdirSync(roots!)).toEqual([]);
    } finally {
      if (saved === undefined) delete process.env.PIXEL_AGENTS_GIT_GUARD_ROOTS;
      else process.env.PIXEL_AGENTS_GIT_GUARD_ROOTS = saved;
    }
  });
});

describe('the default board command needs the CLI bundle', () => {
  it('fails with a clear hint when dist/cli.js is missing', () => {
    expect(() => assertBoardBuilt(DEFAULT_BOARD_CMD, tempRoot(false))).toThrow(
      /dist[\\/]cli\.js is missing: run node esbuild\.js first/,
    );
  });

  it('passes when dist/cli.js exists', () => {
    expect(() => assertBoardBuilt(DEFAULT_BOARD_CMD, tempRoot(true))).not.toThrow();
  });

  it('does not check another board command', () => {
    expect(() => assertBoardBuilt('target/debug/pa-cli', tempRoot(false))).not.toThrow();
  });
});
