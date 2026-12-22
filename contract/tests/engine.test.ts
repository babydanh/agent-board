/**
 * TC-ENGINE-01: the engine under test really serves the board. A run meant for Rust sets
 * PIXEL_AGENTS_EXPECT_ENGINE=rust, so a missing or misspelt PIXEL_AGENTS_BOARD_CMD (which would
 * leave the whole suite on `node dist/cli.js`) fails here instead of passing on Node.
 */
import { describe, expect, it } from 'vitest';

import { boardEngine, launch } from '../src/launch.js';

describe('TC-ENGINE-01 the engine under test', () => {
  const expected = process.env.PIXEL_AGENTS_EXPECT_ENGINE ?? boardEngine();

  it(`the board is served by ${expected}`, async () => {
    const board = await launch();
    try {
      expect(board.engine).toBe(expected);
    } finally {
      await board.stop();
    }
  });
});
