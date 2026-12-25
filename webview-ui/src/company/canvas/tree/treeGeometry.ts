/**
 * The shape of the tree: main is the trunk, a branch is a limb, a folder is a twig, a changed file
 * is a leaf. Pure; the units are the drawing's own, y goes up as it gets more negative.
 */

import type {
  OrchestraGraph,
  OrchestraTreeBranch,
  OrchestraTreeFile,
} from '../../../../../core/src/orchestra.js';
import { normalizeCheckoutPath } from '../../ledger/ledgerSelection.js';
import { sessionFaceHue } from '../../projects/projectTreeView.js';

export type LeafKind = 'add' | 'mod' | 'del' | 'open';

/** A cubic curve: start, two handles, end. */
type Curve = [number, number, number, number, number, number, number, number];

export interface Limb {
  branch: OrchestraTreeBranch;
  side: -1 | 1;
  c: Curve;
  width: number;
  hue: number;
  tip: { x: number; y: number };
  house?: { x: number; y: number; lit: boolean };
  /** Who works in its worktree. */
  who?: string;
  /** It goes on from the top of the base as the trunk. */
  cont?: true;
}

export interface Leaf {
  branch: OrchestraTreeBranch;
  file: OrchestraTreeFile;
  kind: LeafKind;
  x: number;
  y: number;
  /** Radians. */
  angle: number;
  size: number;
}

export interface Tree {
  base: string;
  limbs: Limb[];
  leaves: Leaf[];
  twigs: { d: string; hue: number; branch: string }[];
  /** The y of the trunk's top. */
  trunkTop: number;
  /** Where the base ends: below the top when a branch goes on from it. */
  mainY: number;
  halfWidth: number;
  top: number;
  bottom: number;
  merged: number;
  more: number;
}

/** Where the foot's line stands, as the mock-up's: below the roots, above the page's edge. */
const NOTE = { world: 86, under: 14, edge: 46 };

/** The height on the page of the text line saying what was left out. */
export function noteBaseline(view: TreeView, height: number): number {
  const below = (NOTE.world - view.y) * view.z + height / 2 + NOTE.under;
  return Math.min(height - NOTE.edge, below);
}

/** What the foot of the tree says of the branches it has no limb for. */
export function treeNote(tree: Tree): string {
  if (tree.limbs.length + tree.merged + tree.more === 0)
    return `Kho này mới chỉ có nhánh ${tree.base}`;
  return [
    tree.merged > 0 && `${tree.merged} nhánh đã gộp`,
    tree.more > 0 && `${tree.more} nhánh chưa vẽ`,
  ]
    .filter(Boolean)
    .join(', ');
}

export interface Size {
  width: number;
  height: number;
}

export interface TreeView {
  x: number;
  y: number;
  z: number;
}

export const trunkX = (y: number): number => Math.sin(-y / 330) * 13;

const NARROW = 760;
const MIN_ZOOM = 0.12;
const MAX_ZOOM = 1.25;
/** Room kept at the sides and the foot of a fitted tree, on a wide and a narrow window. */
const MARGIN = { wide: { x: 380, y: 80 }, narrow: { x: 20, y: 170 } };
/** Twigs and leaves a limb may carry. */
const TWIGS = 6;
const LEAVES_PER_TWIG = 22;
const CROWN_TWIGS = 9;
/** Room beyond a tip for its name. */
const NAME_ROOM = 130;
const MOST_ROOTS = 16;

const clamp = (value: number, low: number, high: number) => Math.min(high, Math.max(low, value));

/** A number in 0..1 that stays the same for the same words. */
function seed(words: string): number {
  let hash = 7;
  for (const letter of words) hash = (hash * 33 + letter.charCodeAt(0)) >>> 0;
  return hash / 4294967296;
}

export function onCurve(c: Curve, t: number): [number, number] {
  const u = 1 - t;
  const at = (i: number) =>
    u * u * u * c[i]! +
    3 * u * u * t * c[i + 2]! +
    3 * u * t * t * c[i + 4]! +
    t * t * t * c[i + 6]!;
  return [at(0), at(1)];
}

export function heading(c: Curve, t: number): number {
  const a = onCurve(c, Math.max(0, t - 0.02));
  const b = onCurve(c, Math.min(1, t + 0.02));
  return Math.atan2(b[1] - a[1], b[0] - a[0]);
}

/** The files by folder, the biggest first, split until there are enough twigs. */
export function folderGroups(files: readonly OrchestraTreeFile[], most: number) {
  const groups = new Map<string, OrchestraTreeFile[]>();
  const depth = 1 + Math.max(0, ...files.map((file) => file.path.split('/').length - 1));
  for (let level = 1; level <= depth; level += 1) {
    const next = new Map<string, OrchestraTreeFile[]>();
    for (const file of files) {
      const key = file.path.split('/').slice(0, level).slice(0, -1).join('/');
      next.set(key, [...(next.get(key) ?? []), file]);
    }
    if (next.size > most) break;
    groups.clear();
    for (const [key, list] of next) groups.set(key, list);
  }
  if (groups.size === 0 && files.length > 0) groups.set('', [...files]);
  return [...groups.values()].sort((a, b) => b.length - a.length);
}

/** A crown twig without a leaf yet, as long as the mock-up's. */
const CROWN_REACH = 68;

/** The stem carries most of the work: its fullest folders, one twig each. */
function crownGroups(files: readonly OrchestraTreeFile[]): OrchestraTreeFile[][] {
  const folders = new Map<string, OrchestraTreeFile[]>();
  for (const file of files) {
    const folder = file.path.split('/').slice(0, -1).join('/');
    folders.set(folder, [...(folders.get(folder) ?? []), file]);
  }
  return [...folders.values()].sort((a, b) => b.length - a.length).slice(0, CROWN_TWIGS);
}

const kindOf = (file: OrchestraTreeFile): LeafKind => {
  if (file.uncommitted) return 'open';
  if (file.removed === 0) return 'add';
  return file.added === 0 ? 'del' : 'mod';
};

/** Where a twig leaves its limb and which way it goes: turn and turn about along it. */
function sprout(limb: Limb, at: number, of: number): [number, number, number] {
  // The stem's own files are its crown: a fan over its top.
  if (limb.cont) {
    const spread = of === 1 ? 0.5 : at / (of - 1);
    return [limb.tip.x, limb.tip.y + 16, -Math.PI * (0.06 + 0.88 * spread)];
  }
  const t = of === 1 ? 0.8 : 0.3 + (0.62 * at) / (of - 1);
  const [x, y] = onCurve(limb.c, t);
  return [x, y, heading(limb.c, t) + limb.side * (at % 2 ? 0.72 : -0.86)];
}

/** Twigs along a limb, and the leaves along each. */
function foliage(tree: Tree, limb: Limb): void {
  const { files: changed } = limb.branch;
  const groups = limb.cont ? crownGroups(changed) : folderGroups(changed, TWIGS);
  groups.forEach((files, at) => {
    const [x, y, angle] = sprout(limb, at, groups.length);
    const shown = files.slice(0, LEAVES_PER_TWIG);
    const length = limb.cont
      ? CROWN_REACH + Math.sqrt(shown.length) * 24
      : 26 + Math.sqrt(shown.length) * 9.5;
    const bend = (seed(limb.branch.name + String(at)) - 0.5) * 0.5;
    const end = [x + Math.cos(angle) * length, y + Math.sin(angle) * length] as const;
    const mid = [
      x + Math.cos(angle - bend) * length * 0.55,
      y + Math.sin(angle - bend) * length * 0.55,
    ] as const;
    tree.twigs.push({
      d: `M${x} ${y}Q${mid[0]} ${mid[1]} ${end[0]} ${end[1]}`,
      hue: limb.hue,
      branch: limb.branch.name,
    });
    shown.forEach((file, i) => {
      const u = shown.length === 1 ? 1 : 0.22 + (0.78 * i) / (shown.length - 1);
      const q = 1 - u;
      const turn = i === shown.length - 1 ? 0 : (i % 2 ? 1 : -1) * (0.72 + seed(file.path) * 0.35);
      tree.leaves.push({
        branch: limb.branch,
        file,
        kind: kindOf(file),
        x: q * q * x + 2 * q * u * mid[0] + u * u * end[0],
        y: q * q * y + 2 * q * u * mid[1] + u * u * end[1],
        angle: angle + turn,
        size: 5.5 + Math.min(11, Math.log2(1 + file.added + file.removed) * 1.15),
      });
    });
  });
}

/** The room a limb takes up the trunk, by how much changed on it. */
const need = (branch: OrchestraTreeBranch) =>
  74 + Math.min(46, Math.sqrt(Math.min(branch.files.length + branch.more, 120)) * 4.4);

interface Growth {
  tree: Tree;
  /** How high each side is taken, left then right. */
  taken: [number, number];
  children: Map<string, OrchestraTreeBranch[]>;
  who: ReadonlyMap<string, readonly string[]>;
  seen: Set<string>;
}

/** The house of its worktree, lit by who works there, and its leaves. */
function settle(growth: Growth, limb: Limb): void {
  const { worktree } = limb.branch;
  const who = worktree ? (growth.who.get(normalizeCheckoutPath(worktree)) ?? []) : [];
  if (who.length > 0) limb.who = who.join(', ');
  if (worktree) {
    const [x, y] = onCurve(limb.c, 0.84);
    limb.house = { x, y, lit: who.length > 0 };
  }
  foliage(growth.tree, limb);
}

/** One limb and, above it on the same side, all that grew from it. */
function grow(
  growth: Growth,
  branch: OrchestraTreeBranch,
  from: Limb | null,
  side: -1 | 1,
  floor: number,
): void {
  if (growth.seen.has(branch.name)) return;
  growth.seen.add(branch.name);
  const half = side < 0 ? 0 : 1;
  const room = need(branch);
  const slot = Math.max(growth.taken[half] + room * 0.62, floor + 60);
  growth.taken[half] = slot + room * 0.62;
  const kids = growth.children.get(branch.name) ?? [];
  const files = branch.files.length + branch.more;
  const length = 215 + Math.sqrt(Math.min(files + 8 * kids.length, 220)) * 31;
  const lowest = -Math.max(30, slot - 85);
  const [ax, ay] = from ? onCurve(from.c, 0.5) : [trunkX(lowest), lowest];
  const ex = from ? from.c[6] * 0.62 + side * length * 0.55 : side * length;
  const ey = -slot;
  const c: Curve = [
    ax,
    ay,
    ax + (ex - ax) * 0.3,
    ay - (from ? 30 : 8),
    ax + (ex - ax) * 0.62,
    ey + (from ? 16 : 10),
    ex,
    ey,
  ];
  const limb: Limb = {
    branch,
    side,
    c,
    width: clamp(3 + Math.sqrt(files) * 0.45, 3.4, 9),
    hue: sessionFaceHue(branch.name),
    tip: { x: ex, y: ey },
  };
  growth.tree.limbs.push(limb);
  settle(growth, limb);
  for (const kid of kids) grow(growth, kid, limb, side, slot);
}

export function layoutTree(
  graph: OrchestraGraph,
  sessions: Readonly<Record<string, readonly string[]>>,
): Tree {
  const others = graph.branches.filter((branch) => branch.name !== graph.base);
  // A merged branch with nothing of its own left is only counted.
  const live = others.filter((branch) => !branch.merged || branch.files.length > 0);
  const names = new Set(live.map((branch) => branch.name));
  const children = new Map<string, OrchestraTreeBranch[]>();
  const roots: OrchestraTreeBranch[] = [];
  for (const branch of live) {
    const parent = branch.parent;
    if (parent && parent !== branch.name && names.has(parent))
      children.set(parent, [...(children.get(parent) ?? []), branch]);
    else roots.push(branch);
  }
  const tree: Tree = {
    base: graph.base,
    limbs: [],
    leaves: [],
    twigs: [],
    trunkTop: 0,
    mainY: 0,
    halfWidth: 300,
    top: 0,
    bottom: 120,
    merged: others.length - live.length,
    more: graph.more,
  };
  const growth: Growth = {
    tree,
    taken: [40, 70],
    children,
    who: new Map(Object.entries(sessions).map(([path, who]) => [normalizeCheckoutPath(path), who])),
    seen: new Set(),
  };
  const side = () => (growth.taken[0] <= growth.taken[1] ? -1 : 1);
  const cont = stemOf(roots, children);
  for (const root of roots) if (root !== cont) grow(growth, root, null, side(), 0);
  // Branches that only name each other as parents still show.
  const rest = () => {
    for (const branch of live) grow(growth, branch, null, side(), 0);
  };
  if (!cont) rest();
  tree.mainY = -(Math.max(...growth.taken, 160) + 26);
  tree.trunkTop = tree.mainY;
  if (cont) {
    tree.trunkTop = stem(growth, cont, tree.mainY);
    rest();
  }
  // A crown needs more sky than a bare top.
  tree.top = tree.trunkTop - (cont ? 190 : 80);
  tree.halfWidth = Math.max(300, ...tree.limbs.map((limb) => Math.abs(limb.tip.x) + NAME_ROOM));
  return tree;
}

/** With this many branches of its own, built on the base as it is now, a branch is the trunk. */
const STEM_KIDS = 3;

function stemOf(
  roots: readonly OrchestraTreeBranch[],
  children: ReadonlyMap<string, readonly OrchestraTreeBranch[]>,
): OrchestraTreeBranch | undefined {
  const kids = (branch: OrchestraTreeBranch) => children.get(branch.name)?.length ?? 0;
  const fit = roots.filter((branch) => kids(branch) > STEM_KIDS && branch.behind === 0);
  return fit.sort((a, b) => kids(b) - kids(a))[0];
}

/** The branch that goes on as the trunk, its own branches on both sides; returns its top. */
function stem(growth: Growth, branch: OrchestraTreeBranch, mainY: number): number {
  const { tree, taken } = growth;
  growth.seen.add(branch.name);
  const foot: [number, number] = [trunkX(mainY), mainY];
  const limb: Limb = {
    branch,
    side: 1,
    c: [...foot, ...foot, ...foot, ...foot],
    width: 9,
    hue: sessionFaceHue(branch.name),
    tip: { x: foot[0], y: mainY },
    cont: true,
  };
  tree.limbs.push(limb);
  taken.fill(20 - mainY);
  for (const kid of growth.children.get(branch.name) ?? []) {
    const side = taken[0] <= taken[1] ? -1 : 1;
    grow(growth, kid, null, side, 30 - mainY);
  }
  const top = -(Math.max(...taken) + 30);
  limb.tip = { x: trunkX(top), y: top };
  limb.c = [...foot, ...foot, limb.tip.x, top, limb.tip.x, top];
  settle(growth, limb);
  return top;
}

/** The roots that stand for what was merged: the same for the same count. */
export function rootCurves(merged: number): Curve[] {
  return Array.from({ length: Math.min(merged, MOST_ROOTS) }, (_, i) => {
    const reach = 0.35 + 0.65 * seed(`r${i}`);
    const d = (60 + 130 * reach) * (i % 2 ? 1 : -1);
    const s = Math.sign(d);
    return [s * 4, -4, d * 0.3, 14, d * 0.7, 16 + 26 * reach, d, 30 + 44 * reach];
  });
}

/** A zoom changed by a factor, kept where the tree can still be read. */
export const zoomed = (z: number, by: number): number => clamp(z * by, MIN_ZOOM, MAX_ZOOM * 2);

/** Where to look so the whole tree is in sight. */
export function fitTree(tree: Tree, { width, height }: Size): TreeView {
  const narrow = width < NARROW;
  const margin = narrow ? MARGIN.narrow : MARGIN.wide;
  const z = clamp(
    Math.min(
      (height - margin.y) / (tree.bottom - tree.top),
      (width - margin.x) / (2 * tree.halfWidth),
    ),
    MIN_ZOOM,
    MAX_ZOOM,
  );
  return { z, x: 0, y: (tree.top + tree.bottom) / 2 - (narrow ? 30 : 14) / z };
}

/** The room a written name takes beside its tip, in screen pixels. */
const NAME = { letter: 7.5, edge: 44, height: 36 };

/**
 * The names that fit the window without one lying over another: working first, then the biggest.
 * A narrow window has its controls over the tree, so only the working ones are written there.
 */
export function shownNames(tree: Tree, view: TreeView, window: number): Set<string> {
  const order = [...tree.limbs].sort(
    (a, b) =>
      Number(b.who !== undefined) - Number(a.who !== undefined) ||
      b.branch.files.length - a.branch.files.length,
  );
  const taken: { x: number; y: number; width: number }[] = [];
  const shown = new Set<string>();
  for (const { branch, side, tip, who } of order) {
    if (window < NARROW && who === undefined) continue;
    const width = NAME.edge + NAME.letter * Math.max(branch.name.length, 8);
    const x = (tip.x - view.x) * view.z + window / 2 - (side < 0 ? width : 0);
    if (x < 0 || x + width > window) continue;
    const y = tip.y * view.z;
    const over = taken.some(
      (box) => x < box.x + box.width && box.x < x + width && Math.abs(y - box.y) < NAME.height,
    );
    if (over) continue;
    taken.push({ x, y, width });
    shown.add(branch.name);
  }
  return shown;
}

/** Files nearly every branch touches, which say nothing about two branches crossing. */
const COMMON_FILE = /lock|\.json$|tasks\.md$/;

/** The branches that change a file another one, not grown from it or it from them, also changes. */
function crossing(limbs: readonly Limb[]): Set<string> {
  const parents = new Map(limbs.map((limb) => [limb.branch.name, limb.branch.parent]));
  const grewFrom = (name: string, from: string) => {
    const seen = new Set<string>();
    for (let at = parents.get(name); at && !seen.has(at); at = parents.get(at)) {
      if (at === from) return true;
      seen.add(at);
    }
    return false;
  };
  const owners = new Map<string, string[]>();
  for (const { branch } of limbs)
    for (const { path } of branch.files)
      if (!COMMON_FILE.test(path)) owners.set(path, [...(owners.get(path) ?? []), branch.name]);
  const out = new Set<string>();
  for (const names of owners.values())
    for (const a of names)
      for (const b of names) if (a !== b && !grewFrom(a, b) && !grewFrom(b, a)) out.add(a);
  return out;
}

export interface TreeFilter {
  id: 'work' | 'idle' | 'dirty' | 'hit';
  label: string;
  has: (limb: Limb, index: number, limbs: readonly Limb[]) => boolean;
}

const crossed = new WeakMap<readonly Limb[], Set<string>>();

export const TREE_FILTERS: readonly TreeFilter[] = [
  { id: 'work', label: 'Đang làm', has: (limb) => limb.who !== undefined },
  { id: 'idle', label: 'Worktree đang nghỉ', has: (limb) => !!limb.house && !limb.house.lit },
  {
    id: 'dirty',
    label: 'Chưa commit',
    has: (limb) => limb.branch.files.some((file) => file.uncommitted),
  },
  {
    id: 'hit',
    label: 'Trùng file',
    has: (limb, _, limbs) => {
      const found = crossed.get(limbs) ?? crossing(limbs);
      crossed.set(limbs, found);
      return found.has(limb.branch.name);
    },
  },
];

/** The view the user chose holds for its repository, however often that one is laid out again. */
export const viewFor = <V>(moved: { key: string; view: V } | null, key: string, fitted: V): V =>
  moved && moved.key === key ? moved.view : fitted;
