import { describe, expect, it } from 'vitest';

import { AT_END, endOf } from '../src/company/canvas/tileEnd.js';

describe('the end of the text in a tile', () => {
  it('TC-END-01 offers the way down only to one who scrolled up', () => {
    expect(endOf(AT_END, 0, 'c1')).toEqual({ up: false, fresh: false, seen: 'c1' });
    // Upside down, so up is below zero; a hair off is still the end.
    expect(endOf(AT_END, -8, 'c1').up).toBe(false);
    expect(endOf(AT_END, -300, 'c1').up).toBe(true);
  });
  it('TC-END-02 says when something new came meanwhile, until one is down again', () => {
    const up = endOf(endOf(AT_END, 0, 'c1'), -300, 'c1');
    expect(up.fresh).toBe(false);
    const news = endOf(up, -300, 'c2');
    expect(news.fresh).toBe(true);
    expect(endOf(news, -200, 'c2').fresh).toBe(true);
    expect(endOf(news, 0, 'c2')).toEqual({ up: false, fresh: false, seen: 'c2' });
  });
  it('is the same object while nothing changes, so nothing is drawn again', () => {
    const up = endOf(endOf(AT_END, 0, 'c1'), -300, 'c1');
    expect(endOf(up, -340, 'c1')).toBe(up);
  });
});
