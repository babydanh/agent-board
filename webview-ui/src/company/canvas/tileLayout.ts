/**
 * tileLayout: where the terminals stand on a wide window. The head is at the left; every project is
 * a frame with its conductor at the left, its workers right of it and other sessions of the same
 * folder below it. The frames fill straight rows and columns; one that is dragged changes places
 * with others, so that all stays in order whatever comes and goes. Pure and DOM-free.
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
  /** Past the first column: the wire goes over the tiles before it. */
  over: boolean;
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
const HEAD = { width: WIDTH, height: 340 };
const LEAD = { width: WIDTH, height: 270 };
const WORKER = { width: WIDTH, height: 230 };
/** The height of a folded tile: its bar and the border. */
const BAR = 36;
export const UNTOUCHED: Moved = { dw: 0, dh: 0 };
export const STILL: Shift = { dx: 0, dy: 0, dw: 0, dh: 0 };
export const TILE_LEAST = { width: 280, height: 140 };
const GAP = 24;
/** Between the head and the frames. */
const FAR = 90;
/** Between rows of frames, where the wires from the head run, and between frames of a row. */
const APART = 60;
const ASIDE = 28;
/** Workers of one conductor stand in columns of this many. */
const ROWS = 3;
const FRAME_PAD = 16;
/** Between a conductor and its workers: with it, frames of any width end at the same columns. */
const REACH = 2 * FRAME_PAD + ASIDE;
/** From one column of frames to the next. */
const STEP = WIDTH + REACH;
const FRAME_TOP = 44;
const EDGE = 28;
const STRIP = 68;
const NAME = { width: 360, height: 40 };
/** How far above a frame its wire runs, how far in it comes down, and how round it turns. */
const DOWN = 32;
const CORNER = 10;
/** How wide a window is for its height. */
const SHAPE = 1.9;

type Places = Map<string, Box>;
type Size = Pick<Box, 'width' | 'height'>;
interface Point {
  x: number;
  y: number;
}
/** What is gathered while the tiles are placed. */
interface Placing extends Pick<TileLayout, 'links' | 'kinds' | 'rows'> {
  moved: MovedTiles;
}

/** In the order the user gave them; what came later keeps its own order at the end. */
function ranked<T>(list: readonly T[], keyOf: (one: T) => string, moved: MovedTiles): T[] {
  const rank = (one: T) => moved[keyOf(one)]?.rank ?? Number.MAX_SAFE_INTEGER;
  return [...list].sort((a, b) => rank(a) - rank(b));
}

function sizeOf(item: LayoutItem, depth: number) {
  if (item.size === 'lead') return depth === 0 ? LEAD : WORKER;
  return ['child', 'live', 'ask'].includes(item.size) ? WORKER : SIZES[item.size];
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

/** Puts a tile, below it the other sessions of its folder and right of it all that follows it.
 * Gives the room they take. */
function placeTree(tree: Tree, at: Point, depth: number, places: Places, to: Placing): Size {
  const { key } = tree.item;
  const byRank = (list: readonly Tree[]) => ranked(list, (one) => one.item.key, to.moved);
  const peers = byRank(tree.next.filter((one) => one.item.peer));
  const others = byRank(tree.next.filter((one) => !one.item.peer));
  to.rows.push(...[peers, others].map((list) => list.map((one) => one.item.key)));
  const box = place(key, at, sizeOf(tree.item, depth), to);
  places.set(key, box);
  let [wide, low] = [box.width, box.height + GAP];
  for (const peer of peers) {
    const size = placeTree(peer, { x: at.x, y: at.y + low }, depth, places, to);
    wide = Math.max(wide, size.width);
    low += size.height + GAP;
  }
  const columns = others.every((one) => one.next.length === 0) ? ROWS : Infinity;
  let [x, right, down, tall] = [at.x + wide + REACH, at.x + wide, 0, low - GAP];
  others.forEach((next, i) => {
    if (i > 0 && i % columns === 0) [x, down] = [right + REACH, 0];
    const size = placeTree(next, { x, y: at.y + down }, depth + 1, places, to);
    to.links.push({ from: key, to: next.item.key, over: i >= columns });
    right = Math.max(right, x + size.width);
    down += size.height + GAP;
    tall = Math.max(tall, down - GAP);
  });
  return { width: right - at.x, height: tall };
}

interface Block {
  lead: string;
  places: Places;
  box: Box;
  /** One tile whose height the user left to the row it stands in. */
  fills: boolean;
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
 * one's box goes; a tile alone is as tall as its row. */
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
    return row.map(({ block: { box, fills }, x: left }) => ({
      ...box,
      x: left,
      y: top,
      height: fills ? tall : box.height,
    }));
  });
}

/** The rows that can be shown largest in a window, right of what stands at `left`. */
function fillRows(blocks: readonly Block[], left: number, places: Places): void {
  if (blocks.length === 0) return;
  let wide = 0;
  const tries = blocks.map(({ box }) =>
    rowsOf(blocks, Math.max(box.width, (wide += box.width + ASIDE))),
  );
  const cost = (boxes: Box[]) => {
    const { width, height } = boundsOf(boxes);
    return Math.max((left + width) / SHAPE, height);
  };
  const best = tries.reduce((a, b) => (cost(b) < cost(a) ? b : a));
  blocks.forEach(({ box, places: own, fills }, i) => {
    for (const [key, at] of own)
      places.set(key, {
        ...at,
        x: at.x - box.x + left + best[i].x,
        y: at.y - box.y + best[i].y,
        height: fills ? best[i].height : at.height,
      });
  });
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
  const blocks = ranked(projects, (one) => frameKey(one.item.key), moved).map((tree): Block => {
    const { key } = tree.item;
    const own: Places = new Map();
    const alone = tree.next.length === 0;
    // Alone it is its frame, and as wide as one.
    if (alone) own.set(key, place(key, { x: 0, y: 0 }, { ...LEAD, width: STEP - ASIDE }, to));
    else placeTree(tree, { x: 0, y: 0 }, 0, own, to);
    const fills = alone && !moved[key]?.dh && !moved[key]?.folded;
    return { lead: key, places: own, box: around([...own.values()]), fills };
  });
  to.rows.push(blocks.map((one) => frameKey(one.lead)));
  const loose = [
    ...(head?.next.filter((next) => next.item.size !== 'lead') ?? []),
    ...roots.filter((root) => root.item.size !== 'lead'),
  ];
  const aside: Places = new Map();
  let y = 0;
  for (const tree of loose) y += placeTree(tree, { x: 0, y }, 1, aside, to).height + GAP;
  const headBox = head && place(head.item.key, { x: 0, y: 0 }, HEAD, to);
  const column = Math.max(headBox?.width ?? 0, ...[...aside.values()].map((b) => b.x + b.width));
  fillRows(blocks, column > 0 ? column + FAR : 0, places);
  if (head && headBox) {
    const tall = places.size > 0 ? boundsOf([...places.values()]).height + FRAME_TOP : 0;
    const top = loose.length > 0 ? 0 : Math.max(0, (tall - headBox.height) / 2);
    places.set(head.item.key, { ...headBox, y: top });
    for (const next of head.next)
      links.push({ from: head.item.key, to: next.item.key, over: false });
    for (const [key, box] of aside)
      places.set(key, { ...box, y: box.y + top + headBox.height + EDGE });
  } else for (const [key, box] of aside) places.set(key, box);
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

/** Out of the right side of a tile, along above the target, and down into its top. */
function overTo(from: Box, to: Box, out: number): string {
  const middle = from.y + from.height / 2;
  const [x, y, down] = [from.x + from.width + out, to.y - DOWN / 2, to.x + DOWN];
  return bent([
    { x: from.x + from.width, y: middle },
    { x, y: middle },
    { x, y },
    { x: down, y },
    { x: down, y: to.y },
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
  const edges = layout.links.map(({ from, to, over }) => {
    const [a, b] = [items.get(from)!, items.get(to)!];
    const frame = framed.get(from) === undefined ? frameOf.get(to) : undefined;
    if (frame) return { from, to, path: overTo(a, frame, FAR / 2) };
    return { from, to, path: over ? overTo(a, b, REACH / 3) : wire(a, b) };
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
    const { places, frames } = layoutGroup(group, { ...layout, moved });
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
