/**
 * canvasLayout: where everything on the canvas stands. Sizes are fixed per kind, so nothing has to
 * be measured and nothing can overlap. A family is a tree: children hang indented under their
 * parent, each joined to it by a line from face to face. A phone gets one column of projects.
 *
 * Pure and DOM-free.
 */

export interface Box {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface LayoutItem {
  key: string;
  size: keyof typeof HEIGHTS;
  children: LayoutItem[];
  /** The machine it stands under; siblings of one band follow each other. */
  band?: string;
}

/** The ground behind the siblings of one machine, with its name. */
export interface CanvasBand {
  key: string;
  name: string;
  /** The group it lies in. */
  group: string;
  box: Box;
}

export interface LayoutGroup {
  id: string;
  items: LayoutItem[];
  /** It has a strip at the bottom, for the agents at rest and the work not shown. */
  strip: boolean;
}

export interface CanvasEdge {
  from: string;
  to: string;
  path: string;
}

export interface CanvasLayout {
  width: number;
  height: number;
  groups: Map<string, Box>;
  items: Map<string, Box>;
  /** The group each item stands in. */
  groupOf: Map<string, string>;
  edges: CanvasEdge[];
  bands: CanvasBand[];
}

const HEIGHTS = { lead: 88, face: 76, sub: 56, child: 108, work: 48 } as const;

/** Below this width the canvas is one column. */
export const NARROW_STAGE = 640;
export const GROUP_HEAD = 48;
export const GROUP_PAD = 16;
export const REST_STRIP = 44;
/** Between a parent and its children, which belong together. */
const ROW_GAP = 4;
/** Room for a band's name above its first card. */
export const BAND_HEAD = 22;
const BAND_PAD = 4;
const FAMILY_GAP = 12;
const GROUP_GAP = 32;
/** Puts a child just right of the line that comes down from the middle of its parent's face. */
const INDENT = 46;
const MAX_DEPTH = 2;
/** How far into its card the middle of a face is (canvas.css sets the faces' sizes). */
const FACE_MIDDLE = { lead: 38, face: 31, sub: 19, child: 19, work: 19 } as const;
/** One column of faces. Projects stand on a grid of these, so their edges line up. */
const COLUMN = 268;
const GRID = COLUMN + 2 * GROUP_PAD + GROUP_GAP;
/** How wide a group may grow, in faces side by side. */
const MAX_COLUMNS = 4;
const GROUP_ASPECT = 1.5;

interface Placed {
  key: string;
  /** Where the line to its children starts, from its left side. */
  middle: number;
  box: Box;
  parent?: string;
  band?: string;
}

interface Block<T> {
  value: T;
  width: number;
  height: number;
}

/** A family as an indented list, `width` wide. Returns where it ends. */
function hang(
  item: LayoutItem,
  width: number,
  y: number,
  out: Placed[],
  depth = 0,
  parent?: string,
  band?: string,
): number {
  const x = Math.min(depth, MAX_DEPTH) * INDENT;
  const height = HEIGHTS[item.size];
  out.push({
    key: item.key,
    middle: FACE_MIDDLE[item.size],
    box: { x, y, width: width - x, height },
    ...(parent === undefined ? {} : { parent }),
    ...(band === undefined ? {} : { band }),
  });
  let bottom = y + height;
  let last: string | undefined;
  for (const child of item.children) {
    const opens = child.band !== undefined && child.band !== last;
    const top = bottom + ROW_GAP + (opens ? BAND_HEAD : 0);
    bottom = hang(child, width, top, out, depth + 1, item.key, child.band);
    last = child.band;
  }
  return bottom;
}

/** One box per run of siblings of a band, around their cards and what hangs under them. */
function bandsOf(placed: readonly Placed[], group: string, left: number, top: number) {
  const bands: CanvasBand[] = [];
  let open: { band: CanvasBand; parent?: string } | undefined;
  for (const { key, box, parent, band } of placed) {
    if (band === undefined) {
      // What hangs under a card of the band is part of it.
      if (open && parent !== open.parent) {
        open.band.box.height = top + box.y + box.height + BAND_PAD - open.band.box.y;
      } else open = undefined;
      continue;
    }
    if (open?.band.name !== band || open.parent !== parent) {
      const at = { x: left + box.x - BAND_PAD, y: top + box.y - BAND_HEAD };
      const size = { width: box.width + 2 * BAND_PAD, height: 0 };
      open = { band: { key, name: band, group, box: { ...at, ...size } }, parent };
      bands.push(open.band);
    }
    open.band.box.height = top + box.y + box.height + BAND_PAD - open.band.box.y;
  }
  return bands;
}

/** Puts each block at the highest free place, then the leftmost, inside `maxWidth`. Keeps the order given. */
function pack<T>(blocks: readonly Block<T>[], maxWidth: number, gap: number) {
  const placed: (Box & { value: T })[] = [];
  for (const { value, width, height } of blocks) {
    const lefts = [0, ...placed.map((box) => box.x + box.width + gap)];
    let best: Box | null = null;
    for (const x of lefts) {
      if (x > 0 && x + width > maxWidth) continue;
      const y = placed
        .filter((box) => box.x < x + width + gap && x < box.x + box.width + gap)
        .reduce((top, box) => Math.max(top, box.y + box.height + gap), 0);
      if (best === null || y < best.y || (y === best.y && x < best.x))
        best = { x, y, width, height };
    }
    placed.push({ value, ...best! });
  }
  return {
    placed,
    width: Math.max(0, ...placed.map((box) => box.x + box.width)),
    height: Math.max(0, ...placed.map((box) => box.y + box.height)),
  };
}

function groupOfColumns(group: LayoutGroup, columns: number) {
  const width = columns * GRID - GROUP_GAP;
  const inner = width - 2 * GROUP_PAD;
  const column = Math.floor((inner - (columns - 1) * FAMILY_GAP) / columns);
  const families = pack(
    group.items.map((item): Block<Placed[]> => {
      const value: Placed[] = [];
      const height = hang(item, column, 0, value);
      return { value, width: column, height };
    }),
    inner,
    FAMILY_GAP,
  );
  const strip = group.strip ? REST_STRIP : 0;
  return {
    value: { id: group.id, families: families.placed },
    width,
    height: GROUP_HEAD + families.height + strip + GROUP_PAD,
  };
}

/** A project with as many columns as brings it nearest to a pleasant shape. */
function layoutGroup(group: LayoutGroup, narrow: boolean) {
  const most = narrow ? 1 : Math.min(MAX_COLUMNS, Math.max(1, group.items.length));
  const off = ({ width, height }: { width: number; height: number }) =>
    Math.abs(Math.log(width / height / GROUP_ASPECT));
  return Array.from({ length: most }, (_, i) => groupOfColumns(group, i + 1)).reduce(
    (best, next) => (off(next) < off(best) ? next : best),
  );
}

const TURN = 14;

/** A line that comes down from the parent's face and turns into the child's. */
function edgePath(from: Box, middle: number, to: Box): string {
  const x = from.x + middle;
  const y = to.y + to.height / 2;
  const turn = Math.min(TURN, to.x - x);
  return `M${x} ${from.y + from.height / 2}V${y - turn}Q${x} ${y} ${x + turn} ${y}H${to.x}`;
}

export function layoutCanvas(
  groups: readonly LayoutGroup[],
  stage: { width: number; height: number },
): CanvasLayout {
  const narrow = stage.width < NARROW_STAGE;
  const blocks = groups.map((group) => layoutGroup(group, narrow));
  const columns = blocks.map((block) => (block.width + GROUP_GAP) / GRID);
  const fewest = Math.max(1, ...columns);
  const most = narrow ? fewest : columns.reduce((sum, count) => sum + count, 0);
  // The width that shows the whole canvas at the closest zoom.
  const zoom = ({ width, height }: { width: number; height: number }) =>
    Math.min(stage.width / Math.max(1, width), stage.height / Math.max(1, height));
  const world = Array.from({ length: Math.max(1, most - fewest + 1) }, (_, i) =>
    pack(blocks, (fewest + i) * GRID - GROUP_GAP, GROUP_GAP),
  ).reduce((best, next) => (zoom(next) > zoom(best) ? next : best));
  const boxes = new Map<string, Box>();
  const items = new Map<string, Box>();
  const groupOf = new Map<string, string>();
  const edges: CanvasEdge[] = [];
  const bands: CanvasBand[] = [];
  for (const { value, x, y, width, height } of world.placed) {
    boxes.set(value.id, { x, y, width, height });
    for (const family of value.families) {
      const left = x + GROUP_PAD + family.x;
      const top = y + GROUP_HEAD + family.y;
      bands.push(...bandsOf(family.value, value.id, left, top));
      const middles = new Map(family.value.map(({ key, middle }) => [key, middle]));
      for (const { key, box } of family.value) {
        items.set(key, { ...box, x: left + box.x, y: top + box.y });
        groupOf.set(key, value.id);
      }
      for (const { key, parent } of family.value)
        if (parent !== undefined)
          edges.push({
            from: parent,
            to: key,
            path: edgePath(items.get(parent)!, middles.get(parent)!, items.get(key)!),
          });
    }
  }
  return {
    width: Math.max(1, world.width),
    height: Math.max(1, world.height),
    groups: boxes,
    items,
    groupOf,
    edges,
    bands,
  };
}
