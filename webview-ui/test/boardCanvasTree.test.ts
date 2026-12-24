import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { OrchestraGraph, OrchestraTreeBranch } from '../../core/src/orchestra.js';
import { TreeDrawing } from '../src/company/canvas/tree/TreeDrawing.js';
import { layoutFileTree, type TreeRect } from '../src/company/canvas/tree/treeLayout.js';
import { treeRepos } from '../src/company/canvas/tree/treeRepos.js';

const branch = (name: string, parent?: string, files = 0): OrchestraTreeBranch => ({
  name,
  ...(parent === undefined ? {} : { parent }),
  detached: false,
  ahead: 1,
  behind: 0,
  merged: false,
  files: Array.from({ length: files }, (_, i) => ({
    path: `src/${name}-${i}.ts`,
    added: 1,
    removed: i % 2,
    uncommitted: i === 0,
  })),
  more: 0,
});

const big: OrchestraGraph = {
  base: 'main',
  branches: [
    branch('main'),
    ...Array.from({ length: 40 }, (_, i) =>
      branch(`feat/${i}`, i % 3 === 2 ? `feat/${i - 1}` : 'main', 60),
    ),
  ],
  more: 0,
};

const overlaps = (a: TreeRect, b: TreeRect) =>
  a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;

describe('the tree of a repository', () => {
  it.each([1440, 768, 375])('lays 40 branches out without overlap at %i wide', (width) => {
    const tree = layoutFileTree(big, width);
    const boxes = tree.rows.flatMap((row) => [row.label, ...row.leaves]);
    expect(tree.rows).toHaveLength(41);
    for (const [i, a] of boxes.entries()) {
      expect(a.x).toBeGreaterThanOrEqual(0);
      expect(a.x + a.width).toBeLessThanOrEqual(width);
      expect(a.y + a.height).toBeLessThanOrEqual(tree.height);
      // One assertion per box: hundreds of thousands of them take seconds.
      expect(boxes.slice(i + 1).find((b) => overlaps(a, b))).toBeUndefined();
    }
  });

  it('puts the base at the foot, a child above what it grew from and on its side', () => {
    const tree = layoutFileTree(big, 1440);
    const at = (name: string) => tree.rows.find((row) => row.branch.name === name)!;
    expect(at('main').label.y).toBeGreaterThan(at('feat/1').label.y);
    expect(at('feat/2').label.y).toBeLessThan(at('feat/1').label.y);
    expect(at('feat/2').side).toBe(at('feat/1').side);
    expect(at('feat/0').side).not.toBe(at('feat/1').side);
    expect(at('feat/1').leaves.length + at('feat/1').hidden).toBe(60);
  });

  it('names the sessions of a worktree and each leaf by its file', () => {
    const graph: OrchestraGraph = {
      base: 'main',
      branches: [branch('main'), { ...branch('feat/x', 'main', 1), worktree: '\\W\\x' }],
      more: 2,
    };
    const html = renderToStaticMarkup(
      createElement(TreeDrawing, {
        graph,
        width: 1440,
        sessions: { '/w/x': ['Claude 1'] },
        // git and the ledger may spell one folder differently.
        onBranch: () => {},
        onFile: () => {},
      }),
    );
    expect(html).toContain('Claude 1');
    expect(html).toContain('aria-label="src/feat/x-0.ts, +1 −0, chưa commit"');
    expect(html).toContain('2 nhánh chưa vẽ');
  });
});

describe('the repositories the tree offers', () => {
  it('has the scanned ones, then the folders nobody scanned, once each', () => {
    const repos = treeRepos(
      [{ path: 'C:/work/a', name: 'a' }],
      ['C:\\work\\a\\', '/work/b', '/work/b/'],
    );
    expect(repos).toEqual([
      { path: 'C:/work/a', name: 'a' },
      { path: '/work/b', name: 'b' },
    ]);
  });
});
