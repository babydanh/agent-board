/** canvasItems: what the layout is told about the items of the canvas, and the order they are drawn
 * in; the workers of a lead that have nothing to do fold into one row. Pure. */

import type { LayoutItem } from './canvasLayout.js';
import type { CanvasItem } from './canvasModel.js';
import type { Called } from './knows.js';

export interface Rest {
  /** The conductors with nothing to do. */
  resting: ReadonlySet<string>;
  /** The rows, by key, whose workers are all drawn. */
  unfolded: ReadonlySet<string>;
  /** Tiles that are in use and stay, whatever their row says. */
  kept: ReadonlySet<string>;
}

export interface RestedRow {
  key: string;
  lead: string;
  crew: Called[];
}
export interface Drawn {
  item: CanvasItem;
  depth: number;
}

export const restKey = (lead: string): string => `${lead}:rest`;
export const gateKey = (key: string): string => `${key}:gate`;

export function sizeOf(item: CanvasItem, depth: number): LayoutItem['size'] {
  if (item.kind === 'work') return 'work';
  if (item.face.subject.kind === 'conductor') return 'lead';
  const { job } = item.face;
  const state = job?.state;
  if (state === 'ask' || state === 'failed' || job?.consent !== undefined) return 'ask';
  if (state !== undefined) return state === 'run' ? 'live' : 'child';
  return depth === 0 ? 'face' : 'sub';
}

const isResting = (item: CanvasItem, resting: ReadonlySet<string>) =>
  item.kind === 'face' &&
  item.face.subject.kind === 'conductor' &&
  resting.has(item.face.subject.id);

/** Who of a lead's own has something to do, and the workers that have not and lead nobody. */
function crewOf({ children }: CanvasItem, resting: ReadonlySet<string>) {
  const folds = (one: CanvasItem) =>
    isResting(one, resting) &&
    one.children.length === 0 &&
    one.kind === 'face' &&
    one.face.peer === undefined;
  return { busy: children.filter((one) => !folds(one)), idle: children.filter(folds) };
}

function toLayout(item: CanvasItem, rest: Rest, depth: number): LayoutItem {
  const size = sizeOf(item, depth);
  const { busy, idle } = crewOf(item, rest.resting);
  const row = restKey(item.key);
  const shown = idle.filter((one) => rest.unfolded.has(row) || rest.kept.has(one.key));
  const below = (items: readonly CanvasItem[]) =>
    items.map((child) => toLayout(child, rest, depth + 1));
  const children: LayoutItem[] =
    idle.length === 0
      ? below(busy)
      : [...below(busy), { key: row, size: 'rest', children: [] }, ...below(shown)];
  if (item.kind !== 'face') return { key: item.key, size, children };
  return {
    key: item.key,
    size,
    children,
    ...(item.band !== undefined ? { band: item.band } : {}),
    ...(item.after !== undefined ? { after: item.after } : {}),
    ...(item.face.peer !== undefined ? { peer: true } : {}),
    ...(isResting(item, rest.resting) ? { rests: true } : {}),
    // The head of all changes no code: it has nothing to check and merge.
    ...(size === 'lead' && !item.face.head ? { gate: gateKey(item.key) } : {}),
  };
}

export const layoutItems = (items: readonly CanvasItem[], rest: Rest): LayoutItem[] =>
  items.map((item) => toLayout(item, rest, 0));

/** Every item, a parent before its children, as they stand and as Tab goes: the row of those at rest
 * before them. */
export const inOrder = (
  items: readonly CanvasItem[],
  resting: ReadonlySet<string>,
  depth = 0,
): (Drawn | { row: RestedRow })[] =>
  items.flatMap((item) => {
    const { busy, idle } = crewOf(item, resting);
    const crew = idle.flatMap((one) =>
      one.kind === 'face' ? [one.face.called ?? { main: one.face.name }] : [],
    );
    const row = { key: restKey(item.key), lead: item.key, crew };
    return [
      { item, depth },
      ...inOrder(busy, resting, depth + 1),
      ...(idle.length > 0 ? [{ row }] : []),
      ...inOrder(idle, resting, depth + 1),
    ];
  });

/** The colour of a wire is that of who leads there: the head's own wires have that of the project
 * they go to. On a phone those share one trunk, and its colour. */
export function wireHues(items: readonly CanvasItem[], narrow: boolean): Map<string, number> {
  const hues = new Map<string, number>();
  const walk = (item: CanvasItem, above?: CanvasItem) => {
    if (item.kind === 'face') {
      const led = above?.kind === 'face' && (narrow || !above.face.head) ? above : item;
      hues.set(item.key, led.face.hue);
      hues.set(gateKey(item.key), item.face.hue);
    }
    item.children.forEach((child) => walk(child, item));
  };
  items.forEach((item) => walk(item));
  return hues;
}
