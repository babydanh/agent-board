/** Reads the wires of a layout back as straight pieces and finds what they may not do. */

import type { Box, CanvasEdge, CanvasLayout } from '../src/company/canvas/canvasLayout.js';

export interface Point {
  x: number;
  y: number;
}
export type Piece = readonly [Point, Point];

/** The corners a path runs through; a round corner counts as its tip, a curve as many short pieces. */
export function cornersOf(path: string): Point[] {
  const points: Point[] = [];
  for (const [, letter, rest] of path.matchAll(/([MLHVQC])([^MLHVQC]*)/g)) {
    const n = (rest.match(/-?\d+(\.\d+)?(e-?\d+)?/g) ?? []).map(Number);
    const last = points.at(-1) ?? { x: 0, y: 0 };
    if (letter === 'H') points.push({ x: n[0], y: last.y });
    else if (letter === 'V') points.push({ x: last.x, y: n[0] });
    else if (letter === 'C')
      for (let t = 0.05; t < 1.001; t += 0.05) {
        const [a, b, c, d] = [(1 - t) ** 3, 3 * t * (1 - t) ** 2, 3 * t * t * (1 - t), t ** 3];
        points.push({
          x: a * last.x + b * n[0] + c * n[2] + d * n[4],
          y: a * last.y + b * n[1] + c * n[3] + d * n[5],
        });
      }
    else points.push({ x: n[0], y: n[1] });
  }
  return points;
}

/** The end of a round corner lies on the next piece already, so every piece is straight. */
export const piecesOf = (path: string): Piece[] => {
  const points = cornersOf(path);
  return points.slice(1).flatMap((to, i) => {
    const from = points[i];
    return from.x === to.x && from.y === to.y ? [] : [[from, to] as const];
  });
};

const EPS = 0.01;
const span = (a: number, b: number) => [Math.min(a, b), Math.max(a, b)] as const;
const common = (a: readonly [number, number], b: readonly [number, number]) =>
  Math.min(a[1], b[1]) - Math.max(a[0], b[0]);
const flat = ([a, b]: Piece, axis: 'x' | 'y') => Math.abs(a[axis] - b[axis]) < EPS;

/** Whether two pieces run side by side along a stretch, less than `room` from each other. */
export function runTogether(a: Piece, b: Piece, room: number): boolean {
  return (['x', 'y'] as const).some((axis) => {
    const along = axis === 'x' ? 'y' : 'x';
    if (!flat(a, axis) || !flat(b, axis)) return false;
    return (
      Math.abs(a[0][axis] - b[0][axis]) < room - EPS &&
      common(span(a[0][along], a[1][along]), span(b[0][along], b[1][along])) > EPS
    );
  });
}

/** Whether a piece runs through the inside of a box; along its side is not inside. */
export const cuts = ([a, b]: Piece, box: Box): boolean =>
  common(span(a.x, b.x), [box.x + EPS, box.x + box.width - EPS]) >= 0 &&
  common(span(a.y, b.y), [box.y + EPS, box.y + box.height - EPS]) >= 0;

interface Scene extends CanvasLayout {
  frames?: readonly { lead: string; box: Box; keys: readonly string[] }[];
}

/** What is wrong with the wires of a layout, in words; empty when each can be followed. */
export function tangles(layout: Scene, heads: readonly string[] = []): string[] {
  const { frames = [], items, edges } = layout;
  const framed = new Set(frames.map((one) => one.lead));
  // The head has a wire of its own to every project; whoever else leads has one trunk.
  const own = ({ from, to }: CanvasEdge) => heads.includes(from) && framed.has(to);
  const owner = (edge: CanvasEdge) => (own(edge) ? `${edge.from}>${edge.to}` : edge.from);
  const drawn = edges.map((edge) => ({ edge, pieces: piecesOf(edge.path) }));
  const name = ({ from, to }: CanvasEdge) => `${from}>${to}`;
  const shared = drawn.flatMap((a, i) =>
    drawn.slice(i + 1).flatMap((b) => {
      if (owner(a.edge) === owner(b.edge)) return [];
      const room = own(a.edge) && own(b.edge) ? 14 : 3;
      const hit = a.pieces.some((one) => b.pieces.some((two) => runTogether(one, two, room)));
      return hit ? [`${name(a.edge)} runs together with ${name(b.edge)}`] : [];
    }),
  );
  const crossed = drawn.flatMap(({ edge, pieces }) => {
    const through = (box: Box) => pieces.some((one) => cuts(one, box));
    const tiles = [...items].filter(([, box]) => through(box)).map(([key]) => key);
    const others = frames
      .filter((one) => !one.keys.includes(edge.from) && through(one.box))
      .map((one) => `frame of ${one.lead}`);
    return [...tiles, ...others].map((what) => `${name(edge)} passes through ${what}`);
  });
  return [...shared, ...crossed];
}
