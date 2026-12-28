/**
 * tileLayout: where the terminals stand on a wide window, read from top to bottom. The head is on
 * top; below it every project is a frame with its conductor, its workers below that and other
 * sessions of the same folder beside it. The workers stand in as many columns as let everything be
 * seen largest. The frames fill straight rows and columns; one
 * that is dragged changes places with others, so that all stays in order whatever comes and goes.
 * Pure and DOM-free.
 */

import {
  boundsOf,
  type Box,
  type CanvasLayout,
  grow,
  type LayoutGroup,
  type LayoutItem,
  SIZES,
  type Tree,
  waitsFor,
  wire,
} from './canvasLayout.js';

/** What the user changed about a tile, or about the frame of a project. */
export interface Moved {
  /** How much larger than its kind it is. */
  dw: number;
  dh: number;
  /** Only its bar is drawn. */
  folded?: boolean;
  /** Its turn among those beside it; those without one come after. */
  rank?: number;
}
export type MovedTiles = Readonly<Record<string, Moved>>;

/** How far what is held by the pointer is from its place and its size there. */
export interface Shift {
  dx: number;
  dy: number;
  dw: number;
  dh: number;
}

export interface TileFrame {
  /** The conductor whose project it is. */
  lead: string;
  box: Box;
  /** Every tile in it. */
  keys: readonly string[];
}

interface Link {
  from: string;
  to: string;
  /** The target stands beside it, below it, or past others: in a later column or row. */
  how: 'beside' | 'below' | 'past';
}

export interface TileLayout extends CanvasLayout {
  frames: TileFrame[];
  links: Link[];
  /** The size each tile has by its kind alone. */
  kinds: Map<string, Size>;
  /** Tiles that can change places with each other, in their order. */
  rows: string[][];
}

export const frameKey = (lead: string): string => `frame:${lead}`;

const WIDTH = 460;
const HEAD = { width: WIDTH, height: 300 };
const LEAD = { width: WIDTH, height: 270 };
const WORKER = { width: WIDTH, height: 200 };
/** The height of a folded tile: its bar and the border. */
const BAR = 36;
export const UNTOUCHED: Moved = { dw: 0, dh: 0 };
export const STILL: Shift = { dx: 0, dy: 0, dw: 0, dh: 0 };
export const TILE_LEAST = { width: 280, height: 140 };
const GAP = 24;
/** Between rows of frames, and how far above a frame the wire from the head runs. */
const APART = 60;
const LANE = APART / 2;
/** Left of all frames, where the wires to later rows go down. */
const TRUNK = 24;
const ASIDE = 28;
/** How many workers of one conductor may stand one under another; the earlier wins a tie. */
const ROWS = [4, 3, 2, 1];
/** How far a worker stands in from its conductor; the wire comes down in between. */
const INDENT = 36;
const FRAME_PAD = 16;
/** From one column of frames to the next, and from one column of workers to the next. */
const STEP = WIDTH + 2 * FRAME_PAD + ASIDE;
const FRAME_TOP = 44;
const EDGE = 28;
const STRIP = 68;
const NAME = { width: 360, height: 40 };
/** How round a wire turns. */
const CORNER = 10;
/** How wide a window is for its height. */
const SHAPE = 2.1;

type Places = Map<string, Box>;
type Size = Pick<Box, 'width' | 'height'>;
interface Point {
  x: number;
  y: number;
}
/** What is gathered while the tiles are placed. */
interface Placing extends Pick<TileLayout, 'links' | 'kinds' | 'rows'> {
  moved: MovedTiles;
  /** Workers of one conductor stand in columns of this many. */
  column: number;
}

/** In the order the user gave them; what came later keeps its own order at the end. */
function ranked<T>(list: readonly T[], keyOf: (one: T) => string, moved: MovedTiles): T[] {
  const rank = (one: T) => moved[keyOf(one)]?.rank ?? Number.MAX_SAFE_INTEGER;
  return [...list].sort((a, b) => rank(a) - rank(b));
}

function sizeOf(item: LayoutItem, depth: number): Size {
  const lead = item.size === 'lead';
  if (!lead && !['child', 'live', 'ask'].includes(item.size)) return SIZES[item.size];
  const { height } = lead && depth === 0 ? LEAD : WORKER;
  return { width: WIDTH - depth * INDENT, height };
}

/** The size of a tile as the user left it. */
function place(key: string, at: Point, kind: Size, to: Placing): Box {
  to.kinds.set(key, kind);
  const own = to.moved[key];
  return {
    ...at,
    width: Math.max(TILE_LEAST.width, kind.width + (own?.dw ?? 0)),
    height: own?.folded ? BAR : Math.max(TILE_LEAST.height, kind.height + (own?.dh ?? 0)),
  };
}

/** Where the next column starts, right of what is this wide. */
const nextColumn = (wide: number) => Math.ceil((wide + GAP) / STEP) * STEP;

/** Puts a tile, below it all that follows it, and right of that the other sessions of its folder.
 * Gives the room they take. */
function placeTree(tree: Tree, at: Point, depth: number, places: Places, to: Placing): Size {
  const { key } = tree.item;
  const byRank = (list: readonly Tree[]) => ranked(list, (one) => one.item.key, to.moved);
  const peers = byRank(tree.next.filter((one) => one.item.peer));
  const others = byRank(tree.next.filter((one) => !one.item.peer));
  to.rows.push(...[peers, others].map((list) => list.map((one) => one.item.key)));
  const box = place(key, at, sizeOf(tree.item, depth), to);
  places.set(key, box);
  const columns = others.every((one) => one.next.length === 0) ? to.column : Infinity;
  const first = box.height + GAP;
  let [x, wide, down, tall] = [0, box.width, first, first];
  others.forEach((next, i) => {
    if (i > 0 && i % columns === 0) [x, down] = [nextColumn(wide), first];
    const size = placeTree(next, { x: at.x + x + INDENT, y: at.y + down }, depth + 1, places, to);
    to.links.push({ from: key, to: next.item.key, how: i < columns ? 'below' : 'past' });
    wide = Math.max(wide, x + INDENT + size.width);
    down += size.height + GAP;
    tall = Math.max(tall, down);
  });
  for (const peer of peers) {
    x = nextColumn(wide);
    const size = placeTree(peer, { x: at.x + x, y: at.y }, depth, places, to);
    wide = x + size.width;
    tall = Math.max(tall, size.height + GAP);
  }
  return { width: wide, height: tall - GAP };
}

interface Block {
  lead: string;
  places: Places;
  box: Box;
}

/** A project of one tile has no frame but that tile. */
const around = (boxes: readonly Box[]): Box => {
  if (boxes.length === 1) return boxes[0];
  const inner = boundsOf(boxes);
  return {
    x: inner.x - FRAME_PAD,
    y: inner.y - FRAME_TOP,
    width: inner.width + 2 * FRAME_PAD,
    height: inner.height + FRAME_TOP + FRAME_PAD,
  };
};

/** Frames from left to right in even columns, a new row where `wide` is passed. Gives where each
 * one's box goes. */
function rowsOf(blocks: readonly Block[], wide: number): Box[] {
  const rows: { block: Block; x: number }[][] = [];
  let x = Infinity;
  for (const block of blocks) {
    if (x + block.box.width > wide) {
      rows.push([]);
      x = 0;
    }
    rows.at(-1)!.push({ block, x });
    x += Math.ceil((block.box.width + ASIDE) / STEP) * STEP;
  }
  let y = 0;
  return rows.flatMap((row) => {
    const top = y;
    const tall = Math.max(...row.map(({ block }) => block.box.height));
    y += tall + APART;
    return row.map(({ block, x: left }) => ({ ...block.box, x: left, y: top }));
  });
}

/** How far a window has to shrink these, below what ends at `top`. */
const costOf = (boxes: readonly Box[], top: number) => {
  if (boxes.length === 0) return 0;
  const { width, height } = boundsOf(boxes);
  return Math.max(width / SHAPE, top + height);
};

/** The rows that can be shown largest in a window, below what ends at `top`. */
function fillRows(blocks: readonly Block[], top: number): Box[] {
  if (blocks.length === 0) return [];
  let wide = 0;
  const tries = blocks.map(({ box }) =>
    rowsOf(blocks, Math.max(box.width, (wide += box.width + ASIDE))),
  );
  return tries.reduce((a, b) => (costOf(b, top) < costOf(a, top) ? b : a));
}

/** The tiles, as far as `by` from where they were. */
function shifted(from: Places, by: Point, into: Places): void {
  for (const [key, box] of from) into.set(key, { ...box, x: box.x + by.x, y: box.y + by.y });
}

function blockOf(tree: Tree, to: Placing): Block {
  const { key } = tree.item;
  const own: Places = new Map();
  // Alone it is its frame, and as wide as one.
  if (tree.next.length === 0)
    own.set(key, place(key, { x: 0, y: 0 }, { ...LEAD, width: STEP - ASIDE }, to));
  else placeTree(tree, { x: 0, y: 0 }, 0, own, to);
  return { lead: key, places: own, box: around([...own.values()]) };
}

function layoutGroup(group: LayoutGroup, to: Placing) {
  const places: Places = new Map();
  const { links, moved } = to;
  const roots = group.items
    .filter((item) => waitsFor(item, group.items) === undefined)
    .map((item) => grow(item, group.items));
  const leads = roots.filter((root) => root.item.size === 'lead');
  // Only the head directs conductors that direct others; its own work stands under it.
  const head = leads.find((root) => root.next.some((next) => next.item.size === 'lead'));
  const below = head?.next.filter((next) => next.item.size === 'lead') ?? [];
  const projects = [...below, ...leads.filter((root) => root !== head)];
  const sorted = ranked(projects, (one) => frameKey(one.item.key), moved);
  const loose = [
    ...(head?.next.filter((next) => next.item.size !== 'lead') ?? []),
    ...roots.filter((root) => root.item.size !== 'lead'),
  ];
  const headBox = head && place(head.item.key, { x: 0, y: 0 }, HEAD, to);
  // What hangs from the head itself stands right of it, over the projects.
  const aside: Places = new Map();
  let y = 0;
  for (const tree of loose) y += placeTree(tree, { x: 0, y }, 1, aside, to).height + GAP;
  const over = Math.max(headBox?.height ?? 0, y - GAP);
  const top = over > 0 ? over + APART : 0;
  const tries = ROWS.map((column) => {
    const own: Placing = { ...to, column, links: [], rows: [] };
    const made = sorted.map((tree) => blockOf(tree, own));
    return { own, blocks: made, rows: fillRows(made, top) };
  });
  const best = tries.reduce((a, b) => (costOf(b.rows, top) < costOf(a.rows, top) ? b : a));
  const { blocks, rows } = best;
  links.push(...best.own.links);
  to.rows.push(
    ...best.own.rows,
    blocks.map((one) => frameKey(one.lead)),
  );
  const wide = rows.length > 0 ? boundsOf(rows).width : 0;
  const middle = Math.max(0, (wide - (headBox?.width ?? 0)) / 2);
  const left = headBox ? Math.max(0, (headBox.width - wide) / 2) : 0;
  blocks.forEach(({ box, places: own }, i) =>
    shifted(own, { x: left + rows[i].x - box.x, y: top + rows[i].y - box.y }, places),
  );
  if (head && headBox) places.set(head.item.key, { ...headBox, x: middle });
  shifted(aside, { x: headBox ? middle + headBox.width + APART : 0, y: 0 }, places);
  const past = new Set(blocks.filter((_, i) => rows[i].y > 0).map((one) => one.lead));
  for (const { item } of head?.next ?? []) {
    const how = item.size !== 'lead' ? 'beside' : past.has(item.key) ? 'past' : 'below';
    links.push({ from: head!.item.key, to: item.key, how });
  }
  const frames = blocks.map(({ lead, places: own }) => ({ lead, keys: [...own.keys()] }));
  return { places, frames };
}

/** A line through the points with round corners. */
function bent(points: readonly Point[]): string {
  const [first, ...rest] = points;
  const toward = (from: Point, to: Point): Point => {
    const length = Math.hypot(to.x - from.x, to.y - from.y);
    const step = length === 0 ? 0 : Math.min(CORNER, length / 2) / length;
    return { x: from.x + (to.x - from.x) * step, y: from.y + (to.y - from.y) * step };
  };
  const steps = rest.map((point, i) => {
    const next = rest[i + 1];
    if (next === undefined) return `L${point.x} ${point.y}`;
    const [a, b] = [toward(point, points[i]), toward(point, next)];
    return `L${a.x} ${a.y}Q${point.x} ${point.y} ${b.x} ${b.y}`;
  });
  return `M${first.x} ${first.y}${steps.join('')}`;
}

/** Out of the foot of the head and down into the top of a frame; to a later row down beside the
 * frames, whose left side is at `left`. */
function intoFrame(from: Box, to: Box, past: boolean, left: number): string {
  const start = { x: from.x + from.width / 2, y: from.y + from.height };
  // Above its conductor, also when workers stand in more columns.
  const [lane, middle] = [to.y - LANE, to.x + Math.min(to.width, STEP - ASIDE) / 2];
  const first = start.y + LANE;
  return bent([
    start,
    ...(past
      ? [
          { x: start.x, y: first },
          { x: left - TRUNK, y: first },
          { x: left - TRUNK, y: lane },
        ]
      : [{ x: start.x, y: lane }]),
    { x: middle, y: lane },
    { x: middle, y: to.y },
  ]);
}

/** Down from a conductor and into the side of a worker; to a later column first along above it. */
function intoWorker(from: Box, to: Box, past: boolean): string {
  const start = { x: from.x + INDENT / 2, y: from.y + from.height };
  const [side, bar, lane] = [to.x - INDENT / 2, to.y + BAR / 2, start.y + GAP / 2];
  return bent([
    start,
    ...(past
      ? [
          { x: start.x, y: lane },
          { x: side, y: lane },
          { x: side, y: bar },
        ]
      : [{ x: start.x, y: bar }]),
    { x: to.x, y: bar },
  ]);
}

export const SIDES = ['n', 'e', 's', 'w', 'ne', 'se', 'sw', 'nw'] as const;
export type Side = (typeof SIDES)[number];

/** What dragging the sides named by `side` this far does to a box; the ones across stay. */
export function stretch(was: Shift, side: Side, dx: number, dy: number, base: Size): Shift {
  const next = { ...was };
  const [left, up] = [side.includes('w'), side.includes('n')];
  if (left || side.includes('e')) {
    next.dw = Math.max(TILE_LEAST.width - base.width, was.dw + (left ? -dx : dx));
    if (left) next.dx = was.dx + was.dw - next.dw;
  }
  if (up || side.includes('s')) {
    next.dh = Math.max(TILE_LEAST.height - base.height, was.dh + (up ? -dy : dy));
    if (up) next.dy = was.dy + was.dh - next.dh;
  }
  return next;
}

/** What is remembered once a tile was stretched by `shift`: its size, not where its sides were. */
export function stretched(
  { items, kinds }: TileLayout,
  moved: MovedTiles,
  key: string,
  shift: Shift,
): MovedTiles {
  const [box, kind] = [items.get(key), kinds.get(key)];
  if (!box || !kind) return moved;
  const was = moved[key];
  const dw = shift.dw === 0 ? (was?.dw ?? 0) : box.width + shift.dw - kind.width;
  const dh = shift.dh === 0 ? (was?.dh ?? 0) : box.height + shift.dh - kind.height;
  return { ...moved, [key]: { ...was, dw, dh } };
}

/** What is remembered once a tile or a frame was dropped: it takes the place nearest to it, and
 * those from there on move up. */
export function dropped(
  layout: TileLayout,
  moved: MovedTiles,
  key: string,
  shift: Shift,
): MovedTiles {
  const frames = new Map(layout.frames.map((one) => [frameKey(one.lead), one.box]));
  const middle = (of: string): Point => {
    const box = (frames.get(of) ?? layout.items.get(of))!;
    return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
  };
  const row = layout.rows.find((keys) => keys.includes(key));
  if (row === undefined) return moved;
  const from = middle(key);
  const far = (of: string) => {
    const at = middle(of);
    return Math.hypot(at.x - from.x - shift.dx, at.y - from.y - shift.dy);
  };
  const nearest = row.reduce((a, b) => (far(b) < far(a) ? b : a));
  if (nearest === key) return moved;
  const order = row.filter((one) => one !== key);
  order.splice(row.indexOf(nearest), 0, key);
  const ranks = order.map((one, rank) => [one, { ...(moved[one] ?? UNTOUCHED), rank }] as const);
  return { ...moved, ...Object.fromEntries(ranks) };
}

const WIDE_EDGE = 12;

/** The place in the world that fills the window above what covers its foot, and how much larger it is
 * drawn there, so that what is in it has its full size. */
export function wideBox({ x, y, k, size }: Point & { k: number; size: Size }, foot: number) {
  return {
    x: (WIDE_EDGE - x) / k,
    y: (WIDE_EDGE - y) / k,
    width: size.width - 2 * WIDE_EDGE,
    height: size.height - WIDE_EDGE - foot,
    scale: 1 / k,
  };
}

/** The layout with what the pointer holds where it is now; the wires follow. */
export function moveTiles(layout: TileLayout, held: Readonly<Record<string, Shift>>): TileLayout {
  const framed = new Map(layout.frames.flatMap((one) => one.keys.map((key) => [key, one.lead])));
  const items = new Map<string, Box>();
  for (const [key, box] of layout.items) {
    const own = held[key] ?? STILL;
    const frame = held[frameKey(framed.get(key) ?? '')] ?? STILL;
    items.set(key, {
      x: box.x + own.dx + frame.dx,
      y: box.y + own.dy + frame.dy,
      width: box.width + own.dw,
      height: box.height + own.dh,
    });
  }
  const frames = layout.frames.map((one) => ({
    ...one,
    box: around(one.keys.map((key) => items.get(key)!)),
  }));
  const frameOf = new Map(frames.map((one) => [one.lead, one.box]));
  const leftOf = (head: string) =>
    Math.min(
      ...layout.links.flatMap((one) => (one.from === head ? (frameOf.get(one.to)?.x ?? []) : [])),
    );
  const edges = layout.links.map(({ from, to, how }) => {
    const [a, b] = [items.get(from)!, items.get(to)!];
    const frame = framed.has(from) ? undefined : frameOf.get(to);
    if (frame) return { from, to, path: intoFrame(a, frame, how === 'past', leftOf(from)) };
    return { from, to, path: how === 'beside' ? wire(a, b) : intoWorker(a, b, how === 'past') };
  });
  // The name of a group stands on its head, wherever that is.
  const projects = new Map(layout.projects);
  for (const { from, to } of layout.links) {
    const head = framed.has(from) || !frameOf.has(to) ? undefined : items.get(from);
    if (head)
      projects.set(layout.groupOf.get(from)!, { ...NAME, x: head.x, y: head.y - NAME.height - 4 });
  }
  return { ...layout, items, frames, edges, projects };
}

/** Every group under the one before, with the sizes and the order the user gave. */
export function layoutTiles(groups: readonly LayoutGroup[], moved: MovedTiles = {}): TileLayout {
  const layout: TileLayout = {
    width: 1,
    height: 1,
    groups: new Map(),
    projects: new Map(),
    items: new Map(),
    groupOf: new Map(),
    edges: [],
    bands: [],
    frames: [],
    links: [],
    kinds: new Map(),
    rows: [],
  };
  let top = 0;
  for (const group of groups) {
    const { places, frames } = layoutGroup(group, { ...layout, moved, column: ROWS[0] });
    const outer = frames.map((one) => around(one.keys.map((key) => places.get(key)!)));
    const inner = boundsOf([{ x: 0, y: 0, ...NAME, height: 0 }, ...places.values(), ...outer]);
    const [dx, dy] = [EDGE - inner.x, top + EDGE + NAME.height - inner.y];
    for (const [key, box] of places) {
      layout.items.set(key, { ...box, x: box.x + dx, y: box.y + dy });
      layout.groupOf.set(key, group.id);
    }
    layout.frames.push(...frames.map((one) => ({ ...one, box: inner })));
    layout.projects.set(group.id, { x: EDGE, y: top + 8, ...NAME });
    const size = {
      width: inner.width + 2 * EDGE,
      height: inner.height + 2 * EDGE + NAME.height + (group.strip ? STRIP : 0),
    };
    layout.groups.set(group.id, { x: 0, y: top, ...size });
    layout.width = Math.max(layout.width, size.width);
    layout.height = top + size.height;
    top += size.height + EDGE;
  }
  return moveTiles(layout, {});
}
