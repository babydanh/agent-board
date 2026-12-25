import { readFileSync } from 'node:fs';

import { afterEach, describe, expect, it, vi } from 'vitest';

import { spokenGroups } from '../src/company/canvas/canvasModel.js';
import { stageOf } from '../src/company/canvas/effects.js';
import { tell } from '../src/company/canvas/news.js';
import { viewFor } from '../src/company/canvas/tree/treeGeometry.js';

const src = (path: string) =>
  readFileSync(new URL(`../src/company/${path}`, import.meta.url), 'utf8');

afterEach(() => vi.unstubAllGlobals());

describe('what flies over the canvas', () => {
  it('is put in the world the camera moves, where the cards are measured', () => {
    const world = {} as Element;
    const root = { querySelector: (s: string) => (s === '.world' ? world : null) } as Element;
    expect(stageOf(root)).toBe(world);
  });
});

describe('the rail menu', () => {
  it('does not share a class with the "+N" button of a group', () => {
    expect(src('canvas/CanvasRail.tsx')).not.toMatch(/cv-more/);
  });
});

describe('the git tree view', () => {
  const moved = { key: '/repo', view: { x: 1, y: 2, z: 3 } };
  const fitted = { x: 0, y: 0, z: 1 };

  it('stays where the user left it while the same repository is read again', () => {
    expect(viewFor(moved, '/repo', fitted)).toBe(moved.view);
  });

  it('fits another repository', () => {
    expect(viewFor(moved, '/other', fitted)).toBe(fitted);
  });
});

describe('a notice the browser refuses to make', () => {
  it('does not take the page down', () => {
    vi.stubGlobal(
      'Notification',
      class {
        constructor() {
          throw new TypeError('Illegal constructor');
        }
      },
    );
    expect(() => tell('Cáo: xong')).not.toThrow();
  });
});

describe('the box under the canvas', () => {
  const groups = [{ id: 'a' }, { id: 'b' }];

  it('speaks to the project whose name was pressed', () => {
    expect(spokenGroups(groups, 'b')).toEqual([{ id: 'b' }]);
  });

  it('speaks to any drawn one when none or a hidden one was pressed', () => {
    expect(spokenGroups(groups, '')).toBe(groups);
    expect(spokenGroups(groups, 'gone')).toBe(groups);
  });
});
