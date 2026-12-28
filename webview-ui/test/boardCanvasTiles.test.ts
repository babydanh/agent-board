import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { Orchestra, OrchestraJob } from '../../core/src/orchestra.js';
import type { Box, LayoutItem } from '../src/company/canvas/canvasLayout.js';
import { conductorItem } from '../src/company/canvas/canvasModel.js';
import { parseCanvasPrefs } from '../src/company/canvas/canvasPrefs.js';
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
  it('fill the shape of a window, so the first look can be close', () => {
    const many = ['a', 'b', 'c', 'd', 'e'].map((key) => lead(key));
    const { width, height } = layoutTiles([
      {
        ...scene[0],
        items: [lead('head', [lead('big', [job('x'), job('y'), job('z')]), ...many])],
      },
    ]);
    expect(Math.min(1840 / width, 900 / height)).toBeGreaterThan(0.62);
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

  it('TC-GRID-01 stand in straight columns and rows, whatever is in the frames', () => {
    const many = ['a', 'b', 'c', 'd', 'e', 'f'].map((key) => lead(key));
    const mixed = layoutTiles([
      { ...scene[0], items: [lead('head', [lead('big', [job('x')]), ...many])] },
    ]);
    const boxes = mixed.frames.map((one) => one.box);
    const left = Math.min(...boxes.map((one) => one.x));
    const step = 520;
    for (const one of boxes) expect((one.x - left) % step).toBe(0);
    const [big, a] = boxes;
    expect(a.y).toBe(big.y);
  });

  it('TC-BIG-01 stand as wide as the window allows, so that each is seen large', () => {
    const rest = ['a', 'b', 'c', 'd', 'e', 'f', 'g'].map((key) => lead(key));
    const sales = lead('sales', [{ ...lead('two'), peer: true }]);
    const { width, height } = layoutTiles([
      { ...scene[0], items: [lead('head', [sales, ...rest])] },
    ]);
    expect(Math.min(1840 / width, 850 / height)).toBeGreaterThan(0.68);
  });

  it('TC-PEER-01 have the other sessions of a project beside its conductor, without a wire', () => {
    const peer = { ...lead('two'), peer: true };
    const { items, frames, edges } = layoutTiles([
      { ...scene[0], items: [lead('head', [lead('one', [job('w'), peer]), lead('b')])] },
    ]);
    const [one, two] = [items.get('one')!, items.get('two')!];
    expect(two.y).toBe(one.y);
    expect(two.x).toBeGreaterThan(one.x + one.width);
    expect(items.get('w')!.y).toBeGreaterThan(one.y + one.height);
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
  it('TC-DROP-01 change places where they are dropped, and all is in order again', () => {
    const far = (from: Box, to: Box) => ({ ...STILL, dx: to.x - from.x, dy: to.y - from.y });
    const [shop, , idle] = layout.frames.map((one) => one.box);
    const order = dropped(layout, {}, frameKey('idle'), far(idle, shop));
    const now = layoutTiles(scene, order);
    expect(now.frames.map((one) => one.lead)).toEqual(['idle', 'shop', 'cup']);
    // One that came later stands last.
    const more = [
      { ...scene[0], items: [lead('head', [lead('new'), ...scene[0].items[0].children])] },
    ];
    expect(
      layoutTiles(more, order)
        .frames.map((one) => one.lead)
        .at(-1),
    ).toBe('new');
    const workers = layoutTiles(scene, dropped(layout, {}, 's3', far(box('s3'), box('s1')))).items;
    expect(workers.get('s3')).toEqual(box('s1'));
    // Let go near its own place, nothing is remembered.
    expect(dropped(layout, {}, 's1', { ...STILL, dx: 20 })).toEqual({});
    expect(dropped(layout, {}, 'head', { ...STILL, dx: 900 })).toEqual({});
  });
  it('keep their sizes, and a broken memory is let go', () => {
    const at = { dw: 1, dh: 2, rank: 3 };
    const kept = parseCanvasPrefs(JSON.stringify({ moved: { a: at, b: { dw: 'x' } } }));
    expect(kept.moved).toEqual({ a: at });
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
      cmd(conductor({ role: 'worker', parent: 'o9', screen: true }), true),
    ];
    for (const one of drawn) expect(one).not.toContain('cmd của');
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
    const at = ['Xem repo', '● git status', 'sạch', 'Repo sạch', 'Đang làm…'].map((said) =>
      html.indexOf(said),
    );
    expect(at).not.toContain(-1);
    expect(at).toEqual([...at].sort((a, b) => a - b));
    expect(html).toContain('23k token');
    expect(show(conductor())).not.toContain('Đang làm…');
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
  it('takes no words on a shared link', () => {
    expect(show(conductor(), undefined, true)).not.toContain('<input');
  });
});
