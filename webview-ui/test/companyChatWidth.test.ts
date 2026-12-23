import { describe, expect, it } from 'vitest';

import { effectiveDrawerWidth } from '../src/company/drawerPrefs.js';

describe('the width of a live chat', () => {
  it('leaves the larger part of the window to the canvas until the reader drags', () => {
    for (const board of [1100, 1388, 1600, 2500])
      expect(effectiveDrawerWidth(null, board)).toBeLessThan(board / 2);
  });

  it('is the width the reader last dragged to', () => {
    expect(effectiveDrawerWidth(420, 1600)).toBe(420);
    expect(effectiveDrawerWidth(900, 1600)).toBe(900);
  });
});
