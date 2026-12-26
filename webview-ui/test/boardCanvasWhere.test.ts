import { describe, expect, it } from 'vitest';

import { nothingToTidy } from '../src/company/canvas/tidyList.js';
import { savedOrOn } from '../src/company/canvas/where.js';

const slot = (machine: string, on: boolean) => ({ machine, on, limit: 2 });

describe('where new work may be set to run', () => {
  const slots = [slot('', true), slot('danh3', true), slot('chatbot', false)];

  it('offers only switched-on machines', () => {
    expect(savedOrOn(slots, undefined)).toEqual([{ value: 'danh3', label: 'danh3' }]);
  });

  it('keeps the saved one, said to be off', () => {
    expect(savedOrOn(slots, 'chatbot')).toEqual([
      { value: 'danh3', label: 'danh3' },
      { value: 'chatbot', label: 'chatbot (đang tắt)' },
    ]);
  });
});

describe('when the clean-up window may say there is nothing', () => {
  it('only once both lists have answered and both are empty', () => {
    expect(nothingToTidy([], [])).toBe(true);
    expect(nothingToTidy([], undefined)).toBe(false);
    expect(nothingToTidy(undefined, [])).toBe(false);
    expect(nothingToTidy([], [{ machine: 'danh3', slug: 's', why: 'Đã dừng', kb: 0 }])).toBe(false);
  });
});
