import { describe, expect, it } from 'vitest';

import type { OrchestraLeftover } from '../../core/src/orchestra.js';
import {
  removeLabel,
  sizeText,
  splitLeftovers,
  stillSpared,
} from '../src/company/canvas/tidyList.js';

const item = (path: string, state: OrchestraLeftover['state'], bytes?: number) => ({
  path,
  title: path,
  project: 'shop',
  state,
  reason: 'r',
  ...(bytes === undefined ? {} : { bytes }),
});

describe('the clean-up list', () => {
  const items = [item('a', 'removable', 3 * 1024 * 1024), item('b', 'kept'), item('c', 'not_ours')];

  it('offers only what may go', () => {
    const { removable, kept } = splitLeftovers(items);
    expect(removable.map((i) => i.path)).toEqual(['a']);
    expect(kept.map((i) => i.path)).toEqual(['b', 'c']);
  });

  it('says how much a press gives back', () => {
    expect(removeLabel([item('a', 'removable', 3 * 1024 * 1024)])).toBe('Dọn 1, trả lại 3 MB');
    expect(removeLabel([item('a', 'removable')])).toBe('Dọn 1');
    expect(removeLabel([])).toBe('Dọn');
  });

  it('shows sizes short', () => {
    expect(sizeText(900)).toBe('1 KB');
    expect(sizeText(5 * 1024 ** 3)).toBe('5 GB');
    expect(sizeText(1536 * 1024)).toBe('1,5 MB');
  });
});

describe('what stays unticked when the list is read again', () => {
  const list = (...paths: string[]) => paths.map((path) => ({ path }));

  it('keeps what the user unticked while it is still listed', () => {
    const before = list('/a', '/b', '/gone');
    const spared = stillSpared(new Set(['/b', '/gone']), before, list('/a', '/b'));
    expect([...spared]).toEqual(['/b']);
  });

  it('leaves unticked what was not on screen before, and ticks everything on the first list', () => {
    expect([...stillSpared(new Set(), list('/a'), list('/a', '/new'))]).toEqual(['/new']);
    expect([...stillSpared(new Set(), undefined, list('/a'))]).toEqual([]);
  });

  it('leaves unticked what was only kept before: it had no box to tick', () => {
    const before = [item('/a', 'removable'), item('/b', 'kept')];
    const spared = stillSpared(new Set(), splitLeftovers(before).removable, list('/a', '/b'));
    expect([...spared]).toEqual(['/b']);
  });
});
