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
    resting: g % 5,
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
      [{ id: 'g', resting: 0, items: [face('a', [face('b', [face('c')])]), face('d')] }],
      wide,
    );
    expect(edges.map((edge) => [edge.from, edge.to])).toEqual([
      ['a', 'b'],
      ['b', 'c'],
    ]);
  });

  it('puts children right of their parent on a desktop and under it on a phone', () => {
    const groups = [{ id: 'g', resting: 0, items: [face('a', [face('b')])] }];
    const desktop = layoutCanvas(groups, wide).items;
    expect(desktop.get('b')!.x).toBeGreaterThan(desktop.get('a')!.x + desktop.get('a')!.width);
    const small = layoutCanvas(groups, phone).items;
    expect(small.get('b')!.y).toBeGreaterThan(small.get('a')!.y);
    expect(small.get('b')!.x).toBeLessThan(small.get('a')!.x + small.get('a')!.width);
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
