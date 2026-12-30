import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { Orchestra, OrchestraJob } from '../../core/src/orchestra.js';
import type { Box, LayoutItem } from '../src/company/canvas/canvasLayout.js';
import { conductorItem } from '../src/company/canvas/canvasModel.js';
import { parseCanvasPrefs, withoutPlaces } from '../src/company/canvas/canvasPrefs.js';
import { Tile } from '../src/company/canvas/Tile.js';
import {
  dropped,
  frameKey,
  layoutTiles,
  moveTiles,
  STILL,
  stretch,
  wideBox,
} from '../src/company/canvas/tileLayout.js';
import { ClientContext } from '../src/orchestra/hooks.js';
import { connect } from './orchestra/support.js';
import { cornersOf, tangles } from './wireGeometry.js';

const lead = (key: string, children: LayoutItem[] = []): LayoutItem => ({
  key,
  size: 'lead',
  children,
});
const job = (key: string): LayoutItem => ({ key, size: 'live', children: [] });
const scene = [
  {
    id: 'g',
    strip: false,
    items: [
      lead('head', [
        lead('shop', ['s1', 's2', 's3', 's4', 's5'].map(job)),
        lead('cup', [lead('web', [job('w1')])]),
        lead('idle'),
      ]),
    ],
  },
];
const apart = (a: Box, b: Box) =>
  a.x + a.width <= b.x || b.x + b.width <= a.x || a.y + a.height <= b.y || b.y + b.height <= a.y;

describe('terminals on the canvas', () => {
  const layout = layoutTiles(scene);
  const box = (key: string) => layout.items.get(key)!;

  it('never lie over each other', () => {
    const all = [...layout.items.values()];
    for (const [i, a] of all.entries())
      for (const b of all.slice(i + 1)) expect(apart(a, b)).toBe(true);
  });
  it('stand in one frame for each project, and the head in none', () => {
    expect(layout.frames.map((one) => one.lead)).toEqual(['shop', 'cup', 'idle']);
    const cup = layout.frames[1].box;
    expect(apart(cup, box('w1'))).toBe(false);
    expect(layout.frames.every((one) => apart(one.box, box('head')))).toBe(true);
    for (const [i, a] of layout.frames.entries())
      for (const b of layout.frames.slice(i + 1)) expect(apart(a.box, b.box)).toBe(true);
  });
  it('TC-DOWN-01 read from top to bottom: the head, its projects, and the workers of each', () => {
    const middle = (one: Box) => one.x + one.width / 2;
    const row = layout.frames.map((one) => one.box);
    const [left, right] = [row[0].x, Math.max(...row.map((one) => one.x + one.width))];
    expect(middle(box('head'))).toBe((left + right) / 2);
    for (const one of row) expect(one.y).toBeGreaterThan(box('head').y + box('head').height);
    for (const key of ['s1', 's2', 's3', 's4', 's5']) {
      expect(box(key).y).toBeGreaterThan(box('shop').y + box('shop').height);
      expect(box(key).x).toBeGreaterThan(box('shop').x);
    }
    expect(box('w1').y).toBeGreaterThan(box('web').y + box('web').height);
  });
  it('are all reached from above at the same spot, the first of a row like the others', () => {
    const last = (path: string) => path.split('L').at(-1)!.split(' ').map(Number);
    const spots = layout.frames.map(({ lead, box: to }) => {
      const wire = layout.edges.find((one) => one.from === 'head' && one.to === lead)!;
      const [x, y] = last(wire.path);
      return [x - to.x, y - to.y];
    });
    expect(spots).toEqual([spots[0], spots[0], spots[0]]);
    expect(spots[0][1]).toBe(0);
  });

  it('TC-ROW-01 stand in one row, however many there are and whatever is in them', () => {
    const many = Array.from({ length: 11 }, (_, i) => lead(`p${i}`));
    const { frames } = layoutTiles([
      { ...scene[0], items: [lead('head', [lead('big', ['x', 'y', 'z'].map(job)), ...many])] },
    ]);
    const boxes = frames.map((one) => one.box);
    expect(new Set(boxes.map((one) => one.y)).size).toBe(1);
    const gaps = boxes.slice(1).map((one, i) => one.x - boxes[i].x - boxes[i].width);
    expect(new Set(gaps)).toEqual(new Set([96]));
  });

  it('TC-ROW-06 stand right under the head, however many sessions of nobody there are', () => {
    const [group] = scene;
    const others = Array.from({ length: 12 }, (_, i) => job(`o${i}`));
    const { items, frames } = layoutTiles([{ ...group, items: [...group.items, ...others] }]);
    expect(frames.map(({ box: { y } }) => y)).toEqual(layout.frames.map(({ box: { y } }) => y));
    const end = Math.max(...frames.map((one) => one.box.x + one.box.width));
    for (const { key } of others) expect(items.get(key)!.x, key).toBeGreaterThan(end);
  });
  it('TC-ROW-05 keep projects further from each other than the workers of one', () => {
    const between = (a: Box, b: Box) => b.x - a.x - a.width;
    const [shop, cup] = layout.frames.map((one) => one.box);
    expect(between(shop, cup)).toBeGreaterThan(between(box('s1'), box('s3')));
    // A lead with workers below another stands clear of the workers beside it, too.
    const { items } = layoutTiles([
      { ...scene[0], items: [lead('a', [job('w1'), lead('b', [job('b1')]), job('w2')])] },
    ]);
    const [w1, b, b1] = ['w1', 'b', 'b1'].map((key) => items.get(key)!);
    expect(b.y - w1.y - w1.height).toBeGreaterThan(b1.y - b.y - b.height);
  });

  it('TC-PEER-01 have the other sessions of a project below its workers, without a wire', () => {
    const peer = { ...lead('two'), peer: true };
    const { items, frames, edges } = layoutTiles([
      { ...scene[0], items: [lead('head', [lead('one', [job('w'), peer]), lead('b')])] },
    ]);
    const [one, two] = [items.get('one')!, items.get('two')!];
    const worker = items.get('w')!;
    expect(two.x).toBe(one.x);
    expect(worker.y).toBeGreaterThan(one.y + one.height);
    expect(two.y).toBeGreaterThan(worker.y + worker.height);
    expect(frames.find((frame) => frame.lead === 'one')!.keys).toContain('two');
    expect(edges.some((edge) => edge.to === 'two')).toBe(false);
  });

  it('are the frame of their project themselves when they stand alone in it', () => {
    const alone = layout.frames.find((one) => one.lead === 'idle')!;
    expect(alone.box).toEqual(box('idle'));
    expect(layout.frames[0].box.width).toBeGreaterThan(box('shop').width);
  });

  it('TC-WIDE-01 fill the window at full size, wherever the picture stands', () => {
    const size = { width: 1400, height: 900 };
    const wide = wideBox({ x: 200, y: -80, k: 0.5, size }, 100);
    const seen = { left: 200 + wide.x * 0.5, top: -80 + wide.y * 0.5 };
    expect(seen).toEqual({ left: 12, top: 12 });
    expect(wide).toMatchObject({ width: 1376, height: 788, scale: 2 });
  });

  it('TC-SIZE-01 grow and shrink from every side, the other side stays where it is', () => {
    const base = box('idle');
    const at = (side: Parameters<typeof stretch>[1], dx: number, dy: number) =>
      moveTiles(layout, { idle: stretch(STILL, side, dx, dy, base) }).items.get('idle')!;
    expect(at('e', 50, 99)).toEqual({ ...base, width: base.width + 50 });
    expect(at('s', 99, 50)).toEqual({ ...base, height: base.height + 50 });
    expect(at('w', -50, 99)).toEqual({ ...base, x: base.x - 50, width: base.width + 50 });
    expect(at('n', 99, -50)).toEqual({ ...base, y: base.y - 50, height: base.height + 50 });
    const least = at('nw', 9999, 9999);
    expect([least.x + least.width, least.y + least.height]).toEqual([
      base.x + base.width,
      base.y + base.height,
    ]);
    expect(least.width).toBeGreaterThan(100);
  });

  it('keep the name of the group right above the head, also when the head is dragged', () => {
    const name = (layoutNow: typeof layout) => [...layoutNow.projects.values()][0];
    const above = (layoutNow: typeof layout) => {
      const [at, head] = [name(layoutNow), layoutNow.items.get('head')!];
      return [at.x - head.x, head.y - at.y - at.height];
    };
    expect(above(layout)).toEqual([0, 4]);
    const dragged = moveTiles(layout, { head: { dx: 50, dy: 300, dw: 0, dh: 0 } });
    expect(above(dragged)).toEqual([0, 4]);
  });

  it('go where they are dragged, a frame with all that is in it', () => {
    const one = moveTiles(layout, { s1: { dx: 30, dy: 5, dw: 40, dh: 0 } });
    expect(one.items.get('s1')).toMatchObject({ x: box('s1').x + 30, width: box('s1').width + 40 });
    expect(one.items.get('shop')).toEqual(box('shop'));
    const all = moveTiles(layout, { [frameKey('cup')]: { dx: 100, dy: 0, dw: 0, dh: 0 } });
    expect(all.items.get('w1')!.x).toBe(box('w1').x + 100);
    expect(all.items.get('s1')).toEqual(box('s1'));
  });
  it('fold to their bar and come back as large as they were, and the others make room', () => {
    const at = { dw: 40, dh: 60 };
    const folded = layoutTiles(scene, { s1: { ...at, folded: true } }).items;
    expect(folded.get('s1')!.height).toBeLessThan(50);
    expect(folded.get('s2')!.y).toBeLessThan(box('s2').y);
    const large = layoutTiles(scene, { s1: at }).items;
    expect(large.get('s1')!.height).toBe(box('s1').height + 60);
    expect(large.get('s2')!.y).toBe(box('s2').y + 60);
  });
  it('TC-FREE-01 stay where they are dropped, and nothing else moves', () => {
    const at = (now: typeof layout, key: string) => {
      const [one, head] = [now.items.get(key)!, now.items.get('head')!];
      return [one.x - head.x, one.y - head.y];
    };
    const drop = (key: string, dx: number, dy: number, was = {}) =>
      dropped(layoutTiles(scene, was), was, key, { ...STILL, dx, dy });
    const moved = drop(frameKey('idle'), 200, 700);
    const now = layoutTiles(scene, moved);
    expect(at(now, 'idle')).toEqual([at(layout, 'idle')[0] + 200, at(layout, 'idle')[1] + 700]);
    for (const key of ['shop', 's1', 'cup', 'w1']) expect(at(now, key)).toEqual(at(layout, key));
    // Also when others come and work begins.
    const more = [
      { ...scene[0], items: [lead('head', [...scene[0].items[0].children, lead('new')])] },
    ];
    const later = layoutTiles(more, moved);
    const from = (one: typeof layout) => {
      const [a, b] = [one.items.get('idle')!, one.items.get('shop')!];
      return [a.x - b.x, a.y - b.y];
    };
    expect(from(later)).toEqual(from(now));
    // The head and a worker as well; the wires follow.
    const all = layoutTiles(scene, drop('s2', 60, 900, drop('head', -700, 0)));
    expect(all.items.get('head')!.x - all.items.get('shop')!.x).toBe(
      box('head').x - box('shop').x - 700,
    );
    expect(all.items.get('s2')!.y - all.items.get('shop')!.y).toBe(
      box('s2').y - box('shop').y + 900,
    );
  });
  it('TC-FREE-02 dropped on another they stand beside it, and stay when that one leaves', () => {
    const [shop, , idle] = layout.frames.map((one) => one.box);
    const on = { ...STILL, dx: shop.x - idle.x + 40, dy: 100 };
    const moved = dropped(layout, {}, frameKey('idle'), on);
    const now = layoutTiles(scene, moved);
    const all = [...now.frames.map((one) => one.box), now.items.get('head')!];
    for (const [i, a] of all.entries())
      for (const b of all.slice(i + 1)) expect(apart(a, b)).toBe(true);
    const gone = dropped(now, moved, frameKey('shop'), { ...STILL, dx: 0, dy: 3000 });
    const from = (one: typeof layout) => {
      const [a, b] = [one.items.get('idle')!, one.items.get('head')!];
      return [a.x - b.x, a.y - b.y];
    };
    expect(from(layoutTiles(scene, gone))).toEqual(from(now));
  });
  it('TC-ROW-02 make room sideways: a project that grows never sends another one down', () => {
    const order = (now: typeof layout) => [...now.frames].sort((a, b) => a.box.x - b.box.x);
    // Dropped in the row it takes its turn there, whatever its height was.
    const on = { ...STILL, dx: -layout.frames[2].box.x, dy: 90 };
    const moved = dropped(layout, {}, frameKey('idle'), on);
    const now = layoutTiles(scene, moved);
    expect(order(now).map((one) => one.lead)).toEqual(['idle', 'shop', 'cup']);
    const crew = Array.from({ length: 9 }, (_, i) => job(`n${i}`));
    const grown = layoutTiles(
      [
        {
          ...scene[0],
          items: [lead('head', [lead('shop', crew), lead('cup', crew.slice(0, 0)), lead('idle')])],
        },
      ],
      moved,
    );
    for (const one of [now, grown]) {
      expect(new Set(one.frames.map((frame) => frame.box.y)).size).toBe(1);
      expect(order(one).map((frame) => frame.lead)).toEqual(['idle', 'shop', 'cup']);
      const boxes = order(one).map((frame) => frame.box);
      for (const [i, box] of boxes.slice(1).entries())
        expect(box.x - boxes[i].x - boxes[i].width).toBe(96);
    }
    const cup = layout.frames[1].box;
    const between = { ...STILL, dx: cup.x - layout.frames[2].box.x - 40, dy: -30 };
    const second = layoutTiles(scene, dropped(layout, {}, frameKey('idle'), between));
    expect(order(second).map((one) => one.lead)).toEqual(['shop', 'idle', 'cup']);
    // One put far away keeps its height when something comes to stand there.
    const far = dropped(layout, {}, frameKey('idle'), { ...STILL, dx: 0, dy: 900 });
    const both = layoutTiles(scene, { ...far, [frameKey('cup')]: far[frameKey('idle')] });
    const [other, idle] = [both.frames[1].box, both.frames[2].box];
    expect(idle.y).toBe(other.y);
    expect(apart(other, idle)).toBe(true);
  });
  it('TC-ROW-03 spread the workers of a project sideways, two below each other', () => {
    const tops = ['s1', 's2', 's3', 's4', 's5'].map((key) => box(key).y);
    expect(new Set(tops).size).toBe(2);
    expect(box('s3').x).toBeGreaterThan(box('s1').x + box('s1').width);
  });
  it('TC-FREE-03 are reached around what stands between', () => {
    const [shop, , idle] = layout.frames.map((one) => one.box);
    const under = { ...STILL, dx: shop.x - idle.x, dy: shop.height + 200 };
    const now = layoutTiles(scene, dropped(layout, {}, frameKey('idle'), under));
    const between = now.frames[0].box;
    expect(now.items.get('idle')!.y).toBeGreaterThan(between.y + between.height);
    const corners = cornersOf(now.edges.find((one) => one.to === 'idle')!.path);
    // Down beside it, on whichever side is nearer.
    expect(corners.some(({ x }) => x < between.x || x > between.x + between.width)).toBe(true);
    expect(tangles(now, ['head'])).toEqual([]);
  });
  it('keep their sizes, and a broken memory is let go', () => {
    const at = { dw: 1, dh: 2, x: 3, y: -4 };
    const kept = parseCanvasPrefs(JSON.stringify({ moved: { a: at, b: { dw: 'x' } } }));
    expect(kept.moved).toEqual({ a: at });
    const turn = { dw: 0, dh: 0, after: 'shop' };
    const turns = parseCanvasPrefs(
      JSON.stringify({ moved: { a: turn, b: { ...turn, after: 3 } } }),
    );
    expect(turns.moved).toEqual({ a: turn });
  });
  it('TC-ROW-04 lose the places of an older layout once, not their sizes', () => {
    const old = parseCanvasPrefs(
      JSON.stringify({
        camera: { x: 1, y: 2, k: 1 },
        panel: false,
        moved: { a: { dw: 5, dh: 6, x: 3, y: 4 }, b: { dw: 0, dh: 0, folded: true, x: 1, y: 1 } },
      }),
    );
    expect(withoutPlaces(old)).toEqual({
      ...old,
      camera: null,
      moved: { a: { dw: 5, dh: 6 }, b: { dw: 0, dh: 0, folded: true } },
    });
  });
});

describe('what a terminal shows', () => {
  const work = (over: Partial<OrchestraJob> = {}): OrchestraJob => ({
    id: 'j1',
    title: 'Sửa giá',
    after: [],
    state: 'run',
    tail: ['Đọc gia.ts', '+ const gia = 1'],
    ...over,
  });
  const conductor = (over: Partial<Orchestra> = {}): Orchestra => ({
    id: 'o1',
    name: 'Bán hàng',
    folder: '/w',
    look: 0,
    state: 'idle',
    chat: [
      { id: 'c1', at: 1, kind: 'user', text: 'Sửa giỏ hàng' },
      { id: 'c2', at: 2, kind: 'job', jobId: 'j1' },
    ],
    jobs: [work()],
    ...over,
  });
  const show = (
    orchestra: Orchestra,
    jobId?: string,
    readOnly = false,
    folded = false,
    framed = false,
    live = false,
    scale?: number,
  ) => {
    const item = conductorItem(orchestra, null);
    const child = item.children[0];
    const face = jobId && child.kind === 'face' ? child.face : item.face;
    const tile = createElement(Tile, {
      face,
      orchestra,
      box: { x: 0, y: 0, width: 480, height: 300 },
      readOnly,
      folded,
      framed,
      live,
      scale,
      onLive: () => {},
      onWide: () => {},
      onFold: () => {},
      follow: false,
      onOpen: () => {},
      onHalt: () => {},
      onToggle: () => {},
      onAct: () => Promise.resolve(''),
      onGrab: () => {},
    });
    return renderToStaticMarkup(createElement(ClientContext, { value: connect([]).client }, tile));
  };

  it('TC-LABEL-01 says on every tile who it is: the head, an orchestra or a worker', () => {
    expect(show(conductor({ role: 'lead' }))).toContain('>Orchestra tổng<');
    expect(show(conductor({ parent: 'o9' }))).toContain('>Orchestra<');
    // Also where the frame has the name.
    expect(show(conductor(), undefined, false, false, true)).toContain('>Orchestra<');
    expect(show(conductor(), 'j1')).toContain('>Thợ<');
    expect(show(conductor({ role: 'worker', parent: 'o9' }))).toContain('>Thợ<');
  });
  it('is one terminal that is the conductor itself: no empty shell to type in by mistake', () => {
    const html = show(conductor({ chat: [], jobs: [] }));
    expect(html).not.toContain('cmd');
    expect(html).not.toContain('>chat<');
    expect(html).not.toContain('>Gửi<');
    expect(html).toContain('data-prompt="true"');
    expect(html).toContain('placeholder="Giao việc…"');
    expect(show(conductor())).toContain('placeholder="Nhắn…"');
  });
  it('TC-SCREEN-01 is Claude Code itself for the head one types in, and only for that one', () => {
    const head = conductor({ role: 'lead', screen: true });
    const cmd = (one: Orchestra, live: boolean, folded = false, readOnly = false) =>
      show(one, undefined, readOnly, folded, false, live);
    const html = cmd(head, true);
    expect(html).toContain('aria-label="cmd của Bán hàng"');
    // One types in it: no second box below.
    expect(html).not.toContain('aria-label="Nhắn');
    expect(cmd(conductor({ parent: 'o9', screen: true }), true)).toContain('cmd của');
    const drawn = [
      cmd(head, false),
      cmd(head, true, true),
      cmd(head, true, false, true),
      cmd(conductor({ role: 'lead' }), true),
      cmd(conductor({ screen: true }), true),
    ];
    for (const one of drawn) expect(one).not.toContain('cmd của');
  });
  it('TC-SCREEN-04 opens the cmd of a worker with a press, and shows its log until then', () => {
    const worker = (over: Partial<Orchestra> = {}) =>
      conductor({ role: 'worker', parent: 'o9', ...over });
    const at = (one: Orchestra, live = false) => show(one, undefined, false, false, false, live);
    const html = at(worker());
    // The press is the way in: no button says so.
    expect(html).not.toContain('Mở cmd');
    expect(html).toContain('title="Bấm để mở cmd"');
    expect(html).toContain('Sửa giỏ hàng');
    expect(at(worker(), true)).toContain('aria-label="Nhắn Bán hàng"');
    expect(at(worker({ state: 'running' }))).toContain('title="Bấm để mở cmd khi xong lượt"');
    const open = at(worker({ screen: true }), true);
    expect(open).toContain('cmd của Bán hàng');
    expect(open).toContain('>Đóng cmd</button>');
    expect(at(worker({ screen: true }))).not.toContain('cmd của');
    const without = [
      show(conductor(), 'j1'),
      show(worker(), undefined, true),
      at(worker({ engine: 'omp' })),
    ];
    for (const one of without) expect(one).not.toMatch(/title="Bấm để mở cmd/);
  });
  it('TC-VIEW-01 goes between the text and the cmd with two tabs, where there is a cmd', () => {
    const lead = conductor({ role: 'lead' });
    const at = (one: Orchestra, live = false, readOnly = false) =>
      show(one, undefined, readOnly, false, false, live);
    const tab = (name: string, on: boolean) =>
      new RegExp(`<button[^>]*aria-pressed="${on}"[^>]*>${name}</button>`);
    expect(at(lead)).toMatch(tab('Chữ', true));
    expect(at(lead)).toMatch(tab('Cmd', false));
    const open = at(conductor({ role: 'lead', screen: true }), true);
    expect(open).toMatch(tab('Chữ', false));
    expect(open).toMatch(tab('Cmd', true));
    const without = [
      show(conductor(), 'j1'),
      at(lead, false, true),
      at(conductor({ role: 'lead', engine: 'omp' })),
    ];
    for (const one of without) expect(one).not.toContain('>Cmd</button>');
  });
  it('TC-SCREEN-03 says that Claude Code asks there when one looks elsewhere', () => {
    const asking = conductor({ role: 'lead', screen: true, state: 'asking' });
    expect(show(asking)).toContain('Đang hỏi trong cmd');
    expect(show(conductor({ role: 'lead', state: 'asking' }))).not.toContain('Đang hỏi trong cmd');
  });
  it('leaves the face and the name to the frame around it', () => {
    const html = show(conductor({ chat: [], jobs: [] }), undefined, false, false, true);
    expect(html).not.toContain('session-face');
    expect(html).not.toContain('>Bán hàng<');
    expect(html).toContain('aria-label="Nhắn Bán hàng"');
    expect(show(conductor())).toContain('>Bán hàng<');
  });
  it('TC-WIDE-02 grows from its bar and shrinks back, its details stay a press away', () => {
    const html = show(conductor());
    expect(html).toContain('aria-label="Mở rộng Bán hàng"');
    expect(html).toContain('aria-label="Chi tiết Bán hàng"');
    const wide = show(conductor(), undefined, false, false, false, false, 2);
    expect(wide).toContain('aria-label="Thu lại Bán hàng"');
    expect(wide).toContain('scale(2)');
    expect(html.match(/cv-tile-grip/g)).toHaveLength(8);
    expect(wide).not.toContain('cv-tile-grip');
  });
  it('says where it works only when that is not this computer', () => {
    expect(show(conductor())).not.toContain('máy nhà');
    expect(show(conductor({ jobs: [work({ machine: 'danh1' })] }), 'j1')).toContain('danh1');
  });
  it('starts no shell on a shared link', () => {
    expect(show(conductor({ chat: [] }), undefined, true)).not.toContain('cmd của');
  });
  it('is the talk with a conductor, and a box to write to it', () => {
    const html = show(conductor());
    expect(html).toContain('Sửa giỏ hàng');
    expect(html).toContain('Sửa giá');
    expect(html).toContain('aria-label="Nhắn Bán hàng"');
  });
  it('is also what the conductor does itself, between its words, and that it is at work', () => {
    const steps = [
      { seq: 3, at: 3, kind: 'tool' as const, text: 'git status' },
      { seq: 4, at: 4, kind: 'result' as const, text: 'sạch\n… +2 dòng' },
    ];
    const chat = [
      { id: 'c1', at: 1, kind: 'user' as const, text: 'Xem repo' },
      { id: 'c5', at: 5, kind: 'text' as const, text: 'Repo sạch' },
    ];
    const html = show(conductor({ chat, steps, jobs: [], state: 'running', context: 23_400 }));
    const at = ['Xem repo', '$ git status', 'sạch', 'Repo sạch', 'Đang làm…'].map((said) =>
      html.indexOf(said),
    );
    expect(at).not.toContain(-1);
    expect(at).toEqual([...at].sort((a, b) => a - b));
    expect(html).toContain('23k token');
    expect(show(conductor())).not.toContain('Đang làm…');
  });
  it('TC-TRACE-15 opens the whole output of a step where lines were left out', () => {
    const call = { seq: 3, at: 3, kind: 'tool' as const, text: 'cargo test', trace: 't1' };
    const back = { seq: 4, at: 4, kind: 'result' as const, text: 'Exit code 101\na\n… +19 dòng' };
    const steps = (trace?: string) => [call, { ...back, ...(trace && { trace }) }];
    const at = (trace?: string, readOnly = false) =>
      show(conductor({ steps: steps(trace), jobs: [] }), undefined, readOnly);
    const html = at('t1');
    expect(html).toContain('$ cargo test');
    expect(html).toContain('aria-expanded="false">… +19 dòng</button>');
    expect(html).toContain('mã thoát 101');
    expect(html).not.toContain('Exit code');
    // Old lines have nothing to open, and a shared link may not ask.
    for (const plain of [at(), at('t1', true)]) {
      expect(plain).toContain('… +19 dòng');
      expect(plain).not.toContain('+19 dòng</button>');
    }
    const other = { ...call, text: 'Read gia.ts' };
    expect(show(conductor({ steps: [other], jobs: [] }))).toContain('● Read gia.ts');
  });
  it('is what a child prints, where it runs and what it changed', () => {
    const changes = { added: 51, removed: 12, files: 4, at: 1, stale: false };
    const html = show(
      conductor({ jobs: [work({ machine: 'danh1', branch: 'viec/b1', changes })] }),
      'j1',
    );
    for (const said of ['Đọc gia.ts', 'danh1', 'viec/b1', '4 tệp', '+51', '−12'])
      expect(html).toContain(said);
  });
  it('is one view for a child, and says what it waits for before it prints', () => {
    const html = show(conductor(), 'j1');
    expect(html).toContain('Đọc gia.ts');
    for (const gone of ['>cmd</button>', '>log</button>', 'cmd của'])
      expect(html).not.toContain(gone);
    const wait = work({ state: 'wait', machine: 'danh1', tail: [], reason: 'Máy đang ngủ' });
    expect(show(conductor({ jobs: [wait] }), 'j1')).toContain('✻ chờ chỗ ở danh1 · Máy đang ngủ');
    const run = work({ state: 'run', tail: [] });
    expect(show(conductor({ jobs: [run] }), 'j1')).toContain('✻ Đang làm');
  });
  it('asks for the push in place', () => {
    const html = show(conductor({ jobs: [work({ state: 'wait', consent: 'orch/a' })] }), 'j1');
    expect(html).toContain('Cho đẩy');
    expect(html).toContain('orch/a');
  });
  it('shows the last proof', () => {
    const proofs = [{ at: 1, ok: true, command: 'npm test', exit: 0 }];
    expect(show(conductor({ jobs: [work({ state: 'done', proofs })] }), 'j1')).toContain(
      'npm test',
    );
  });
  it('draws nothing but its bar when folded, and still says that it asks', () => {
    const jobs = [work({ state: 'wait', consent: 'orch/a', tail: ['Đọc gia.ts'] })];
    const html = show(conductor({ jobs }), 'j1', false, true);
    expect(html).not.toContain('Đọc gia.ts');
    expect(html).not.toContain('Cho đẩy');
    expect(html).toContain('data-asks="true"');
  });
  it('TC-REACH-01 keeps the box to write in below what it asks', () => {
    const ask = {
      id: 'q1',
      kind: 'question' as const,
      text: 'Chọn màu nào?',
      options: [{ value: 'a', label: 'Đỏ' }],
      multi: false,
    };
    const html = show(conductor({ state: 'asking', ask }));
    expect(html).toContain('Chọn màu nào?');
    expect(html).toContain('aria-label="Nhắn Bán hàng"');
    expect(html).not.toMatch(/aria-label="Nhắn Bán hàng"[^>]*(disabled|readonly)/i);
  });
  it('TC-REACH-02 says that words sent mid-turn were received, until it goes on after them', () => {
    const chat = [{ id: 'c7', at: 7, kind: 'user' as const, text: 'Đổi sang màu đỏ' }];
    const step = (seq: number) => [{ seq, at: seq, kind: 'tool' as const, text: 'git status' }];
    const at = (over: Partial<Orchestra>) => show(conductor({ chat, jobs: [], ...over }));
    expect(at({ state: 'running', steps: step(3) })).toContain('Đã nhận');
    expect(at({ state: 'asking', steps: step(3) })).toContain('Đã nhận');
    expect(at({ state: 'running', steps: step(9) })).not.toContain('Đã nhận');
    expect(at({ state: 'idle' })).not.toContain('Đã nhận');
  });
  it('takes no words on a shared link', () => {
    expect(show(conductor(), undefined, true)).not.toContain('<input');
  });
});
