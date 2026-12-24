import { describe, expect, it } from 'vitest';

import { layoutCanvas, type LayoutItem } from '../src/company/canvas/canvasLayout.js';

const child = (key: string, band?: string): LayoutItem => ({
  key,
  size: 'child',
  children: [],
  ...(band === undefined ? {} : { band }),
});
const conductor = (id: string, children: LayoutItem[]) => ({
  id,
  strip: false,
  items: [{ key: `${id}:lead`, size: 'lead' as const, children }],
});

describe('bands per machine', () => {
  const groups = [
    conductor('a', [child('a1', 'Máy nhà'), child('a2', 'Máy nhà'), child('a3', 'danh3')]),
    conductor('b', [child('b1', 'danh3'), child('b2', 'danh4')]),
    conductor('c', [child('c1')]),
  ];

  for (const width of [1440, 375]) {
    it(`holds its own cards and overlaps no other band or card at ${width}`, () => {
      const layout = layoutCanvas(groups, { width, height: 800 });
      expect(layout.bands.map((band) => band.name)).toEqual(['Máy nhà', 'danh3', 'danh3', 'danh4']);
      const inside = (key: string, at: number) => {
        const card = layout.items.get(key)!;
        const band = layout.bands[at].box;
        return card.y >= band.y && card.y + card.height <= band.y + band.height;
      };
      expect([inside('a1', 0), inside('a2', 0), inside('a3', 1), inside('b1', 2)]).toEqual([
        true,
        true,
        true,
        true,
      ]);
      const boxes = layout.bands.map((band) => band.box);
      for (const [i, one] of boxes.entries())
        for (const other of boxes.slice(i + 1))
          expect(
            one.x + one.width <= other.x ||
              other.x + other.width <= one.x ||
              one.y + one.height <= other.y ||
              other.y + other.height <= one.y,
          ).toBe(true);
      // A card of no band, or of another, never lies in one.
      expect(inside('a3', 0)).toBe(false);
    });
  }
});
