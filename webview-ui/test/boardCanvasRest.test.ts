import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { Orchestra } from '../../core/src/orchestra.js';
import {
  inOrder,
  layoutItems,
  type Rest,
  restKey,
  wireHues,
} from '../src/company/canvas/canvasItems.js';
import { type Box, layoutCanvas, type LayoutItem } from '../src/company/canvas/canvasLayout.js';
import { type CanvasItem, conductorItem } from '../src/company/canvas/canvasModel.js';
import { RestRow } from '../src/company/canvas/RestRow.js';
import { layoutTiles } from '../src/company/canvas/tileLayout.js';

const conductor = (id: string, over: Partial<Orchestra> = {}): Orchestra => ({
  id,
  name: id,
  folder: '/w',
  look: 0,
  role: 'worker',
  state: 'idle',
  jobs: [],
  chat: [],
  ...over,
});
const item = (id: string, children: CanvasItem[] = [], over: Partial<Orchestra> = {}) => ({
  ...conductorItem(conductor(id, over), null),
  children,
});
const key = (id: string) => `conductor:${id}`;
const row = restKey(key('shop'));
const shop = (crew: CanvasItem[]) => item('shop', crew, { role: undefined });
const rest = (ids: string[], over: Partial<Rest> = {}): Rest => ({
  resting: new Set(ids),
  unfolded: new Set(),
  kept: new Set(),
  ...over,
});
const keysOf = (items: readonly LayoutItem[]): string[] =>
  items.flatMap((one) => [one.key, ...keysOf(one.children)]);
const apart = (a: Box, b: Box) =>
  a.x + a.width <= b.x || b.x + b.width <= a.x || a.y + a.height <= b.y || b.y + b.height <= a.y;

describe('workers at rest', () => {
  const crew = shop([item('r1'), item('busy'), item('r2')]);
  const at = (how: Partial<Rest> = {}) => keysOf(layoutItems([crew], rest(['r1', 'r2'], how)));

  it('TC-REST-01 fold into one row below those at work', () => {
    expect(at()).toEqual([key('shop'), key('busy'), row]);
  });
  it('TC-REST-02 come out under the row when it is opened', () => {
    expect(at({ unfolded: new Set([row]) })).toEqual(
      ['shop', 'busy'].map(key).concat(row, key('r1'), key('r2')),
    );
  });
  it('TC-REST-03 fold also when there is one, and make no row when there is none', () => {
    expect(keysOf(layoutItems([shop([item('r1')])], rest(['r1'])))).toEqual([key('shop'), row]);
    expect(keysOf(layoutItems([crew], rest([])))).not.toContain(row);
  });
  it('TC-REST-04 stay in sight while they are used, without the row moving', () => {
    expect(at({ kept: new Set([key('r2')]) })).toEqual(
      ['shop', 'busy'].map(key).concat(row, key('r2')),
    );
  });
  it('TC-REST-05 are never those with work under them, nor another session of the folder', () => {
    const under = item('r1', [item('w')]);
    expect(keysOf(layoutItems([shop([under])], rest(['r1'])))).toEqual(
      ['shop', 'r1', 'w'].map(key),
    );
    const peer = item('r1');
    peer.face.peer = 'shop';
    expect(keysOf(layoutItems([shop([peer])], rest(['r1'])))).toEqual(['shop', 'r1'].map(key));
  });
  it('TC-REST-06 are read and reached with Tab in the order they stand', () => {
    const order = inOrder([crew], new Set(['r1', 'r2'])).map((one) =>
      'row' in one ? one.row.key : one.item.key,
    );
    expect(order).toEqual(['shop', 'busy'].map(key).concat(row, key('r1'), key('r2')));
    const found = inOrder([crew], new Set(['r1', 'r2'])).find((one) => 'row' in one);
    expect(found).toMatchObject({
      row: { lead: key('shop'), crew: [{ main: 'r1' }, { main: 'r2' }] },
    });
  });

  it.each([
    ['a wide window', (items: LayoutItem[]) => layoutTiles([{ id: 'g', strip: false, items }])],
    ['a phone', (items: LayoutItem[]) => layoutCanvas([{ id: 'g', strip: false, items }], true)],
  ])('TC-REST-07 take one low line without a wire on %s', (_, layout) => {
    const tree = [item('head', [crew], { role: 'lead' })];
    const folded = layout(layoutItems(tree, rest(['r1', 'r2'])));
    const line = folded.items.get(row)!;
    expect(line.height).toBeLessThanOrEqual(44);
    expect(line.y).toBeGreaterThan(folded.items.get(key('busy'))!.y);
    expect(folded.edges.map((one) => one.to)).not.toContain(row);
    const open = layout(layoutItems(tree, rest(['r1', 'r2'], { unfolded: new Set([row]) })));
    expect(open.items.get(key('r1'))!.y).toBeGreaterThan(open.items.get(row)!.y);
    expect(open.edges.map((one) => one.to)).toContain(key('r2'));
    const all = [...open.items.values()];
    for (const [i, a] of all.entries())
      for (const b of all.slice(i + 1)) expect(apart(a, b)).toBe(true);
    expect(folded.height).toBeLessThan(open.height);
  });
  it('TC-REST-08 of the head itself stand beside it, not in the row of projects', () => {
    const head = item('head', [shop([item('busy')]), item('r1')], { role: 'lead' });
    const unfolded = new Set([restKey(key('head'))]);
    const items = layoutItems([head], rest(['r1'], { unfolded }));
    const layout = layoutTiles([{ id: 'g', strip: false, items }]);
    expect(layout.frames.map((one) => one.lead)).toEqual([key('shop')]);
    expect(layout.items.get(key('r1'))!.x).toBeGreaterThan(layout.items.get(key('head'))!.x);
  });
  it('TC-REST-09 are a button that says how many there are and whether they are drawn', () => {
    const draw = (open: boolean) =>
      renderToStaticMarkup(
        createElement(RestRow, {
          crew: [{ main: 'A' }, { main: 'B' }, { main: 'C' }],
          open,
          lead: 'Bán hàng',
          box: { x: 0, y: 0, width: 400, height: 40 },
          onPress: () => {},
        }),
      );
    expect(draw(false)).toMatch(/^<button type="button"[^>]*aria-expanded="false"/);
    expect(draw(true)).toContain('aria-expanded="true"');
    expect(draw(false)).toContain('3 thợ rảnh');
    expect(draw(false)).toContain('Bán hàng');
  });
});

describe('TC-WIRE-12 the colour of a wire', () => {
  const web = item('web', [item('w1')], { parent: 'shop' });
  const head = item('head', [shop([item('w2'), web]), item('cup', [], { role: undefined })], {
    role: 'lead',
  });
  const hueOf = (one: CanvasItem) => (one.kind === 'face' ? one.face.hue : -1);
  const [first, cup] = head.children;

  it('is that of the project from the head, and of the lead from there on', () => {
    const hues = wireHues([head], false);
    expect(hues.get(key('shop'))).toBe(hueOf(first));
    expect(hues.get(key('cup'))).toBe(hueOf(cup));
    expect(hueOf(first)).not.toBe(hueOf(cup));
    expect(hues.get(key('w2'))).toBe(hueOf(first));
    expect(hues.get(key('w1'))).toBe(hueOf(web));
  });
  it('is one for the trunk the wires of the head share on a phone', () => {
    const hues = wireHues([head], true);
    expect(hues.get(key('shop'))).toBe(hueOf(head));
    expect(hues.get(key('cup'))).toBe(hueOf(head));
    expect(hues.get(key('w1'))).toBe(hueOf(web));
  });
});
