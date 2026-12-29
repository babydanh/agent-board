/**
 * added: which parts came since the user last looked. The wire has no time of giving, so the page
 * remembers when it first saw each one; what was there at the first look counts as old.
 */

import { useEffect, useMemo, useState } from 'react';

import type { Orchestra } from '../../../../core/src/orchestra.js';

/** Per conductor, per part: when it was first seen, 0 for what was there at the first look. */
export type Seen = Readonly<Record<string, Readonly<Record<string, number>>>>;

const KEY = 'pixel-agents.seen-parts';
/** How long a part counts as new. */
const NEW_MS = 60 * 60_000;

/**
 * `seen` with the parts of `orchestras`; the same object when nothing came or left. A conductor that
 * is gone is forgotten, but not while the list is empty: it may not have come yet.
 */
export function markSeen(seen: Seen, orchestras: readonly Orchestra[], now: number): Seen {
  let next: Record<string, Readonly<Record<string, number>>> | undefined;
  const there = new Set(orchestras.map(({ id }) => id));
  for (const id of Object.keys(seen)) {
    if (there.size === 0 || there.has(id)) continue;
    next ??= { ...seen };
    delete next[id];
  }
  for (const { id, jobs, role } of orchestras) {
    if (role === 'worker') continue;
    const before = seen[id];
    const same =
      before !== undefined &&
      Object.keys(before).length === jobs.length &&
      jobs.every((job) => before[job.id] !== undefined);
    if (same) continue;
    next ??= { ...seen };
    next[id] = Object.fromEntries(
      jobs.map((job) => [job.id, before === undefined ? 0 : (before[job.id] ?? now)]),
    );
  }
  return next ?? seen;
}

/** The parts that are new, as "conductor:job". */
export function addedSince(seen: Seen, now: number): Set<string> {
  return new Set(
    Object.entries(seen).flatMap(([id, parts]) =>
      Object.entries(parts)
        .filter(([, at]) => at > 0 && now - at < NEW_MS)
        .map(([job]) => `${id}:${job}`),
    ),
  );
}

function readSeen(): Seen {
  try {
    const kept: unknown = JSON.parse(window.localStorage.getItem(KEY) ?? '{}');
    return kept !== null && typeof kept === 'object' ? (kept as Seen) : {};
  } catch {
    return {};
  }
}

/** The new parts; the same set until something comes, leaves or the clock moves. */
export function useAdded(orchestras: readonly Orchestra[], now: number): ReadonlySet<string> {
  const [seen, setSeen] = useState(readSeen);
  const next = markSeen(seen, orchestras, now);
  if (next !== seen) setSeen(next);
  useEffect(() => {
    try {
      window.localStorage.setItem(KEY, JSON.stringify(next));
    } catch {
      // Storage is optional in embedded and restricted browser contexts.
    }
  }, [next]);
  return useMemo(() => addedSince(next, now), [next, now]);
}
