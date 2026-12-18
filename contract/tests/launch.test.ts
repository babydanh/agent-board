/**
 * The launcher's own guards, checked without starting a board.
 */
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';

import { afterEach, describe, expect, it } from 'vitest';

import { assertBoardBuilt, DEFAULT_BOARD_CMD } from '../src/launch.js';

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
