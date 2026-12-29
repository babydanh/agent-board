import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { Orchestra } from '../../core/src/orchestra.js';
import type { LayoutItem } from '../src/company/canvas/canvasLayout.js';
import { conductorItem } from '../src/company/canvas/canvasModel.js';
import { CrewList } from '../src/company/canvas/CrewTidy.js';
import { removingOf } from '../src/company/canvas/removing.js';
import { atRest } from '../src/company/canvas/roles.js';
import { Tile } from '../src/company/canvas/Tile.js';
import { layoutTiles } from '../src/company/canvas/tileLayout.js';
import { ClientContext } from '../src/orchestra/hooks.js';
import { connect } from './orchestra/support.js';

const worker = (over: Partial<Orchestra> = {}): Orchestra => ({
  id: 'w1',
  name: 'Web',
  folder: '/w',
  look: 0,
  role: 'worker',
  parent: 'o1',
  state: 'idle',
  jobs: [],
  chat: [
    { id: 'c1', at: 1, kind: 'user', text: 'Sửa giỏ hàng' },
    { id: 'c2', at: 2, kind: 'text', text: 'Đã sửa, 12 test xanh' },
  ],
  ...over,
});
const ask = { id: 'a', kind: 'question' } as unknown as Orchestra['ask'];

function draw(orchestra: Orchestra, client = connect([orchestra]).client, readOnly = false) {
  const { face } = conductorItem(orchestra, null);
  const nothing = () => {};
  const tile = createElement(Tile, {
    face,
    orchestra,
    box: { x: 0, y: 0, width: 424, height: 160 },
    readOnly,
    folded: false,
    framed: false,
    live: false,
    follow: false,
    onLive: nothing,
    onWide: nothing,
    onFold: nothing,
    onOpen: nothing,
    onHalt: nothing,
    onToggle: nothing,
    onAct: () => Promise.resolve(''),
    onGrab: nothing,
  });
  return renderToStaticMarkup(createElement(ClientContext, { value: client }, tile));
}

describe('TC-CREW-01 a worker at rest', () => {
  it('is one that does nothing, waits for nothing and shows no cmd', () => {
    expect(atRest(worker())).toBe(true);
    for (const over of [
      { state: 'running' },
      { state: 'error', error: 'hỏng' },
      { ask },
      { screen: true },
      { queued: true },
      { role: undefined },
    ] as Partial<Orchestra>[])
      expect(atRest(worker(over)), JSON.stringify(over)).toBe(false);
  });

  it('stays as a low card with what it was asked and what it said', () => {
    const html = draw(worker());
    expect(html).toContain('data-rest="true"');
    expect(html).toContain('Sửa giỏ hàng');
    expect(html).toContain('12 test xanh');
    expect(html).toContain('Nhắn Web');
    const one = (key: string, over: Partial<LayoutItem> = {}): LayoutItem => ({
      key,
      size: 'lead',
      children: [],
      ...over,
    });
    const group = { id: 'g', strip: false };
    const kids = [one('rests', { rests: true }), one('works')];
    const { items } = layoutTiles([
      { ...group, items: [one('head', { children: [one('shop', { children: kids })] })] },
    ]);
    expect(items.get('rests')!.height).toBeLessThan(items.get('works')!.height);
  });
});

describe('TC-CREW-02 taking one away', () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());

  it('has its bin in sight, but not while it works, for a conductor or on a shared link', () => {
    expect(draw(worker())).toContain('aria-label="Xoá Web"');
    expect(draw(worker({ state: 'running' }))).not.toContain('aria-label="Xoá Web"');
    expect(draw(worker({ role: undefined }))).not.toContain('aria-label="Xoá Web"');
    expect(draw(worker(), undefined, true)).not.toContain('aria-label="Xoá Web"');
  });

  it('waits ten seconds and sends nothing after "Hoàn tác"', () => {
    const { client, last } = connect([worker()]);
    const removing = removingOf(client);
    removing.start('w1');
    expect(draw(worker(), client)).toContain('Hoàn tác');
    vi.advanceTimersByTime(9_900);
    expect(last().messages()).toEqual([]);
    removing.undo('w1');
    vi.advanceTimersByTime(20_000);
    expect(last().messages()).toEqual([]);
    expect(draw(worker(), client)).not.toContain('Hoàn tác');
  });

  it('removes it once when nobody takes it back, however often it was pressed', () => {
    const { client, last } = connect([worker()]);
    removingOf(client).start('w1');
    removingOf(client).start('w1');
    vi.advanceTimersByTime(30_000);
    expect(last().messages()).toMatchObject([{ type: 'remove', id: 'w1' }]);
  });

  it('keeps one that got work meanwhile, and says so', () => {
    const { client, last } = connect([worker()]);
    removingOf(client).start('w1');
    last().receive({ type: 'update', orchestra: worker({ state: 'running' }) });
    vi.advanceTimersByTime(10_000);
    expect(last().messages()).toEqual([]);
    expect(draw(worker({ state: 'running' }), client)).toContain('Vừa nhận việc');
  });

  it('says why the server refused', async () => {
    const { client, last } = connect([worker()]);
    removingOf(client).start('w1');
    vi.advanceTimersByTime(10_000);
    const [{ commandId }] = last().messages() as unknown as { commandId: string }[];
    last().receive({ type: 'refused', commandId, message: 'Đang tắt' });
    await vi.advanceTimersByTimeAsync(0);
    expect(draw(worker(), client)).toContain('Đang tắt');
  });
});

describe('TC-CREW-04 a wait that ends early or is looked at again', () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());

  it('ends when its cmd opens or it starts to work, even if both are over in time', () => {
    for (const [over, why] of [
      [{ screen: true }, 'Vừa mở cmd'],
      [{ state: 'running' }, 'Vừa nhận việc'],
    ] as const) {
      const { client, last } = connect([worker()]);
      removingOf(client).start('w1');
      last().receive({ type: 'update', orchestra: worker(over) });
      expect(draw(worker(), client)).toContain(why);
      last().receive({ type: 'update', orchestra: worker() });
      vi.advanceTimersByTime(20_000);
      expect(last().messages()).toEqual([]);
    }
  });

  it('goes on when its cmd was open before the press', () => {
    const { client, last } = connect([worker({ screen: true })]);
    removingOf(client).start('w1');
    last().receive({ type: 'update', orchestra: worker({ screen: true, name: 'Web 2' }) });
    vi.advanceTimersByTime(10_000);
    expect(last().messages()).toMatchObject([{ type: 'remove', id: 'w1' }]);
  });

  it('shows the bar where it was when it is drawn again', () => {
    const { client } = connect([worker()]);
    removingOf(client).start('w1');
    vi.advanceTimersByTime(4_000);
    expect(draw(worker(), client)).toContain('animation-delay:-4000ms');
  });

  it('is said to who does not see the bar', () => {
    const { client } = connect([worker()]);
    expect(draw(worker(), client)).toMatch(/role="status"[^>]*><\/span>/);
    removingOf(client).start('w1');
    expect(draw(worker(), client)).toMatch(/role="status"[^>]*>Sẽ xoá Web sau 10 giây/);
  });
});

describe('TC-CREW-03 "Dọn thợ đã xong"', () => {
  const show = (gone: { id: string; name: string }[]) =>
    renderToStaticMarkup(
      createElement(CrewList, {
        crew: { gone, kept: [{ id: 'w2', name: 'App', reason: '3 file chưa commit' }] },
        busy: false,
        onGo: () => {},
      }),
    );

  it('names who goes, and who stays with the reason', () => {
    const html = show([{ id: 'w1', name: 'Web' }]);
    expect(html).toContain('Web');
    expect(html).toContain('App');
    expect(html).toContain('3 file chưa commit');
    expect(html).toContain('Dọn thợ đã xong (1)');
    expect(html).not.toContain('disabled');
  });

  it('cannot be pressed when nobody is done', () => {
    expect(show([])).toContain('disabled=""');
  });
});
