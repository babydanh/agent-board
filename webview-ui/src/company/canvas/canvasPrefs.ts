/**
 * canvasPrefs: what the canvas remembers in this browser between visits (the view, where the user
 * left the camera, the projects whose resting agents are shown) and, while the page is open, which
 * agents went to rest only a moment ago.
 */

import type { Moved, MovedTiles } from './tileLayout.js';

/** v6: the factory is the first view, see `toFactory`. */
const KEY = 'company.canvas.v6';
const CANVAS_FIRST_KEY = 'company.canvas.v5';
/** Before v5 projects stood in more rows; those places are let go, see `withoutPlaces`. */
const ROWS_KEY = 'company.canvas.v4';

const VIEWS = ['factory', 'canvas', 'kanban', 'text', 'desk'] as const;

export interface CanvasPrefs {
  view: (typeof VIEWS)[number];
  /**
   * `narrow` says which of the two layouts, one column or many, the place belongs to. Null until the user moves the canvas: it then fits everything by itself.
   */
  camera: { x: number; y: number; k: number; narrow: boolean } | null;
  unfolded: readonly string[];
  /** Tell of a child that ended while the page is out of sight. */
  notify: boolean;
  /** The conductors' panel stands at the side. */
  panel: boolean;
  /** The desk stays open beside the canvas. */
  desk: boolean;
  /** The list of all work stands at the side. */
  tasks: boolean;
  /** The terminals the user stretched, folded or put somewhere, by key. */
  moved: MovedTiles;
}

export const DEFAULT_PREFS: CanvasPrefs = {
  view: 'factory',
  camera: null,
  unfolded: [],
  notify: false,
  panel: true,
  desk: false,
  tasks: true,
  moved: {},
};

function parseMoved(value: unknown): MovedTiles {
  if (typeof value !== 'object' || value === null) return {};
  const known = (one: Partial<Moved> | null) =>
    [one?.dw, one?.dh, one?.x ?? 0, one?.y ?? 0].every(Number.isFinite) &&
    typeof (one?.after ?? '') === 'string';
  return Object.fromEntries(Object.entries(value).filter(([, one]) => known(one)));
}

function parseCamera(value: unknown): CanvasPrefs['camera'] {
  if (typeof value !== 'object' || value === null) return null;
  const { x, y, k, narrow } = value as Record<string, unknown>;
  const known = Number.isFinite(x) && Number.isFinite(y) && Number.isFinite(k) && (k as number) > 0;
  return known ? { x: x as number, y: y as number, k: k as number, narrow: narrow === true } : null;
}

export function parseCanvasPrefs(raw: string | null): CanvasPrefs {
  try {
    const value = JSON.parse(raw ?? '') as Record<string, unknown> | null;
    const unfolded = Array.isArray(value?.['unfolded']) ? (value['unfolded'] as unknown[]) : [];
    return {
      view: VIEWS.find((view) => view === value?.['view']) ?? 'factory',
      camera: parseCamera(value?.['camera']),
      unfolded: unfolded.filter((id): id is string => typeof id === 'string'),
      notify: value?.['notify'] === true,
      panel: value?.['panel'] !== false,
      desk: value?.['desk'] === true,
      tasks: value?.['tasks'] !== false,
      moved: parseMoved(value?.['moved']),
    };
  } catch {
    return DEFAULT_PREFS;
  }
}

/** What an older layout remembered, but for where things stood in it. */
export function withoutPlaces(old: CanvasPrefs): CanvasPrefs {
  const moved = Object.entries(old.moved).map(([key, { dw, dh, folded }]) => [
    key,
    { dw, dh, ...(folded && { folded }) },
  ]);
  return { ...old, camera: null, moved: Object.fromEntries(moved) as MovedTiles };
}

/** The canvas was the first view, so having it says no choice; any other one was picked. */
const toFactory = (old: CanvasPrefs): CanvasPrefs =>
  old.view === 'canvas' ? { ...old, view: 'factory' } : old;

export function readCanvasPrefs(): CanvasPrefs {
  try {
    const read = (key: string) => window.localStorage.getItem(key);
    const raw = read(KEY);
    if (raw !== null) return parseCanvasPrefs(raw);
    const old = read(CANVAS_FIRST_KEY);
    if (old !== null) return toFactory(parseCanvasPrefs(old));
    return toFactory(withoutPlaces(parseCanvasPrefs(read(ROWS_KEY))));
  } catch {
    return DEFAULT_PREFS;
  }
}

export function writeCanvasPrefs(prefs: CanvasPrefs): void {
  try {
    window.localStorage.setItem(KEY, JSON.stringify(prefs));
  } catch {
    // Storage is optional in embedded and restricted browser contexts.
  }
}

/** How long an agent stays in sight after its last work. */
export const AWAKE_MS = 10 * 60_000;

/** When each agent was last seen at work, without the ones that have rested longer than `forMs`. */
export function keepAwake(
  seen: ReadonlyMap<string, number>,
  live: readonly string[],
  now: number,
  forMs = AWAKE_MS,
): ReadonlyMap<string, number> {
  const next = new Map([...seen].filter(([, at]) => now - at <= forMs));
  for (const id of live) next.set(id, now);
  return next;
}
