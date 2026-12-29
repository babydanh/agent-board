/**
 * tileLayout: where the terminals stand on a wide window, read from top to bottom: the head, in one
 * row below it a frame for every project, and in each the conductor, its workers and then other
 * sessions of the same folder. A frame dragged along the row takes its turn there, and what the user
 * put elsewhere stays exactly there. Pure and DOM-free.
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
  /** Where the user put it: the head and the frames from the corner of their group, a tile in a
   * frame from its conductor. */
  x?: number;
  y?: number;
  /** A frame in the row: the conductor whose frame it follows, `''` for the first. */
  after?: string;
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
  /** The height at which the row of frames starts. */
  row: number;
}

interface Link {
  from: string;
  to: string;
  /** The target stands beside it, below it, or below in a later column. */
  how: 'beside' | 'below' | 'past';
}

export interface TileLayout extends CanvasLayout {
  frames: TileFrame[];
  links: Link[];
  /** The size each tile has by its kind alone. */
  kinds: Map<string, Size>;
  /** What the place of each tile and frame is told from. */
  origins: Map<string, Point>;
  /** Where the corner of the first group is: it goes out as things are put left of it or above. */
  corner: Point;
}

export const frameKey = (lead: string): string => `frame:${lead}`;

/** Wide enough to read a report in, and a whole row of them is still seen at once. */
const WIDTH = 460;
const HEAD = { width: 600, height: 340 };
const LEAD = { width: WIDTH, height: 520 };
const WORKER = { width: WIDTH, height: 270 };
/** What it was asked, the end of what it said, and the box to write to it. */
const RESTING = { width: WIDTH, height: 168 };
/** The height of a folded tile: its bar and the border. */
const BAR = 36;
export const UNTOUCHED: Moved = { dw: 0, dh: 0 };
export const STILL: Shift = { dx: 0, dy: 0, dw: 0, dh: 0 };
export const TILE_LEAST = { width: 280, height: 140 };
const GAP = 24;
/** Between the head and the frames, and how far above a frame the wire from the head runs. */
const APART = 60;
const LANE = APART / 2;
const ASIDE = 28;
/** Workers of one conductor stand in columns of this many: they spread sideways. */
const ROWS = 2;
/** How far above or below the row a frame dropped there still belongs to it. */
const REACH = LEAD.height / 2;
/** How far a worker stands in from its conductor; the wire comes down in between. */
const INDENT = 36;
const FRAME_PAD = 16;
const FRAME_WIDTH = WIDTH + 2 * FRAME_PAD;
const FRAME_TOP = 44;
const EDGE = 28;
const STRIP = 68;
const NAME = { width: 360, height: 40 };
/** How round a wire turns. */
const CORNER = 10;

type Places = Map<string, Box>;
type Size = Pick<Box, 'width' | 'height'>;
interface Point {
  x: number;
  y: number;
}
/** What is gathered while the tiles are placed. */
interface Placing extends Pick<TileLayout, 'links' | 'kinds'> {
  moved: MovedTiles;
  /** Tiles the user put somewhere, with all that follows them. */
  put: Set<string>;
}

function placeOf(key: string, moved: MovedTiles): Point | undefined {
  const { x, y } = moved[key] ?? {};
  return x === undefined || y === undefined ? undefined : { x, y };
}

const meets = (a: Box, b: Box) =>
  a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;

/** The box where it is, or else right below what already stands there. */
function clearOf(box: Box, standing: readonly Box[]): Box {
  const hit = standing.find((one) => meets(box, one));
  return hit === undefined ? box : clearOf({ ...box, y: hit.y + hit.height + GAP }, standing);
}

/** The box where it is, or else right beside what already stands there, at the same height. */
function besideAll(box: Box, standing: readonly Box[]): Box {
  const hit = standing.find((one) => meets(box, one));
  return hit === undefined ? box : besideAll({ ...box, x: hit.x + hit.width + ASIDE }, standing);
}

function sizeOf(item: LayoutItem, depth: number): Size {
  const lead = item.size === 'lead';
  if (!lead && !['child', 'live', 'ask'].includes(item.size)) return SIZES[item.size];
  const { height } = item.rests ? RESTING : lead && depth === 0 ? LEAD : WORKER;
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

/** Puts a tile, below it all that follows it, and below that the other sessions of its folder.
 * Gives the room they take. */
function placeTree(tree: Tree, given: Point, depth: number, places: Places, to: Placing): Size {
  const { key } = tree.item;
  const own = placeOf(key, to.moved);
  const at = own ?? given;
  if (own) to.put.add(key);
  const follow = (next: Tree, spot: Point, deep: number) => {
    if (to.put.has(key)) to.put.add(next.item.key);
    return placeTree(next, spot, deep, places, to);
  };
  const peers = tree.next.filter((one) => one.item.peer);
  const others = tree.next.filter((one) => !one.item.peer);
  const box = place(key, at, sizeOf(tree.item, depth), to);
  places.set(key, box);
  const rows = others.every((one) => one.next.length === 0) ? ROWS : Infinity;
  const first = box.height + GAP;
  let [x, wide, down, tall] = [0, box.width, first, first];
  others.forEach((next, i) => {
    if (i > 0 && i % rows === 0) [x, down] = [wide + GAP, first];
    const size = follow(next, { x: at.x + x + INDENT, y: at.y + down }, depth + 1);
    to.links.push({ from: key, to: next.item.key, how: i < rows ? 'below' : 'past' });
    wide = Math.max(wide, x + INDENT + size.width);
    down += size.height + GAP;
    tall = Math.max(tall, down);
  });
  for (const peer of peers) {
    const size = follow(peer, { x: at.x, y: at.y + tall }, depth);
    wide = Math.max(wide, size.width);
    tall += size.height + GAP;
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

/** A project, its conductor at the corner. */
function blockOf(tree: Tree, to: Placing): Block {
  const { key } = tree.item;
  const own: Places = new Map();
  // Alone it is its frame, and as wide as one.
  if (tree.next.length === 0)
    own.set(key, place(key, { x: 0, y: 0 }, { ...LEAD, width: FRAME_WIDTH }, to));
  else placeTree(tree, { x: 0, y: 0 }, 0, own, to);
  const standing = [...own].filter(([one]) => !to.put.has(one)).map(([, box]) => box);
  for (const [one, box] of own) {
    if (!to.put.has(one)) continue;
    own.set(one, clearOf(box, standing));
    standing.push(own.get(one)!);
  }
  return { lead: key, places: own, box: around([...own.values()]) };
}

/** The projects from left to right, those the user moved along the row at their new turn. */
function inTurn(blocks: readonly Block[], moved: MovedTiles): Block[] {
  const all = [...blocks];
  for (const block of blocks) {
    const after = moved[frameKey(block.lead)]?.after;
    const known = after === '' || blocks.some((one) => one.lead === after);
    if (after === undefined || after === block.lead || !known) continue;
    all.splice(all.indexOf(block), 1);
    all.splice(all.findIndex((one) => one.lead === after) + 1, 0, block);
  }
  return all;
}

/** The frames in one row that starts at `from`, those the user put somewhere there. */
function rowOf(blocks: readonly Block[], from: Point, standing: Box[], moved: MovedTiles): Box[] {
  let { x } = from;
  // Each keeps its place in the row, so that the others stay when one is taken out.
  const row = blocks.map(({ box }) => {
    const slot = { ...box, x, y: from.y };
    x += box.width + ASIDE;
    return slot;
  });
  const put = blocks.map((one) => placeOf(frameKey(one.lead), moved));
  standing.push(...row.filter((_, i) => put[i] === undefined));
  return row.map((slot, i) => {
    if (put[i] === undefined) return slot;
    const box = besideAll({ ...slot, ...put[i] }, standing);
    standing.push(box);
    return box;
  });
}

function layoutGroup(group: LayoutGroup, to: Placing) {
  const places: Places = new Map();
  const { links, moved } = to;
  const roots = group.items
    .filter((item) => waitsFor(item, group.items) === undefined)
    .map((item) => grow(item, group.items));
  const leads = roots.filter((root) => root.item.size === 'lead');
  // Only the head directs conductors that direct others; its own work stands beside it.
  const head = leads.find((root) => root.next.some((next) => next.item.size === 'lead'));
  const below = head?.next.filter((next) => next.item.size === 'lead') ?? [];
  const given = [...below, ...leads.filter((root) => root !== head)];
  const blocks = inTurn(
    given.map((tree) => blockOf(tree, to)),
    moved,
  );
  const wide = blocks.reduce((sum, { box }) => sum + box.width + ASIDE, -ASIDE);
  const slot = { x: Math.max(0, (wide - HEAD.width) / 2), y: 0 };
  const headAt = head && placeOf(head.item.key, moved);
  const headBox = head && place(head.item.key, headAt ?? slot, HEAD, to);
  const loose = [
    ...(head?.next.filter((next) => next.item.size !== 'lead') ?? []),
    ...roots.filter((root) => root.item.size !== 'lead'),
  ];
  const beside = headBox ? slot.x + headBox.width + APART : 0;
  let y = 0;
  for (const tree of loose) y += placeTree(tree, { x: beside, y }, 1, places, to).height + GAP;
  if (head && headBox) places.set(head.item.key, headBox);
  const over = Math.max(headBox?.height ?? 0, y - GAP);
  const from = {
    x: head ? Math.max(0, (HEAD.width - wide) / 2) : 0,
    y: over > 0 ? over + APART : 0,
  };
  const boxes = rowOf(blocks, from, [...places.values()], moved);
  blocks.forEach(({ box, places: own }, i) => {
    for (const [key, one] of own)
      places.set(key, { ...one, x: one.x + boxes[i].x - box.x, y: one.y + boxes[i].y - box.y });
  });
  for (const { item } of head?.next ?? [])
    links.push({
      from: head!.item.key,
      to: item.key,
      how: item.size === 'lead' ? 'below' : 'beside',
    });
  const frames = blocks.map(({ lead, places: own }) => ({
    lead,
    keys: [...own.keys()],
    row: from.y,
  }));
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

/** From the side of the head to a frame that stands beside or above it. */
function across(from: Box, to: Box): string {
  const right = to.x + to.width / 2 > from.x + from.width / 2;
  const [x, end] = right ? [from.x + from.width, to.x] : [from.x, to.x + to.width];
  const [y, middle] = [from.y + from.height / 2, to.y + to.height / 2];
  const bend = (right ? 1 : -1) * Math.max(LANE, Math.abs(end - x) / 2);
  return `M${x} ${y}C${x + bend} ${y} ${end - bend} ${middle} ${end} ${middle}`;
}

/** Out of the foot of the head and down into the top of a frame, around the frames between. */
function intoFrame(from: Box, to: Box, frames: readonly Box[]): string {
  const start = { x: from.x + from.width / 2, y: from.y + from.height };
  // Above its conductor, also when workers stand in more columns.
  const [lane, middle] = [to.y - LANE, to.x + Math.min(to.width, FRAME_WIDTH) / 2];
  if (lane < start.y) return across(from, to);
  const turn = Math.min(lane, start.y + LANE);
  const column = { x: middle, y: turn, width: 1, height: to.y - turn };
  const between = frames.filter((one) => one !== to && meets(one, column));
  const side = Math.min(to.x, ...between.map((one) => one.x)) - ASIDE / 2;
  return bent([
    start,
    { x: start.x, y: turn },
    ...(between.length > 0
      ? [
          { x: side, y: turn },
          { x: side, y: lane },
          { x: middle, y: lane },
        ]
      : [{ x: middle, y: turn }]),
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

/** The nearest place to a box where nothing stands: beside, above or below what it lies on. */
function nearestClear(box: Box, standing: readonly Box[]): Box {
  const free = (one: Box) => !standing.some((other) => meets(one, other));
  if (free(box)) return box;
  const xs = standing.flatMap((one) => [one.x - box.width - ASIDE, one.x + one.width + ASIDE]);
  const ys = standing.flatMap((one) => [one.y - box.height - APART, one.y + one.height + APART]);
  const spots = [
    ...xs.map((x) => ({ ...box, x })),
    ...ys.map((y) => ({ ...box, y })),
    ...xs.flatMap((x) => ys.map((y) => ({ ...box, x, y }))),
  ];
  const far = (one: Box) => Math.hypot(one.x - box.x, one.y - box.y);
  // Right of and below everything is always one of them.
  return spots.filter(free).reduce((a, b) => (far(b) < far(a) ? b : a));
}

/** What stands around a tile or a frame: the others of its project, or the other projects. */
function neighbours({ items, frames, projects }: TileLayout, key: string): Box[] {
  const home = frames.find((one) => frameKey(one.lead) !== key && one.keys.includes(key));
  if (home) return home.keys.flatMap((one) => (one === key ? [] : [items.get(one)!]));
  const framed = new Set(frames.flatMap((one) => one.keys));
  return [
    ...frames.filter((one) => frameKey(one.lead) !== key).map((one) => one.box),
    ...[...items].filter(([one]) => one !== key && !framed.has(one)).map(([, box]) => box),
    ...(framed.has(key) || !items.has(key) ? projects.values() : []),
  ];
}

/** Which conductor's frame a frame dropped at `to` follows; undefined when that is not in the row. */
function turnOf({ frames }: TileLayout, key: string, to: Box): string | undefined {
  const own = frames.find((one) => frameKey(one.lead) === key);
  if (!own || Math.abs(to.y - own.row) > REACH) return undefined;
  const middle = (one: Box) => one.x + one.width / 2;
  const before = frames.filter(
    ({ lead, box, row }) =>
      lead !== own.lead &&
      row === own.row &&
      Math.abs(box.y - row) <= REACH &&
      middle(box) < middle(to),
  );
  return before.sort((a, b) => a.box.x - b.box.x).at(-1)?.lead ?? '';
}

/** What is remembered once a tile or a frame was dropped: where it is now, or right beside what
 * already stands there. */
export function dropped(
  layout: TileLayout,
  moved: MovedTiles,
  key: string,
  { dx, dy }: Pick<Shift, 'dx' | 'dy'>,
): MovedTiles {
  const box = layout.frames.find((one) => frameKey(one.lead) === key)?.box ?? layout.items.get(key);
  const from = layout.origins.get(key);
  if (!box || !from) return moved;
  const to = { ...box, x: box.x + dx, y: box.y + dy };
  const { dw, dh, folded } = moved[key] ?? UNTOUCHED;
  const kept = { dw, dh, ...(folded && { folded }) };
  const after = turnOf(layout, key, to);
  if (after !== undefined) return { ...moved, [key]: { ...kept, after } };
  const now = nearestClear(to, neighbours(layout, key));
  const at = { x: Math.round(now.x - from.x), y: Math.round(now.y - from.y) };
  return { ...moved, [key]: { ...kept, ...at } };
}

/** What is remembered once a tile was stretched by `shift`. */
export function stretched(
  layout: TileLayout,
  moved: MovedTiles,
  key: string,
  shift: Shift,
): MovedTiles {
  const [box, kind] = [layout.items.get(key), layout.kinds.get(key)];
  if (!box || !kind) return moved;
  const was = moved[key];
  const dw = shift.dw === 0 ? (was?.dw ?? 0) : box.width + shift.dw - kind.width;
  const dh = shift.dh === 0 ? (was?.dh ?? 0) : box.height + shift.dh - kind.height;
  const sized = { ...moved, [key]: { ...was, dw, dh } };
  if (shift.dx === 0 && shift.dy === 0) return sized;
  // Its left side or its top was taken along: the other side stays. Alone it is its frame.
  const frame = layout.frames.find((one) => one.lead === key);
  if (frame && frame.keys.length > 1) return sized;
  return dropped(layout, sized, frame ? frameKey(key) : key, shift);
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
  const boxes = frames.map((one) => one.box);
  const edges = layout.links.map(({ from, to, how }) => {
    const [a, b] = [items.get(from)!, items.get(to)!];
    const frame = framed.has(from) ? undefined : frameOf.get(to);
    if (frame) return { from, to, path: intoFrame(a, frame, boxes) };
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
    origins: new Map(),
    corner: { x: 0, y: 0 },
  };
  let top = 0;
  for (const group of groups) {
    const { places, frames } = layoutGroup(group, { ...layout, moved, put: new Set() });
    const outer = frames.map((one) => around(one.keys.map((key) => places.get(key)!)));
    const inner = boundsOf([{ x: 0, y: 0, ...NAME, height: 0 }, ...places.values(), ...outer]);
    const [dx, dy] = [EDGE - inner.x, top + EDGE + NAME.height - inner.y];
    for (const [key, box] of places) {
      layout.items.set(key, { ...box, x: box.x + dx, y: box.y + dy });
      layout.groupOf.set(key, group.id);
    }
    layout.frames.push(...frames.map((one) => ({ ...one, row: one.row + dy, box: inner })));
    if (layout.groups.size === 0) layout.corner = { x: dx, y: dy };
    for (const key of places.keys()) layout.origins.set(key, { x: dx, y: dy });
    for (const { lead, keys } of frames) {
      for (const key of keys) layout.origins.set(key, layout.items.get(lead)!);
      layout.origins.set(frameKey(lead), { x: dx, y: dy });
    }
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
