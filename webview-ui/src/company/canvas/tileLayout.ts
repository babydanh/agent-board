/**
 * tileLayout: where the terminals stand on a wide window. The head is at the left; every project is
 * a frame with its conductor at the left and its workers right of it, and the frames fill rows. A
 * tile or a frame the user dragged keeps its distance from its own place. Pure and DOM-free.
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

/** How far a tile was dragged and stretched from where the layout puts it. */
export interface Moved {
  dx: number;
  dy: number;
  dw: number;
  dh: number;
  /** Only its bar is drawn. */
  folded?: boolean;
}
export type MovedTiles = Readonly<Record<string, Moved>>;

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
}

export const frameKey = (lead: string): string => `frame:${lead}`;

const WIDTH = 460;
const HEAD = { width: WIDTH, height: 340 };
const LEAD = { width: WIDTH, height: 270 };
const WORKER = { width: WIDTH, height: 230 };
/** The height of a folded tile: its bar and the border. */
const BAR = 36;
export const STILL: Moved = { dx: 0, dy: 0, dw: 0, dh: 0 };
export const TILE_LEAST = { width: 280, height: 140 };
const GAP = 24;
/** Between a conductor and its workers, and between the head and the frames. */
const REACH = 80;
const FAR = 90;
/** Between rows of frames, where the wires from the head run, and between frames of a row. */
const APART = 60;
const ASIDE = 28;
/** Workers of one conductor stand in columns of this many. */
const ROWS = 3;
const FRAME_PAD = 16;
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

function sizeOf(item: LayoutItem, depth: number) {
  if (item.size === 'lead') return depth === 0 ? LEAD : WORKER;
  return ['child', 'live', 'ask'].includes(item.size) ? WORKER : SIZES[item.size];
}

/** Puts a tile and right of it all that follows it. Gives the height they take. */
function placeTree(tree: Tree, at: Point, depth: number, places: Places, links: Link[]): number {
  const size = sizeOf(tree.item, depth);
  places.set(tree.item.key, { ...at, ...size });
  const x = at.x + size.width + REACH;
  const columns = tree.next.every((one) => one.next.length === 0) ? ROWS : Infinity;
  let y = at.y;
  let bottom = at.y + size.height;
  tree.next.forEach((next, i) => {
    const column = Math.floor(i / columns);
    if (i % columns === 0) y = at.y;
    const height = placeTree(next, { x: x + column * (WIDTH + GAP), y }, depth + 1, places, links);
    links.push({ from: tree.item.key, to: next.item.key, over: column > 0 });
    bottom = Math.max(bottom, y + height);
    y += height + GAP;
  });
  return bottom - at.y;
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

/** Frames from left to right, a new row where `wide` is passed. Gives where each one's box goes. */
function rowsOf(blocks: readonly Block[], wide: number): Box[] {
  let [x, y, row] = [0, 0, 0];
  return blocks.map(({ box }) => {
    if (x > 0 && x + box.width > wide) [x, y, row] = [0, y + row + APART, 0];
    const at = { ...box, x, y };
    x += box.width + ASIDE;
    row = Math.max(row, box.height);
    return at;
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
  blocks.forEach(({ box, places: own }, i) => {
    for (const [key, at] of own)
      places.set(key, { ...at, x: at.x - box.x + left + best[i].x, y: at.y - box.y + best[i].y });
  });
}

function layoutGroup(group: LayoutGroup) {
  const places: Places = new Map();
  const links: Link[] = [];
  const roots = group.items
    .filter((item) => waitsFor(item, group.items) === undefined)
    .map((item) => grow(item, group.items));
  const leads = roots.filter((root) => root.item.size === 'lead');
  // Only the head directs conductors that direct others; its own work stands under it.
  const head = leads.find((root) => root.next.some((next) => next.item.size === 'lead'));
  const below = head?.next.filter((next) => next.item.size === 'lead') ?? [];
  const blocks = [...below, ...leads.filter((root) => root !== head)].map((tree): Block => {
    const own: Places = new Map();
    placeTree(tree, { x: 0, y: 0 }, 0, own, links);
    return { lead: tree.item.key, places: own, box: around([...own.values()]) };
  });
  const loose = [
    ...(head?.next.filter((next) => next.item.size !== 'lead') ?? []),
    ...roots.filter((root) => root.item.size !== 'lead'),
  ];
  const aside: Places = new Map();
  let y = 0;
  for (const tree of loose) y += placeTree(tree, { x: 0, y }, 1, aside, links) + GAP;
  const column = Math.max(head ? HEAD.width : 0, ...[...aside.values()].map((b) => b.x + b.width));
  fillRows(blocks, column > 0 ? column + FAR : 0, places);
  if (head) {
    const tall = places.size > 0 ? boundsOf([...places.values()]).height + FRAME_TOP : 0;
    const top = loose.length > 0 ? 0 : Math.max(0, (tall - HEAD.height) / 2);
    places.set(head.item.key, { x: 0, y: top, ...HEAD });
    for (const next of head.next)
      links.push({ from: head.item.key, to: next.item.key, over: false });
    for (const [key, box] of aside)
      places.set(key, { ...box, y: box.y + top + HEAD.height + EDGE });
  } else for (const [key, box] of aside) places.set(key, box);
  const frames = blocks.map(({ lead, places: own }) => ({ lead, keys: [...own.keys()] }));
  return { places, links, frames };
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

/** Out of the right side of the head, up or down beside the frames, and into the side of one at its
 * name. Nothing when that way is not free: another frame stands in it, or there is no room. */
function besideTo(from: Box, to: Box, bar: number, others: readonly Box[]): string | undefined {
  const middle = from.y + from.height / 2;
  const [x, y] = [from.x + from.width + FAR / 2, to.y + bar / 2];
  const inTheWay = (box: Box) =>
    box !== to && box.x < to.x && box.x + box.width > x && box.y < y && box.y + box.height > y;
  if (to.x < x + CORNER || others.some(inTheWay)) return undefined;
  return bent([
    { x: from.x + from.width, y: middle },
    { x, y: middle },
    { x, y },
    { x: to.x, y },
  ]);
}

/** Out of the right side of a tile, along above the target, and down into its top. */
function overTo(from: Box, to: Box, out: number): string {
  const middle = from.y + from.height / 2;
  const [x, y, down] = [from.x + from.width + out, to.y - DOWN / 2, to.x + DOWN / 2];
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

/** A tile whose sides named by `side` were dragged this far; the ones across stay. `base` is its
 * size in the layout. */
export function stretch(was: Moved, side: Side, dx: number, dy: number, base: Size): Moved {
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

/** The layout with what the user dragged where they left it; the wires follow. */
export function moveTiles(layout: TileLayout, moved: MovedTiles): TileLayout {
  const framed = new Map(layout.frames.flatMap((one) => one.keys.map((key) => [key, one.lead])));
  const items = new Map<string, Box>();
  for (const [key, box] of layout.items) {
    const own = moved[key];
    const frame = moved[frameKey(framed.get(key) ?? '')];
    if (own === undefined && frame === undefined) {
      items.set(key, box);
      continue;
    }
    items.set(key, {
      x: box.x + (own?.dx ?? 0) + (frame?.dx ?? 0),
      y: box.y + (own?.dy ?? 0) + (frame?.dy ?? 0),
      width: Math.max(TILE_LEAST.width, box.width + (own?.dw ?? 0)),
      height: own?.folded ? BAR : Math.max(TILE_LEAST.height, box.height + (own?.dh ?? 0)),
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
    if (frame) {
      const boxes = frames.map((one) => one.box);
      return {
        from,
        to,
        path: besideTo(a, frame, frame === b ? BAR : FRAME_TOP, boxes) ?? overTo(a, frame, FAR / 2),
      };
    }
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

/** Every group under the one before; nothing dragged yet. */
export function layoutTiles(groups: readonly LayoutGroup[]): TileLayout {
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
  };
  let top = 0;
  for (const group of groups) {
    const { places, links, frames } = layoutGroup(group);
    const outer = frames.map((one) => around(one.keys.map((key) => places.get(key)!)));
    const inner = boundsOf([{ x: 0, y: 0, ...NAME, height: 0 }, ...places.values(), ...outer]);
    const [dx, dy] = [EDGE - inner.x, top + EDGE + NAME.height - inner.y];
    for (const [key, box] of places) {
      layout.items.set(key, { ...box, x: box.x + dx, y: box.y + dy });
      layout.groupOf.set(key, group.id);
    }
    layout.links.push(...links);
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
