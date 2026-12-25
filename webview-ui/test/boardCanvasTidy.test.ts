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

describe('what the user unticked, when the list is read again', () => {
  it('stays unticked while it is still listed, so a lost line cannot tick it back', () => {
    const listed = [{ path: '/a' }, { path: '/b' }];
    expect([...stillSpared(new Set(['/b', '/gone']), listed)]).toEqual(['/b']);
  });
});
