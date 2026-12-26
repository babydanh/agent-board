import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { OrchestraGraph, OrchestraTreeBranch } from '../../core/src/orchestra.js';
import { TreeCanvas } from '../src/company/canvas/tree/TreeCanvas.js';
import {
  fitTree,
  layoutTree,
  type Limb,
  noteBaseline,
  shownNames,
  TREE_FILTERS,
  treeNote,
  trunkX,
} from '../src/company/canvas/tree/treeGeometry.js';
import { lastWorked, projectFolders, treeRepos } from '../src/company/canvas/tree/treeRepos.js';

const branch = (name: string, parent?: string, files = 0): OrchestraTreeBranch => ({
  name,
  ...(parent === undefined ? {} : { parent }),
  detached: false,
  ahead: 1,
  behind: 0,
  merged: false,
  files: Array.from({ length: files }, (_, i) => ({
    path: `src/${i % 3}/${name}-${i}.ts`,
    added: i % 3 === 2 ? 0 : 1,
    removed: i % 3 === 0 ? 0 : 1,
    uncommitted: i === 0,
  })),
  more: 0,
});

const big: OrchestraGraph = {
  base: 'main',
  branches: [
    branch('main'),
    ...Array.from({ length: 24 }, (_, i) =>
      branch(`feat/${i}`, i % 4 === 3 ? `feat/${i - 1}` : 'main', 30),
    ),
  ],
  more: 0,
};

/** The room one branch's name takes beside its tip, at the drawing's own scale. */
const NAME = { width: 170, height: 38 };
const nameBox = (limb: Limb) => ({
  x: limb.side < 0 ? limb.tip.x - NAME.width : limb.tip.x,
  y: limb.tip.y - NAME.height / 2,
});

describe('the tree of a repository', () => {
  it('has a limb for every branch beside the base, and no two names over each other', () => {
    const tree = layoutTree(big, {});
    expect(tree.limbs).toHaveLength(24);
    const boxes = tree.limbs.map(nameBox);
    for (const [i, a] of boxes.entries())
      for (const b of boxes.slice(i + 1))
        expect(Math.abs(a.x - b.x) >= NAME.width || Math.abs(a.y - b.y) >= NAME.height).toBe(true);
  });

  it('forks from the trunk, and what grew from a branch hangs from it, higher and on its side', () => {
    const tree = layoutTree(big, {});
    const limb = (name: string) => tree.limbs.find((one) => one.branch.name === name)!;
    const [x, y] = limb('feat/2').c;
    expect(x).toBeCloseTo(trunkX(y));
    expect(limb('feat/3').side).toBe(limb('feat/2').side);
    expect(limb('feat/3').tip.y).toBeLessThan(limb('feat/2').tip.y);
    expect(limb('feat/3').c[0]).not.toBeCloseTo(trunkX(limb('feat/3').c[1]));
    expect(new Set(tree.limbs.map((one) => one.side))).toEqual(new Set([-1, 1]));
  });

  it('grows a leaf for each changed file, by what happened to it', () => {
    const tree = layoutTree({ ...big, branches: [branch('main'), branch('a', 'main', 6)] }, {});
    expect(tree.leaves).toHaveLength(6);
    expect(tree.leaves.map((leaf) => leaf.kind).sort()).toEqual(
      ['add', 'del', 'del', 'mod', 'mod', 'open'].sort(),
    );
  });

  it('counts what it does not draw: merged branches and the ones git left out', () => {
    const merged = { ...branch('old', 'main'), merged: true };
    const tree = layoutTree({ base: 'main', branches: [branch('main'), merged], more: 3 }, {});
    expect(tree.limbs).toHaveLength(0);
    expect([tree.merged, tree.more]).toEqual([1, 3]);
  });

  it('says in one line what the foot of the tree leaves out, a bare trunk included', () => {
    const note = (branches: Parameters<typeof layoutTree>[0]['branches'], more = 0) =>
      treeNote(layoutTree({ base: 'main', branches, more }, {}));
    expect(note([branch('main')])).toBe('Kho này mới chỉ có nhánh main');
    const merged = { ...branch('old', 'main'), merged: true };
    expect(note([branch('main'), merged], 3)).toBe('1 nhánh đã gộp, 3 nhánh chưa vẽ');
    expect(note([branch('main'), branch('feat', 'main')])).toBe('');
  });

  it('hangs a house for a worktree, lit while a session works there', () => {
    const graph = {
      base: 'main',
      branches: [
        branch('main'),
        { ...branch('x', 'main', 1), worktree: '\\W\\x' },
        { ...branch('y', 'main', 1), worktree: '/w/y' },
      ],
      more: 0,
    };
    // git and the ledger may spell one folder differently.
    const tree = layoutTree(graph, { '/w/x': ['Claude 1'] });
    const lit = tree.limbs.map((limb) => [limb.branch.name, limb.house?.lit, limb.who]);
    expect(lit).toEqual(
      expect.arrayContaining([
        ['x', true, 'Claude 1'],
        ['y', false, undefined],
      ]),
    );
  });

  it.each([1440, 768, 375])('fits the whole tree into a window %i wide', (width) => {
    const tree = layoutTree(big, {});
    const view = fitTree(tree, { width, height: 800 });
    const left = (-tree.halfWidth - view.x) * view.z + width / 2;
    const top = (tree.top - view.y) * view.z + 400;
    expect(left).toBeGreaterThanOrEqual(0);
    expect(top).toBeGreaterThanOrEqual(0);
  });

  it('leaves out a name that would lie over one already written, the working ones first', () => {
    const tree = layoutTree(big, {});
    const all = shownNames(tree, { x: 0, y: 0, z: 1 }, 4000);
    const far = shownNames(tree, { x: 0, y: 0, z: 0.2 }, 1440);
    expect(all.size).toBe(24);
    expect(far.size).toBeGreaterThan(0);
    expect(far.size).toBeLessThan(24);
    const graph = { ...big, branches: big.branches.map((b) => ({ ...b })) };
    graph.branches[20]!.worktree = '/w/busy';
    const busy = layoutTree(graph, { '/w/busy': ['Claude 1'] });
    expect(shownNames(busy, { x: 0, y: 0, z: 0.2 }, 1440)).toContain('feat/19');
  });

  it('writes no name that would run off the window', () => {
    const tree = layoutTree(big, {});
    expect(shownNames(tree, fitTree(tree, { width: 375, height: 800 }), 375).size).toBe(0);
  });

  it('writes what it left out just under the roots, never off the page', () => {
    // As the mock-up: 14 under the world's 86, and no lower than 46 above the edge.
    expect(noteBaseline({ x: 0, y: -900, z: 0.25 }, 800)).toBeCloseTo((86 + 900) * 0.25 + 414);
    expect(noteBaseline({ x: 0, y: 0, z: 1 }, 200)).toBe(200 - 46);
  });

  it('leaves the room above and below that the mock-up does', () => {
    const tree = layoutTree(big, {});
    const tall = (width: number) =>
      (tree.bottom - tree.top) * fitTree(tree, { width, height: 700 }).z;
    expect(tall(3000)).toBeCloseTo(700 - 80);
    expect(tall(700)).toBeLessThanOrEqual(700 - 170);
  });

  it('writes only the working branches on a narrow page', () => {
    const graph = { ...big, branches: big.branches.map((b) => ({ ...b })) };
    graph.branches[20]!.worktree = '/w/busy';
    const tree = layoutTree(graph, { '/w/busy': ['Claude 1'] });
    expect([...shownNames(tree, { x: 0, y: 0, z: 0.2 }, 716)]).toEqual(['feat/19']);
  });

  it('filters by who works, rests, has uncommitted files or changes what another changes', () => {
    const shared = { path: 'src/same.ts', added: 1, removed: 0, uncommitted: false };
    const lock = { path: 'package-lock.json', added: 1, removed: 0, uncommitted: false };
    const graph: OrchestraGraph = {
      base: 'main',
      branches: [
        branch('main'),
        { ...branch('a', 'main'), files: [shared, lock], worktree: '/w/a' },
        { ...branch('b', 'main'), files: [shared], worktree: '/w/b' },
        { ...branch('c', 'main', 1), parent: 'a' },
        { ...branch('d', 'main'), files: [lock] },
      ],
      more: 0,
    };
    const tree = layoutTree(graph, { '/w/a': ['Claude 1'] });
    const found = Object.fromEntries(
      TREE_FILTERS.map((f) => [
        f.id,
        tree.limbs
          .filter(f.has)
          .map((l) => l.branch.name)
          .sort(),
      ]),
    );
    expect(found).toEqual({ work: ['a'], idle: ['b'], dirty: ['c'], hit: ['a', 'b'] });
  });

  it('names each branch and each leaf as something to press', () => {
    const graph = { ...big, branches: [branch('main'), branch('feat/x', 'main', 1)] };
    const tree = layoutTree(graph, {});
    const html = renderToStaticMarkup(
      createElement(TreeCanvas, {
        tree,
        size: { width: 1440, height: 800 },
        view: fitTree(tree, { width: 1440, height: 800 }),
        dim: () => false,
        onBranch: () => {},
        onFile: () => {},
      }),
    );
    expect(html).toContain('feat/x');
    expect(html).toContain('1 file');
    expect(html).toContain('>main<');
    expect(html).toContain('aria-label="src/0/feat/x-0.ts, +1 −0, chưa commit"');
  });

  it('draws no houses on a tree too far away to tell them apart, as the mock-up does', () => {
    const graph = {
      ...big,
      branches: [branch('main'), { ...branch('x', 'main', 1), worktree: '/w/x' }],
    };
    const tree = layoutTree(graph, {});
    const drawn = (z: number) =>
      renderToStaticMarkup(
        createElement(TreeCanvas, {
          tree,
          size: { width: 375, height: 800 },
          view: { z, x: 0, y: 0 },
          dim: () => false,
          onBranch: () => {},
          onFile: () => {},
        }),
      );
    expect(drawn(0.3)).toContain('class="house"');
    expect(drawn(0.21)).not.toContain('class="house"');
  });
});

describe('the card of a conductor over the tree', () => {
  it('says how long ago its children last worked, and nothing before the first', () => {
    const now = 100 * 3_600_000;
    const at = (hours: number) => now - hours * 3_600_000;
    const jobs = [{ startedAt: at(30), endedAt: at(29) }, { startedAt: at(23) }, {}];
    expect(lastWorked(jobs, now)).toBe(', 23 giờ trước');
    expect(lastWorked([{}], now)).toBe('');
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

describe('the branch most work hangs from', () => {
  const graph = (kids: number, behind = 0): OrchestraGraph => ({
    base: 'main',
    branches: [
      { ...branch('feat/all', undefined, 3), behind },
      ...Array.from({ length: kids }, (_, i) => branch(`part/${i}`, 'feat/all', 3)),
    ],
    more: 0,
  });

  it('goes on from the top of main as the trunk, with its branches on both sides', () => {
    const tree = layoutTree(graph(4), {});
    const [stem, ...kids] = tree.limbs;
    expect(stem).toMatchObject({ cont: true, branch: { name: 'feat/all' } });
    // The crown stands above the stem's top, with the mock-up's room for it.
    expect(tree.top).toBe(tree.trunkTop - 190);
    expect(stem.c[1]).toBe(tree.mainY);
    expect(stem.tip).toEqual({ x: trunkX(tree.trunkTop), y: tree.trunkTop });
    expect(tree.trunkTop).toBeLessThan(tree.mainY);
    expect(new Set(kids.map((kid) => kid.side))).toEqual(new Set([-1, 1]));
    for (const kid of kids) {
      expect(kid.c[1]).toBeLessThan(tree.mainY);
      expect(kid.c[0]).toBeCloseTo(trunkX(kid.c[1]));
    }
  });

  it('wears its own leaves as a crown at its top', () => {
    const tree = layoutTree(graph(4), {});
    const crown = tree.leaves.filter((leaf) => leaf.branch.name === 'feat/all');
    expect(crown).toHaveLength(3);
    for (const leaf of crown) expect(leaf.y).toBeLessThan(tree.trunkTop + 40);
  });

  it('keeps a full crown when its files lie in many folders', () => {
    const many = graph(4);
    many.branches[0]!.files = Array.from({ length: 200 }, (_, i) => ({
      path: `rust/c${i % 20}/f${i}.rs`,
      added: 1,
      removed: 0,
      uncommitted: false,
    }));
    const crown = layoutTree(many, {}).leaves.filter((leaf) => leaf.branch.name === 'feat/all');
    expect(crown.length).toBeGreaterThan(60);
  });

  it('is a limb like the others with three branches, or when main moved past it', () => {
    for (const tree of [layoutTree(graph(3), {}), layoutTree(graph(4, 2), {})]) {
      expect(tree.limbs.some((limb) => limb.cont)).toBe(false);
      expect(tree.trunkTop).toBe(tree.mainY);
    }
  });
});

describe('the crown of the stem', () => {
  it('reaches as far as the mock-up has it, however few its leaves', () => {
    const kids = Array.from({ length: 4 }, (_, i) => branch(`k${i}`, 'stem', 1));
    const tree = layoutTree(
      { base: 'main', branches: [branch('main'), branch('stem', 'main', 1), ...kids], more: 0 },
      {},
    );
    const reach = tree.twigs
      .filter((twig) => twig.branch === 'stem')
      .map((twig) => {
        const [x, y, , , toX, toY] = twig.d.match(/-?[\d.]+/g)!.map(Number);
        return Math.hypot(toX! - x!, toY! - y!);
      });
    expect(reach).toEqual([expect.closeTo(68 + 24, 0)]);
  });
});

describe('the leaves of the stem', () => {
  it('are all there, shared among a few twigs as on any limb', () => {
    const stem = branch('stem', 'main');
    stem.files = Array.from({ length: 30 }, (_, i) => ({
      path: `dir${i}/a.ts`,
      added: 1,
      removed: 0,
      uncommitted: false,
    }));
    const kids = Array.from({ length: 4 }, (_, i) => branch(`k${i}`, 'stem', 1));
    const tree = layoutTree(
      { base: 'main', branches: [branch('main'), stem, ...kids], more: 0 },
      {},
    );
    expect(tree.leaves.filter((leaf) => leaf.branch.name === 'stem')).toHaveLength(30);
  });
});

describe('the folders of projects', () => {
  it('leaves out the empty folder the head conductor runs in', () => {
    const folders = projectFolders([
      { folder: '/work/a', role: 'worker' },
      { folder: '/home/.pixel-agents/orchestra-head', role: 'lead' },
      { folder: '/work/b' },
    ]);
    expect(folders).toEqual(['/work/a', '/work/b']);
  });
});
