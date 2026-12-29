/**
 * wireRoutes: how a wire goes from one tile to another in straight pieces with round corners. Most
 * have their place by the layout; only one that would run through a tile, or along the wire of
 * another lead, looks for a way around. Pure and DOM-free.
 */

import type { Box } from './canvasLayout.js';

export interface Point {
  x: number;
  y: number;
}
type Line = readonly Point[];

/** Where a wire may leave or enter a tile, and the first point clear of it. */
interface Port {
  at: Point;
  out: Point;
}

export interface Wanted {
  /** Wires of one family may share a stretch: those of one lead to its workers. */
  family: string;
  /** Its place by the layout. */
  direct: Line;
  from: Box;
  to: Box;
  /** All that stands around the two. */
  others: readonly Box[];
  starts: readonly Port[];
  ends: readonly Port[];
  /** The room kept to tiles and to the wires of others. */
  step: number;
}

/** A straight piece of a wire that has its place. */
export interface Laid {
  family: string;
  p: Point;
  q: Point;
}

export const piecesOf = (family: string, points: Line): Laid[] =>
  points.slice(1).map((q, i) => ({ family, p: points[i], q }));

/** How round a wire turns. */
const CORNER = 10;
/** A turn costs as much as this much more length. */
const TURN = 60;
/** Lines tried along each side of a tile, and around all of them. */
const LINES = 4;
const OUTER_LINES = 10;

/** A line through the points with round corners. */
export function bent(points: Line): string {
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

/** Without points that are no corner. */
export function tidy(points: Line): Line {
  const kept: Point[] = [];
  for (const point of points) {
    const [a, b] = [kept.at(-2), kept.at(-1)];
    if (b && b.x === point.x && b.y === point.y) continue;
    if (a && b && ((a.x === b.x && b.x === point.x) || (a.y === b.y && b.y === point.y)))
      kept.pop();
    kept.push(point);
  }
  return kept;
}

function cuts(p: Point, q: Point, box: Box, room: number): boolean {
  return (
    Math.min(p.x, q.x) < box.x + box.width + room &&
    Math.max(p.x, q.x) > box.x - room &&
    Math.min(p.y, q.y) < box.y + box.height + room &&
    Math.max(p.y, q.y) > box.y - room
  );
}

/** Whether two pieces lie along each other, less than `room` apart. */
function alongside(p: Point, q: Point, r: Point, s: Point, room: number): boolean {
  if (p.x === q.x && r.x === s.x && Math.abs(p.x - r.x) < room)
    return Math.min(p.y, q.y) < Math.max(r.y, s.y) && Math.min(r.y, s.y) < Math.max(p.y, q.y);
  if (p.y === q.y && r.y === s.y && Math.abs(p.y - r.y) < room)
    return Math.min(p.x, q.x) < Math.max(r.x, s.x) && Math.min(r.x, s.x) < Math.max(p.x, q.x);
  return false;
}

/** Tells of a piece whether nothing is in its way. */
function lookout({ family, others, step }: Wanted, laid: readonly Laid[]) {
  return (p: Point, q: Point, own: readonly Box[], room: number) =>
    !own.some((box) => cuts(p, q, box, room)) &&
    !others.some((box) => cuts(p, q, box, step / 2)) &&
    !laid.some((one) => one.family !== family && alongside(p, q, one.p, one.q, step));
}

export function isClear(wanted: Wanted, laid: readonly Laid[]): boolean {
  const free = lookout(wanted, laid);
  const own = [wanted.from, wanted.to];
  return wanted.direct.slice(1).every((q, i) => free(wanted.direct[i], q, own, 0));
}

/** The lines a way around may take: beside every tile, and further out around all of them. */
function linesOf(sides: readonly (readonly [number, number])[], more: number[], step: number) {
  const steps = (count: number) => Array.from({ length: count }, (_, i) => (i + 1) * step);
  const [least, most] = [
    Math.min(...sides.map(([start]) => start)),
    Math.max(...sides.map(([, end]) => end)),
  ];
  const all = [
    ...more,
    ...sides.flatMap(([start, end]) => steps(LINES).flatMap((by) => [start - by, end + by])),
    ...steps(OUTER_LINES).flatMap((by) => [least - by, most + by]),
  ];
  return [...new Set(all)].sort((a, b) => a - b);
}

interface Grid {
  xs: readonly number[];
  ys: readonly number[];
}
/** A crossing of two lines, reached along one of them. */
interface Reached {
  i: number;
  j: number;
  upright?: boolean;
  /** The way so far, and with it the least that is still to go. */
  cost: number;
  least: number;
  before?: Reached;
}

/** Puts one in a queue whose dearest is first. */
function inTurn(queue: Reached[], one: Reached): void {
  let [low, high] = [0, queue.length];
  while (low < high) {
    const middle = (low + high) >> 1;
    if (queue[middle].least > one.least) low = middle + 1;
    else high = middle;
  }
  queue.splice(low, 0, one);
}

/** The cheapest way over the grid, from one of `starts` to one of `ends`: short, with few turns. */
function search({ xs, ys }: Grid, starts: Line, ends: Line, free: (p: Point, q: Point) => boolean) {
  const place = ({ x, y }: Point) => ({ i: xs.indexOf(x), j: ys.indexOf(y) });
  const goals = new Set(ends.map(place).map(({ i, j }) => j * xs.length + i));
  const done = new Set<number>();
  // Dearest first: the next to look at is the last.
  const left = (i: number, j: number) =>
    Math.min(...ends.map(({ x, y }) => Math.abs(xs[i] - x) + Math.abs(ys[j] - y)));
  const queue: Reached[] = [];
  const add = (one: Reached) => inTurn(queue, one);
  for (const { i, j } of starts.map(place)) add({ i, j, cost: 0, least: left(i, j) });
  for (let now = queue.pop(); now !== undefined; now = queue.pop()) {
    const cell = now.j * xs.length + now.i;
    const id = cell * 2 + (now.upright ? 1 : 0);
    if (done.has(id)) continue;
    done.add(id);
    if (goals.has(cell)) return now;
    for (const [di, dj] of [
      [1, 0],
      [-1, 0],
      [0, 1],
      [0, -1],
    ]) {
      const [i, j, upright] = [now.i + di, now.j + dj, dj !== 0];
      if (xs[i] === undefined || ys[j] === undefined) continue;
      if (done.has((j * xs.length + i) * 2 + (upright ? 1 : 0))) continue;
      if (!free({ x: xs[now.i], y: ys[now.j] }, { x: xs[i], y: ys[j] })) continue;
      const length = Math.abs(xs[i] - xs[now.i]) + Math.abs(ys[j] - ys[now.j]);
      const turn = now.upright === undefined || now.upright === upright ? 0 : TURN;
      const cost = now.cost + length + turn;
      add({ i, j, upright, cost, least: cost + left(i, j), before: now });
    }
  }
  return undefined;
}

/** A way around all that is in the way; undefined where there is none. */
export function around(wanted: Wanted, laid: readonly Laid[]): Line | undefined {
  const { from, to, others, step } = wanted;
  const free = lookout(wanted, laid);
  const own = [from, to];
  const open = (ports: readonly Port[], other: Box) =>
    ports.filter(({ at, out }) => free(at, out, [other], step / 2));
  const [starts, ends] = [open(wanted.starts, to), open(wanted.ends, from)];
  if (starts.length === 0 || ends.length === 0) return undefined;
  const outs = [...starts, ...ends].map((one) => one.out);
  const boxes = [...own, ...others];
  const grid = {
    xs: linesOf(
      boxes.map((one) => [one.x, one.x + one.width]),
      outs.map((one) => one.x),
      step,
    ),
    ys: linesOf(
      boxes.map((one) => [one.y, one.y + one.height]),
      outs.map((one) => one.y),
      step,
    ),
  };
  const ways = [starts, ends].map((ports) => ports.map((one) => one.out));
  let now = search(grid, ways[0], ways[1], (p, q) => free(p, q, own, step / 2));
  const points: Point[] = [];
  for (; now !== undefined; now = now.before)
    points.unshift({ x: grid.xs[now.i], y: grid.ys[now.j] });
  if (points.length === 0) return undefined;
  const portAt = (ports: readonly Port[], { x, y }: Point) =>
    ports.find(({ out }) => out.x === x && out.y === y)!.at;
  return tidy([portAt(starts, points[0]), ...points, portAt(ends, points.at(-1)!)]);
}
