import { describe, expect, it } from 'vitest';

import { unscaled } from '../src/company/canvas/scaledPointer.js';

describe('a pointer over a terminal that is drawn smaller', () => {
  it('is told where it would be at full size', () => {
    expect(unscaled({ x: 150, y: 80 }, { left: 100, top: 60 }, 0.5)).toEqual({ x: 200, y: 100 });
  });
  it('stays where it is at full size', () => {
    expect(unscaled({ x: 150, y: 80 }, { left: 100, top: 60 }, 1)).toEqual({ x: 150, y: 80 });
  });
});
