import { describe, expect, it } from 'vitest';

import {
  layoutCanvas,
  type LayoutGroup,
  type LayoutItem,
} from '../src/company/canvas/canvasLayout.js';

const face = (key: string, children: LayoutItem[] = []): LayoutItem => ({
  key,
  size: 'face',
  children,
});
const wide = { width: 1440, height: 900 };
const phone = { width: 390, height: 800 };

/** 60 sessions in 12 projects: some alone, some with subagents and work, some resting. */
function crowd(): LayoutGroup[] {
  return Array.from({ length: 12 }, (_, g) => ({
    id: `g${g}`,
    strip: g % 5 > 0,
    items: Array.from({ length: g === 11 ? 0 : 1 + (g % 5) }, (_unused, i) =>
      face(
        `g${g}-${i}`,
        i === 0
          ? [
              {
                key: `g${g}-sub`,
                size: 'sub',
                children: [{ key: `g${g}-subsub`, size: 'sub', children: [] }],
              },
              { key: `g${g}-work`, size: 'work', children: [] },
            ]
          : [],
      ),
    ),
  }));
}

interface Box {
  x: number;
  y: number;
  width: number;
  height: number;
}
const apart = (a: Box, b: Box) =>
  a.x + a.width <= b.x || b.x + b.width <= a.x || a.y + a.height <= b.y || b.y + b.height <= a.y;
const inside = (a: Box, b: Box) =>
  a.x >= b.x && a.y >= b.y && a.x + a.width <= b.x + b.width && a.y + a.height <= b.y + b.height;

describe.each([
  ['desktop', wide],
  ['phone', phone],
])('layoutCanvas on a %s', (_name, stage) => {
  const groups = crowd();
  const layout = layoutCanvas(groups, stage);

  it('overlaps no two projects and no two items', () => {
    for (const boxes of [[...layout.groups.values()], [...layout.items.values()]])
      boxes.forEach((a, i) => boxes.slice(i + 1).forEach((b) => expect(apart(a, b)).toBe(true)));
  });

  it('keeps every item inside its project, and every project inside the world', () => {
    const world = { x: 0, y: 0, width: layout.width, height: layout.height };
    for (const group of layout.groups.values()) expect(inside(group, world)).toBe(true);
    for (const [key, box] of layout.items)
      expect(inside(box, layout.groups.get(key.split('-')[0]!)!)).toBe(true);
  });
});

describe('layoutCanvas', () => {
  it('joins each child to its parent, and nothing else', () => {
    const { edges } = layoutCanvas(
      [{ id: 'g', strip: false, items: [face('a', [face('b', [face('c')])]), face('d')] }],
      wide,
    );
    expect(edges.map((edge) => [edge.from, edge.to])).toEqual([
      ['a', 'b'],
      ['b', 'c'],
    ]);
  });

  it.each([wide, phone])(
    'hangs children under their parent, and lands each line on a face',
    (stage) => {
      const { items, edges } = layoutCanvas(
        [{ id: 'g', strip: false, items: [face('a', [face('b')])] }],
        stage,
      );
      const [parent, child] = [items.get('a')!, items.get('b')!];
      expect(child.y).toBeGreaterThanOrEqual(parent.y + parent.height);
      expect(child.x).toBeGreaterThan(parent.x);
      // Leaves from inside the parent's face, comes in at the child's left side, at half its height.
      const numbers = edges[0]!.path.match(/[\d.]+/g)!.map(Number);
      expect(numbers[0]).toBeGreaterThan(parent.x);
      expect(numbers[0]).toBeLessThan(child.x);
      expect(edges[0]!.path.endsWith(`H${child.x}`)).toBe(true);
      expect(numbers.at(-2)).toBe(child.y + child.height / 2);
    },
  );

  it('stands projects in straight columns', () => {
    const { groups } = layoutCanvas(crowd(), wide);
    const lefts = new Set([...groups.values()].map((box) => box.x));
    const step = Math.min(...[...lefts].filter((x) => x > 0));
    for (const x of lefts) expect(x % step).toBe(0);
  });

  it('fills a wide window sideways rather than as one tall column', () => {
    const { width, height } = layoutCanvas(crowd(), wide);
    expect(width / height).toBeGreaterThan(1);
  });

  it('gives an empty board no size to divide by', () => {
    const { width, height } = layoutCanvas([], wide);
    expect(Math.min(width, height)).toBeGreaterThan(0);
  });
});
