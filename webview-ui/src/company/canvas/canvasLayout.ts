/**
 * canvasLayout: where everything on the canvas stands. A project is a workflow read from left to
 * right: the project, its conductor or sessions, what each of them started, and at the far right
 * the node where a conductor's work is checked and merged. Projects stand under each other. Sizes
 * are fixed per kind, so nothing has to be measured and nothing can overlap.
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
  /** The machine it stands under; siblings of one band follow each other. */
  band?: string;
  /** The sibling it waits for: it stands to the right of that one. */
  after?: string;
  /** The key of the node that everything of this conductor runs into. */
  gate?: string;
  /** Another session of its parent's folder, which its parent does not direct. */
  peer?: boolean;
  /** A worker with nothing to do: it is drawn low. */
  rests?: boolean;
}

/** The ground behind the children of one machine, with its name. */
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
  /** Its corners, when it was laid around tiles. */
  points?: readonly { x: number; y: number }[];
}

export interface CanvasLayout {
  width: number;
  height: number;
  /** The frame of each project. */
  groups: Map<string, Box>;
  /** The node of each project itself, at the left of its frame. */
  projects: Map<string, Box>;
  items: Map<string, Box>;
  /** The group each item stands in. */
  groupOf: Map<string, string>;
  edges: CanvasEdge[];
  bands: CanvasBand[];
}

export const projectKey = (group: string): string => `project:${group}`;

const CARD = 232;
export const SIZES = {
  lead: { width: 216, height: 118 },
  face: { width: CARD, height: 76 },
  sub: { width: CARD, height: 56 },
  work: { width: CARD, height: 48 },
  child: { width: CARD, height: 104 },
  live: { width: CARD, height: 134 },
  ask: { width: CARD, height: 124 },
  gate: { width: CARD, height: 104 },
  /** The one line for all workers at rest. */
  rest: { width: CARD, height: 40 },
} as const;

const PROJECT = { width: 158, height: 52 };
const PROJECT_GAP = 60;
/** After a conductor, and after any other card: room for the wires. */
const LEAD_GAP = 78;
const GAP_X = 68;
const GAP_Y = 16;
const GATE_GAP = 92;
/** Room for a machine's name above its first card, and around its cards. */
export const BAND_HEAD = 40;
const BAND_SIDE = 16;
const BAND_FOOT = 8;
const BAND_AFTER = 12;
const FRAME_SIDE = 28;
const FRAME_TOP = 30;
const FRAME_FOOT = 30;
const STRIP_FOOT = 68;
const GROUP_GAP = 200;
const CURVE_MIN = 46;
/** On a phone: how far right of its parent a card stands, and the room between the frame's sides. */
const STEP = 24;
const NARROW_SIDE = 14;
/** On a phone the cards stay this large, and the project is panned. */
export const PHONE_ZOOM = 0.8;

/** A card and what stands to the right of it. */
export interface Tree {
  item: LayoutItem;
  next: Tree[];
  height: number;
}

/** A column of trees; a machine's run of them has a head above it. */
interface Run {
  band?: string;
  trees: Tree[];
  height: number;
}

interface Placing {
  group: string;
  items: Map<string, Box>;
  edges: { from: string; to: string }[];
  bands: CanvasBand[];
}

const stack = (parts: readonly { height: number }[], gap = GAP_Y) =>
  parts.reduce((sum, part) => sum + part.height + gap, -gap);

/** The sibling a card waits for; none when the chain of waits is broken or comes round. */
export function waitsFor(item: LayoutItem, siblings: readonly LayoutItem[]): string | undefined {
  const seen = new Set([item.key]);
  for (let next = item.after; next !== undefined;) {
    if (seen.has(next)) return undefined;
    seen.add(next);
    const other = siblings.find((one) => one.key === next);
    if (other === undefined) return undefined;
    next = other.after;
  }
  return item.after;
}

/** Who stands right of whom: its own children, and the siblings that wait for it. */
export function grow(item: LayoutItem, siblings: readonly LayoutItem[]): Tree {
  const own = item.children.filter((child) => waitsFor(child, item.children) === undefined);
  const waiting = siblings.filter((other) => waitsFor(other, siblings) === item.key);
  const next = [
    ...own.map((child) => grow(child, item.children)),
    ...waiting.map((other) => grow(other, siblings)),
  ];
  return { item, next, height: heightOf({ item, next, height: 0 }) };
}

/** The children of a card, one run per machine. */
function runsOf(tree: Tree): Run[] {
  const runs: Run[] = [];
  for (const next of tree.next) {
    // Only a conductor's children are set apart by machine; what waits for one stands with it.
    const band = tree.item.size === 'lead' ? next.item.band : undefined;
    const last = runs.at(-1);
    if (last && last.band === band) last.trees.push(next);
    else runs.push({ ...(band === undefined ? {} : { band }), trees: [next], height: 0 });
  }
  for (const run of runs)
    run.height = stack(run.trees) + (run.band === undefined ? 0 : BAND_HEAD + BAND_FOOT);
  return runs;
}

/** The room a card and all that follows it need, with the heads of its machines' frames. */
const heightOf = (tree: Tree) => {
  const runs = runsOf(tree);
  return Math.max(SIZES[tree.item.size].height, runs.length ? stack(runs, BAND_AFTER) : 0);
};

const rightOf = (items: Map<string, Box>, keys: readonly string[]) =>
  Math.max(0, ...keys.map((key) => items.get(key)!.x + items.get(key)!.width));

const keysOf = (tree: Tree): string[] => [tree.item.key, ...tree.next.flatMap(keysOf)];

/** Puts a card at the middle of `height`, and what follows it to its right. */
function place(tree: Tree, x: number, top: number, height: number, out: Placing): void {
  const { item } = tree;
  const size = SIZES[item.size];
  out.items.set(item.key, { x, y: top + (height - size.height) / 2, ...size });
  const runs = runsOf(tree);
  const childX = x + size.width + (item.size === 'lead' ? LEAD_GAP : GAP_X);
  let y = top + (height - (runs.length ? stack(runs, BAND_AFTER) : 0)) / 2;
  for (const run of runs) {
    let at = y + (run.band === undefined ? 0 : BAND_HEAD);
    for (const next of run.trees) {
      place(next, childX, at, next.height, out);
      out.edges.push({ from: item.key, to: next.item.key });
      at += next.height + GAP_Y;
    }
    if (run.band !== undefined) {
      const right = rightOf(out.items, run.trees.flatMap(keysOf));
      out.bands.push({
        key: `${item.key}:${run.band}`,
        name: run.band,
        group: out.group,
        box: {
          x: childX - BAND_SIDE,
          y,
          width: right - childX + 2 * BAND_SIDE,
          height: run.height,
        },
      });
    }
    y += run.height + BAND_AFTER;
  }
}

/** The check node, fed by every card of the conductor that nothing else follows. */
function placeGate(tree: Tree, out: Placing): void {
  const { gate, key } = tree.item;
  if (gate === undefined || tree.next.length === 0) return;
  const lead = out.items.get(key)!;
  const size = SIZES.gate;
  const x = rightOf(out.items, keysOf(tree)) + GATE_GAP;
  out.items.set(gate, { x, y: lead.y + (lead.height - size.height) / 2, ...size });
  const leaves = (node: Tree): string[] =>
    node.next.length === 0 ? [node.item.key] : node.next.flatMap(leaves);
  for (const from of tree.next.flatMap(leaves)) out.edges.push({ from, to: gate });
}

export function boundsOf(boxes: readonly Box[]): Box {
  const x = Math.min(...boxes.map((box) => box.x));
  const y = Math.min(...boxes.map((box) => box.y));
  const width = Math.max(...boxes.map((box) => box.x + box.width)) - x;
  const height = Math.max(...boxes.map((box) => box.y + box.height)) - y;
  return { x, y, width, height };
}

/** On a phone: a card, then all it started under it and a step to the right. Gives the next free
 *  height. */
function placeDown(tree: Tree, x: number, top: number, out: Placing): number {
  const { item } = tree;
  const size = SIZES[item.size];
  out.items.set(item.key, { x, y: top, ...size });
  let y = top + size.height + GAP_Y;
  for (const run of runsOf(tree)) {
    const head = y;
    if (run.band !== undefined) y += BAND_HEAD;
    for (const next of run.trees) {
      y = placeDown(next, x + STEP, y, out);
      // The row of those at rest is part of its lead.
      if (next.item.size !== 'rest') out.edges.push({ from: item.key, to: next.item.key });
    }
    if (run.band === undefined) continue;
    const right = rightOf(out.items, run.trees.flatMap(keysOf));
    out.bands.push({
      key: `${item.key}:${run.band}`,
      name: run.band,
      group: out.group,
      box: {
        x: x + STEP - BAND_FOOT,
        y: head,
        width: right - x - STEP + 2 * BAND_FOOT,
        height: y - head - GAP_Y + BAND_FOOT,
      },
    });
    y += BAND_FOOT;
  }
  return y;
}

/** The check node of a phone's tree: under all the conductor's cards, wired from the conductor. */
function placeGateDown(tree: Tree, y: number, out: Placing): number {
  const { gate, key } = tree.item;
  if (gate === undefined || tree.next.length === 0) return y;
  const size = SIZES.gate;
  out.items.set(gate, { x: out.items.get(key)!.x + STEP, y, ...size });
  out.edges.push({ from: key, to: gate });
  return y + size.height + GAP_Y;
}

/** One project with its frame at 0,0, as a list from top to bottom. */
function layoutDown(group: LayoutGroup) {
  const out: Placing = { group: group.id, items: new Map(), edges: [], bands: [] };
  const own = group.items.filter((item) => waitsFor(item, group.items) === undefined);
  const project: Box = { x: 0, y: 0, ...PROJECT };
  let y = PROJECT.height + GAP_Y;
  for (const root of own.map((item) => grow(item, group.items))) {
    y = placeGateDown(root, placeDown(root, STEP, y, out), out);
    out.edges.push({ from: projectKey(group.id), to: root.item.key });
  }
  const inner = boundsOf([project, ...out.items.values(), ...out.bands.map((band) => band.box)]);
  const frame = {
    width: inner.width + 2 * NARROW_SIDE,
    height: inner.height + FRAME_TOP + (group.strip ? STRIP_FOOT : FRAME_FOOT),
  };
  return { out, project, frame, dx: NARROW_SIDE - inner.x, dy: FRAME_TOP - inner.y };
}

/** One project with its frame at 0,0. */
function layoutGroup(group: LayoutGroup) {
  const out: Placing = { group: group.id, items: new Map(), edges: [], bands: [] };
  const own = group.items.filter((item) => waitsFor(item, group.items) === undefined);
  const roots = own.map((item) => grow(item, group.items));
  const x = PROJECT.width + PROJECT_GAP;
  let y = 0;
  for (const root of roots) {
    const { height } = root;
    place(root, x, y, height, out);
    placeGate(root, out);
    out.edges.push({ from: projectKey(group.id), to: root.item.key });
    y += height + GAP_Y;
  }
  const first = roots[0] && out.items.get(roots[0].item.key);
  const middle = first ? first.y + first.height / 2 : PROJECT.height / 2;
  const project: Box = { x: 0, y: middle - PROJECT.height / 2, ...PROJECT };
  const inner = boundsOf([project, ...out.items.values(), ...out.bands.map((band) => band.box)]);
  const frame = {
    width: inner.width + 2 * FRAME_SIDE,
    height: inner.height + FRAME_TOP + (group.strip ? STRIP_FOOT : FRAME_FOOT),
  };
  return { out, project, frame, dx: FRAME_SIDE - inner.x, dy: FRAME_TOP - inner.y };
}

/** A curve from the right side of one card to the left side of another. */
function wire(from: Box, to: Box): string {
  const a = { x: from.x + from.width, y: from.y + from.height / 2 };
  const b = { x: to.x, y: to.y + to.height / 2 };
  const bend = Math.max(CURVE_MIN, Math.abs(b.x - a.x) / 2);
  return `M${a.x} ${a.y}C${a.x + bend} ${a.y} ${b.x - bend} ${b.y} ${b.x} ${b.y}`;
}

/** Down from the parent in the gap beside the cards, then across into the child. */
function elbow(from: Box, to: Box): string {
  const x = from.x + STEP / 2;
  return `M${x} ${from.y + from.height}V${to.y + to.height / 2}H${to.x}`;
}

/** `stacked`: a phone, where the tree reads from top to bottom. */
export function layoutCanvas(groups: readonly LayoutGroup[], stacked = false): CanvasLayout {
  const layout: CanvasLayout = {
    width: 1,
    height: 1,
    groups: new Map(),
    projects: new Map(),
    items: new Map(),
    groupOf: new Map(),
    edges: [],
    bands: [],
  };
  let top = 0;
  for (const group of groups) {
    const { out, project, frame, dx, dy } = (stacked ? layoutDown : layoutGroup)(group);
    const move = (box: Box): Box => ({ ...box, x: box.x + dx, y: box.y + dy + top });
    layout.groups.set(group.id, { x: 0, y: top, ...frame });
    layout.projects.set(group.id, move(project));
    for (const [key, box] of out.items) {
      layout.items.set(key, move(box));
      layout.groupOf.set(key, group.id);
    }
    const boxOf = (key: string) =>
      key === projectKey(group.id) ? layout.projects.get(group.id)! : layout.items.get(key)!;
    layout.edges.push(
      ...out.edges.map((edge) => ({
        ...edge,
        path: (stacked ? elbow : wire)(boxOf(edge.from), boxOf(edge.to)),
      })),
    );
    layout.bands.push(...out.bands.map((band) => ({ ...band, box: move(band.box) })));
    layout.width = Math.max(layout.width, frame.width);
    layout.height = top + frame.height;
    top += frame.height + GROUP_GAP;
  }
  return layout;
}

/** How far outside the window a card is still drawn, as a part of the window on each side. */
const DRAWN_BEYOND = 0.5;

/** A big canvas (`light`) draws only the cards near the window, and those in use: `kept` holds
 *  the chosen one and the one with the keyboard. */
export function isDrawn(
  light: boolean,
  box: Parameters<typeof inView>[0] | undefined,
  key: string,
  kept: readonly (string | null | undefined)[],
  camera: Parameters<typeof inView>[1],
): boolean {
  return !light || box === undefined || kept.includes(key) || inView(box, camera);
}

/** Whether a card of the world is near enough to the window to be worth drawing. */
export function inView(
  box: { x: number; y: number; width: number; height: number },
  camera: { x: number; y: number; k: number; size: { width: number; height: number } },
): boolean {
  const near = (start: number, length: number, window: number) =>
    start + length >= -window * DRAWN_BEYOND && start <= window * (1 + DRAWN_BEYOND);
  const { x, y, k, size } = camera;
  return (
    near(box.x * k + x, box.width * k, size.width) &&
    near(box.y * k + y, box.height * k, size.height)
  );
}
