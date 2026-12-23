/**
 * canvasLayout: where everything on the canvas stands. Sizes are fixed per kind, so nothing has to
 * be measured and nothing can overlap. On a wide window a family grows to the right, parent to
 * child; on a phone it is one column with children indented under their parent.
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
  size: keyof typeof SIZES;
  children: LayoutItem[];
}

export interface LayoutGroup {
  id: string;
  items: LayoutItem[];
  /** How many agents its strip at the bottom holds. */
  resting: number;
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
  edges: CanvasEdge[];
}

export const SIZES = {
  lead: { width: 256, height: 92 },
  face: { width: 256, height: 76 },
  sub: { width: 224, height: 60 },
  work: { width: 224, height: 52 },
} as const;

/** Below this width the canvas is one column. */
export const NARROW_STAGE = 640;
export const GROUP_HEAD = 48;
export const GROUP_PAD = 16;
export const REST_STRIP = 44;
const CHILD_GAP = 48;
const ROW_GAP = 12;
const FAMILY_GAP = 20;
const GROUP_GAP = 32;
const INDENT = 24;
const EMPTY_WIDTH = 256;
/** The canvas column of a phone, wide enough for a grandchild. */
const NARROW_WIDTH = SIZES.face.width + 2 * INDENT;
/** How wide a group may grow, in faces side by side. */
const MAX_COLUMNS = 4;
const GROUP_ASPECT = 1.5;

interface Placed {
  key: string;
  box: Box;
  parent?: string;
}

interface Block<T> {
  value: T;
  width: number;
  height: number;
}

/** A family with its parent in the middle of its children's height. Returns its own size. */
function spread(item: LayoutItem, x: number, y: number, out: Placed[], parent?: string): Box {
  const { width, height } = SIZES[item.size];
  let bottom = y;
  let right = x + width;
  for (const child of item.children) {
    const box = spread(child, x + width + CHILD_GAP, bottom, out, item.key);
    bottom = box.y + box.height + ROW_GAP;
    right = Math.max(right, box.x + box.width);
  }
  const total = Math.max(height, bottom - ROW_GAP - y);
  const own = { x, y: y + (total - height) / 2, width, height };
  out.push({ key: item.key, box: own, ...(parent === undefined ? {} : { parent }) });
  return { x, y, width: right - x, height: total };
}

/** A family as an indented list. */
function stack(item: LayoutItem, depth: number, y: number, out: Placed[], parent?: string): Box {
  const x = Math.min(depth, 2) * INDENT;
  const { height } = SIZES[item.size];
  const width = Math.min(SIZES[item.size].width, NARROW_WIDTH - x);
  out.push({
    key: item.key,
    box: { x, y, width, height },
    ...(parent === undefined ? {} : { parent }),
  });
  let bottom = y + height;
  for (const child of item.children) {
    const box = stack(child, depth + 1, bottom + ROW_GAP, out, item.key);
    bottom = box.y + box.height;
  }
  return { x: 0, y, width: NARROW_WIDTH, height: bottom - y };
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

type Packing<T> = ReturnType<typeof pack<T>>;

/** The packing of the widths tried that `score` likes best. */
function bestPacking<T>(
  blocks: readonly Block<T>[],
  widths: readonly number[],
  gap: number,
  score: (size: { width: number; height: number }) => number,
): Packing<T> {
  return widths
    .map((width) => pack(blocks, width, gap))
    .reduce((best, next) => (score(next) > score(best) ? next : best));
}

function layoutGroup(group: LayoutGroup, narrow: boolean) {
  const families = group.items.map((item): Block<Placed[]> => {
    const value: Placed[] = [];
    const { width, height } = narrow ? stack(item, 0, 0, value) : spread(item, 0, 0, value);
    return { value, width, height };
  });
  const widest = Math.max(EMPTY_WIDTH, ...families.map((family) => family.width));
  const widths = narrow
    ? [NARROW_WIDTH]
    : Array.from({ length: MAX_COLUMNS }, (_, i) =>
        Math.max(widest, (i + 1) * (SIZES.face.width + FAMILY_GAP) - FAMILY_GAP),
      );
  const inner = bestPacking(families, widths, FAMILY_GAP, ({ width, height }) => {
    const aspect = width / Math.max(1, height);
    return -Math.abs(Math.log(aspect / GROUP_ASPECT));
  });
  const width = narrow ? NARROW_WIDTH : Math.max(EMPTY_WIDTH, inner.width);
  const strip = group.resting > 0 ? REST_STRIP : 0;
  return {
    value: { id: group.id, families: inner.placed },
    width: width + 2 * GROUP_PAD,
    height: GROUP_HEAD + inner.height + strip + GROUP_PAD,
  };
}

/** A line that leaves the parent's side and lands on the child's. */
function edgePath(from: Box, to: Box, narrow: boolean): string {
  const y2 = to.y + to.height / 2;
  if (narrow) {
    const x = from.x + INDENT / 2;
    return `M${x} ${from.y + from.height}V${y2 - 8}Q${x} ${y2} ${x + 8} ${y2}H${to.x}`;
  }
  const x1 = from.x + from.width;
  const y1 = from.y + from.height / 2;
  const middle = (x1 + to.x) / 2;
  return `M${x1} ${y1}C${middle} ${y1} ${middle} ${y2} ${to.x} ${y2}`;
}

export function layoutCanvas(
  groups: readonly LayoutGroup[],
  stage: { width: number; height: number },
): CanvasLayout {
  const narrow = stage.width < NARROW_STAGE;
  const blocks = groups.map((group) => layoutGroup(group, narrow));
  const widest = Math.max(1, ...blocks.map((block) => block.width));
  const total = blocks.reduce((sum, block) => sum + block.width + GROUP_GAP, 0);
  const widths = narrow
    ? [widest]
    : Array.from({ length: 12 }, (_, i) => widest + ((total - widest) * i) / 11);
  // The widest zoom at which the whole canvas is seen.
  const world = bestPacking(blocks, widths, GROUP_GAP, ({ width, height }) =>
    Math.min(stage.width / Math.max(1, width), stage.height / Math.max(1, height)),
  );
  const boxes = new Map<string, Box>();
  const items = new Map<string, Box>();
  const edges: CanvasEdge[] = [];
  for (const { value, x, y, width, height } of world.placed) {
    boxes.set(value.id, { x, y, width, height });
    for (const family of value.families) {
      const left = x + GROUP_PAD + family.x;
      const top = y + GROUP_HEAD + family.y;
      for (const { key, box } of family.value)
        items.set(key, { ...box, x: left + box.x, y: top + box.y });
      for (const { key, parent } of [...family.value].reverse())
        if (parent !== undefined)
          edges.push({
            from: parent,
            to: key,
            path: edgePath(items.get(parent)!, items.get(key)!, narrow),
          });
    }
  }
  return {
    width: Math.max(1, world.width),
    height: Math.max(1, world.height),
    groups: boxes,
    items,
    edges,
  };
}
