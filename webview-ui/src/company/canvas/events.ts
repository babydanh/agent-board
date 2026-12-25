/**
 * What happened between two pictures of the conductors, for the motion that says it: work given to
 * another machine, a finished child going to be checked, a message. Pure.
 */

import type { Orchestra } from '../../../../core/src/orchestra.js';
import { conductorFaceId } from './canvasModel.js';

export type CanvasEvent =
  | { kind: 'package' | 'back'; from: string; to: string }
  | { kind: 'letter'; from: string; to: string; title: string; text: string };

/** More than this at once says nothing and costs frames. */
const MOST = 8;
/** How high the arc rises, as a part of the distance covered. */
const LIFT = 0.25;

/** The card of a name in a conductor's talk: a child by its title, else the conductor. */
function cardOf(conductor: Orchestra, name: string): string {
  const job = conductor.jobs.find((one) => one.title === name);
  return conductorFaceId(conductor.id, job?.id);
}

function eventsOf(was: Orchestra, now: Orchestra): CanvasEvent[] {
  const before = new Map(was.jobs.map((job) => [job.id, job]));
  const home = conductorFaceId(now.id);
  const jobs = now.jobs.flatMap((job): CanvasEvent[] => {
    const old = before.get(job.id);
    const key = conductorFaceId(now.id, job.id);
    if (job.machine !== undefined && job.machine !== old?.machine)
      return [{ kind: 'package', from: home, to: key }];
    if (old?.state === 'run' && job.state === 'done')
      return [{ kind: 'back', from: key, to: `${home}:gate` }];
    return [];
  });
  const heard = Math.max(0, ...(was.talk ?? []).map((one) => one.at));
  const letters = (now.talk ?? [])
    .filter((one) => one.at > heard)
    .map((one): CanvasEvent => ({
      kind: 'letter',
      from: cardOf(now, one.from),
      to: cardOf(now, one.to),
      title: `${one.from} → ${one.to}`,
      text: one.text,
    }));
  return [...jobs, ...letters];
}

export function canvasEvents(
  was: readonly Orchestra[] | undefined,
  now: readonly Orchestra[],
): CanvasEvent[] {
  const before = new Map((was ?? []).map((one) => [one.id, one]));
  return now
    .flatMap((one) => {
      const old = before.get(one.id);
      return old ? eventsOf(old, one) : [];
    })
    .slice(0, MOST);
}

interface Point {
  x: number;
  y: number;
}

/** A point `t` of the way along an arc from one place to another. */
export function arc(from: Point, to: Point, t: number): Point {
  const top = {
    x: (from.x + to.x) / 2,
    y: (from.y + to.y) / 2 - Math.hypot(to.x - from.x, to.y - from.y) * LIFT,
  };
  const u = 1 - t;
  return {
    x: u * u * from.x + 2 * u * t * top.x + t * t * to.x,
    y: u * u * from.y + 2 * u * t * top.y + t * t * to.y,
  };
}
