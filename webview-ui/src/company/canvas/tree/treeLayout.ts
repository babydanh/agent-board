/** Where each branch and each of its files stands: one row per branch, so nothing can overlap. */

import type {
  OrchestraGraph,
  OrchestraTreeBranch,
  OrchestraTreeFile,
} from '../../../../../core/src/orchestra.js';

export interface TreeRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface TreeLeaf extends TreeRect {
  file: OrchestraTreeFile;
}

export interface TreeRow {
  branch: OrchestraTreeBranch;
  side: 'left' | 'right';
  label: TreeRect;
  leaves: TreeLeaf[];
  /** Files without room for a leaf. */
  hidden: number;
  /** The wire from what it grew from to its label. */
  wire: string;
}

export interface FileTreeLayout {
  rows: TreeRow[];
  trunkX: number;
  height: number;
}

const ROW = 72;
const LABEL_HEIGHT = 52;
const LABEL_MAX = 230;
const LABEL_SHARE = 0.55;
const LEAF = 24;
const LEAF_ROWS = 2;
const EDGE = 8;
/** How far from the trunk the first leaf stands. */
const GAP = 24;
/** Narrower than this, every branch grows to the right. */
const TWO_SIDED = 700;

/** The base first, then every branch after the one it grew from, with the side it is on. */
function ordered(graph: OrchestraGraph, both: boolean) {
  const names = new Set(graph.branches.map((branch) => branch.name));
  const under = (name: string) =>
    graph.branches.filter((branch) => {
      const parent = branch.parent && names.has(branch.parent) ? branch.parent : graph.base;
      return branch.name !== graph.base && parent === name;
    });
  const out: { branch: OrchestraTreeBranch; side: TreeRow['side'] }[] = [];
  const seen = new Set<string>();
  const add = (branch: OrchestraTreeBranch, side: TreeRow['side']) => {
    if (seen.has(branch.name)) return;
    seen.add(branch.name);
    out.push({ branch, side });
    for (const child of under(branch.name)) add(child, side);
  };
  const base = graph.branches.find((branch) => branch.name === graph.base);
  if (base) {
    seen.add(base.name);
    out.push({ branch: base, side: 'right' });
  }
  under(graph.base).forEach((branch, i) => add(branch, both && i % 2 === 1 ? 'left' : 'right'));
  // Branches that only name each other as parents still show.
  for (const branch of graph.branches) add(branch, 'right');
  return out;
}

export function layoutFileTree(graph: OrchestraGraph, width: number): FileTreeLayout {
  const both = width >= TWO_SIDED;
  const trunkX = both ? width / 2 : EDGE * 2;
  const reach = (both ? width / 2 : width - trunkX) - EDGE;
  const labelWidth = Math.min(LABEL_MAX, Math.floor(reach * LABEL_SHARE));
  const columns = Math.max(0, Math.floor((reach - labelWidth - GAP - EDGE) / LEAF));
  const list = ordered(graph, both);
  const height = list.length * ROW;
  const ends = new Map<string, { x: number; y: number }>();
  const rows = list.map(({ branch, side }, index): TreeRow => {
    const way = side === 'right' ? 1 : -1;
    const top = height - (index + 1) * ROW + (ROW - LABEL_HEIGHT) / 2;
    const middle = top + LABEL_HEIGHT / 2;
    const near = way === 1 ? width - EDGE - labelWidth : EDGE + labelWidth;
    const label = {
      x: way === 1 ? near : EDGE,
      y: top,
      width: labelWidth,
      height: LABEL_HEIGHT,
    };
    const leaves = branch.files.slice(0, columns * LEAF_ROWS).map((file, i) => {
      const along = trunkX + way * (GAP + Math.floor(i / LEAF_ROWS) * LEAF);
      const y = middle - LEAF + (i % LEAF_ROWS) * LEAF;
      return { file, x: way === 1 ? along : along - LEAF, y, width: LEAF, height: LEAF };
    });
    const from = ends.get(branch.parent ?? '') ?? { x: trunkX, y: middle + ROW / 2 };
    const wire = index === 0 ? '' : `M${from.x} ${from.y} Q${trunkX} ${middle} ${near} ${middle}`;
    // A child sprouts from just inside its parent's label.
    if (index > 0) ends.set(branch.name, { x: near, y: middle });
    const hidden = branch.files.length - leaves.length + branch.more;
    return { branch, side, label, leaves, hidden, wire };
  });
  return { rows, trunkX, height };
}
