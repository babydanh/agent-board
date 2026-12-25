import { afterEach, describe, expect, it, vi } from 'vitest';

import { whileSeen } from '../src/company/whileSeen.js';

afterEach(() => vi.unstubAllGlobals());

describe('a repeated question to the engine', () => {
  it('is not asked from a hidden window', () => {
    const work = vi.fn();
    vi.stubGlobal('document', { hidden: true });
    whileSeen(work)();
    expect(work).not.toHaveBeenCalled();
    vi.stubGlobal('document', { hidden: false });
    whileSeen(work)();
    expect(work).toHaveBeenCalledOnce();
  });
});
