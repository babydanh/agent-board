import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { Orchestra } from '../../core/src/orchestra.js';
import { inOrder } from '../src/company/canvas/canvasItems.js';
import { conductorItem } from '../src/company/canvas/canvasModel.js';
import { FactoryPage } from '../src/company/canvas/FactoryPage.js';
import { calledOf } from '../src/company/canvas/knows.js';
import { LeadCard } from '../src/company/canvas/LeadCard.js';
import { RestRow } from '../src/company/canvas/RestRow.js';
import type { Given } from '../src/company/canvas/tasks.js';
import { Tile } from '../src/company/canvas/Tile.js';
import { ClientContext } from '../src/orchestra/hooks.js';
import { Panel } from '../src/orchestra/Panel.js';
import { connect, job } from './orchestra/support.js';

const KNOWS = 'Hợp đồng, quyền tệp';
const box = { x: 0, y: 0, width: 424, height: 160 };
const nothing = () => {};
const worker = (over: Partial<Orchestra> = {}): Orchestra => ({
  id: 'w1',
  name: 'Web',
  folder: '/w',
  look: 0,
  role: 'worker',
  parent: 'shop',
  state: 'idle',
  jobs: [],
  chat: [],
  ...over,
});

function tile(orchestra: Orchestra, given?: Given) {
  const props = {
    face: conductorItem(orchestra, null).face,
    orchestra,
    given,
    box,
    readOnly: false,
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
  };
  const { client } = connect([orchestra]);
  return renderToStaticMarkup(
    createElement(ClientContext, { value: client }, createElement(Tile, props)),
  );
}
const card = (orchestra: Orchestra, stands?: string) =>
  renderToStaticMarkup(
    createElement(LeadCard, {
      face: conductorItem(orchestra, null).face,
      stands,
      box,
      readOnly: false,
      onOpen: nothing,
      onHalt: nothing,
    }),
  );
const row = (crew: Orchestra[], open = false) =>
  renderToStaticMarkup(
    createElement(RestRow, { crew: crew.map(calledOf), open, lead: 'Shop', box, onPress: nothing }),
  );
function drawer(who: Orchestra) {
  const given = job('1', [], { to: who.id, state: 'done', startedAt: 1, endedAt: 2 });
  const orchestras: Orchestra[] = [
    { id: 'shop', name: 'Shop', folder: '/s', look: 0, state: 'idle', jobs: [given], chat: [] },
    who,
  ];
  const page = createElement(FactoryPage, {
    orchestras,
    entries: [],
    onAnswer: nothing,
    opened: { id: 'shop', jobId: '1' },
    onOpenPart: nothing,
    onSession: nothing,
    readOnly: false,
  });
  const { client } = connect(orchestras);
  return renderToStaticMarkup(createElement(ClientContext, { value: client }, page)).split(
    '<aside',
  )[1];
}

describe('TC-REUSE-05 what a worker knows', () => {
  it('goes beside its name; a name that says nothing makes way for it', () => {
    expect(calledOf(worker({ knows: ` ${KNOWS} ` }))).toEqual({ main: 'Web', aside: KNOWS });
    for (const name of ['general-purpose', 'General-purpose 2', 'worker', 'Thợ 3', 'agent'])
      expect(calledOf(worker({ name, knows: KNOWS })), name).toEqual({ main: KNOWS, aside: name });
    // Names that only begin like one do say something.
    expect(calledOf(worker({ name: 'Worker thanh toán', knows: KNOWS })).main).toBe(
      'Worker thanh toán',
    );
  });

  it('is nothing at all where it is not known, says the name again or is no worker', () => {
    for (const over of [{}, { knows: '  ' }, { knows: 'web' }, { knows: KNOWS, role: undefined }])
      expect(calledOf(worker(over)), JSON.stringify(over)).toEqual({ main: 'Web' });
    expect(calledOf(worker({ name: 'general-purpose' }))).toEqual({ main: 'general-purpose' });
    for (const html of [tile(worker()), card(worker()), row([worker()]), drawer(worker())])
      expect(html).not.toContain('cv-knows');
  });

  it('stands on the tile, whole under the pointer, with its state in words', () => {
    const html = tile(worker({ knows: KNOWS }));
    expect(html).toMatch(/<b[^>]*>Web<\/b><span class="cv-knows" title="Hợp đồng, quyền tệp">/);
    const bar = (one: Orchestra) => tile(one).split('</header>')[0];
    expect(bar(worker())).toMatch(/cv-tile-mark.*?Rảnh/s);
    expect(bar(worker({ state: 'running' }))).toMatch(/cv-tile-mark.*?Đang làm/s);
    expect(bar(worker({ state: 'asking' }))).toMatch(/cv-tile-mark.*?Chờ bạn/s);
    const plain = tile(worker({ name: 'general-purpose', knows: KNOWS }));
    expect(plain).toMatch(/<b[^>]*>Hợp đồng, quyền tệp<\/b><span[^>]*>general-purpose</);
  });

  it('stands on the card of a phone, with its state in words', () => {
    const html = card(worker({ knows: KNOWS }));
    expect(html).toMatch(/cv-name">Web<\/span><span class="cv-knows"[^>]*>Hợp đồng, quyền tệp</);
    expect(html).toContain(`aria-label="Web, ${KNOWS}, Thợ, rảnh`);
    expect(card(worker({ state: 'running' }))).toContain('>đang làm<');
    expect(card(worker({ state: 'asking' }))).toContain('>chờ bạn<');
    // One that waits for a place is not free, also when its program is off.
    expect(card(worker({ asleep: true, queued: true }))).not.toContain('rảnh');
  });

  it('is never called free with its program off while it works elsewhere or asks', () => {
    expect(card(worker({ asleep: true, state: 'running' }))).toContain('>đang làm<');
    expect(card(worker({ asleep: true, state: 'asking' }))).toContain('>chờ bạn<');
  });

  it('stands the same on the card, on the tile and for who listens', () => {
    const next = { next: job('2', [], { state: 'wait', to: 'w1' }) };
    expect(tile(worker(), next)).toContain('aria-label="Web, Chờ"');
    expect(card(worker(), 'Chờ')).toContain('<span class="cv-state">Chờ</span>');
  });

  it('names the buttons of a tile as the tile is named', () => {
    const html = tile(worker({ name: 'general-purpose', knows: KNOWS }));
    for (const does of ['Xoá', 'Chi tiết', 'Mở rộng'])
      expect(html).toContain(`aria-label="${does} ${KNOWS}"`);
  });

  it('is told by the row of those at rest, until they are drawn below it', () => {
    const crew = [
      worker({ knows: KNOWS }),
      worker({ id: 'w2', name: 'App' }),
      worker({ id: 'w3', name: 'general-purpose', knows: 'Giỏ hàng' }),
    ];
    const html = row(crew);
    expect(html).toContain('3 thợ rảnh');
    expect(html).toContain('Web: Hợp đồng, quyền tệp · Giỏ hàng');
    expect(html).not.toContain('App');
    expect(row(crew, true)).not.toContain('cv-knows');
  });

  it('comes to the row with each worker it stands for', () => {
    const shop = {
      ...conductorItem(worker({ id: 'shop', role: undefined }), null),
      children: [conductorItem(worker({ knows: KNOWS }), null)],
    };
    const found = inOrder([shop], new Set(['w1'])).find((one) => 'row' in one);
    expect(found).toMatchObject({ row: { crew: [{ main: 'Web', aside: KNOWS }] } });
  });

  it('stands whole in the drawer of a part, with what its worker does now', () => {
    const long = `${'Hợp đồng '.repeat(8)}cuối`;
    const html = drawer(worker({ knows: long }));
    expect(html).toMatch(/<dt>Thợ<\/dt><dd>.*Web.*cuối.*Rảnh.*?<\/dd>/s);
    expect(drawer(worker({ state: 'running' }))).toMatch(/<dt>Thợ<\/dt><dd>.*Đang làm.*?<\/dd>/s);
  });

  it('stands whole in the panel a tile opens', () => {
    const one = worker({ knows: KNOWS });
    const panel = (orchestra: Orchestra) =>
      renderToStaticMarkup(
        createElement(
          ClientContext,
          { value: connect([orchestra]).client },
          createElement(Panel, { orchestra, onOpen: nothing, onClose: nothing }),
        ),
      );
    expect(panel(one)).toMatch(/<h2[^>]*>Web<small[^>]*>Hợp đồng, quyền tệp<\/small><\/h2>/);
    expect(panel(worker())).toMatch(/<h2[^>]*>Web<\/h2>/);
  });
});
