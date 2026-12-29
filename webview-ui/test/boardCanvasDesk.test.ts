import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type {
  Orchestra,
  OrchestraClientMessage,
  OrchestraDeskItem,
  OrchestraFeatureMessage,
} from '../../core/src/orchestra.js';
import { parseCanvasPrefs } from '../src/company/canvas/canvasPrefs.js';
import { CanvasRail } from '../src/company/canvas/CanvasRail.js';
import { DeskFrame } from '../src/company/canvas/DeskFrame.js';
import { DeskItem } from '../src/company/canvas/DeskItem.js';
import { DeskPage, SuggestedCheck } from '../src/company/canvas/DeskPage.js';
import {
  Desk,
  deskCount,
  deskEntries,
  deskGroups,
  EMPTY_DRAFT,
  keyChoice,
  nextOf,
  pageHref,
} from '../src/company/canvas/deskQueue.js';
import type { BoardShellModel } from '../src/company/components/useBoardShell.js';
import { connect } from './orchestra/support.js';

const item = (id: string, over: Partial<OrchestraDeskItem> = {}): OrchestraDeskItem => ({
  id,
  kind: 'question',
  owner: 'o1',
  who: 'Shop',
  project: 'Shop',
  since: 1000,
  text: `Câu ${id}?`,
  options: [
    { value: 'Đỏ', label: 'Đỏ (đề xuất)', hint: 'nổi nhất' },
    { value: 'Xanh', label: 'Xanh' },
  ],
  multi: false,
  ...over,
});
const conductor = (id: string, over: Partial<Orchestra> = {}): Orchestra => ({
  id,
  name: id,
  folder: `/w/${id}`,
  look: 0,
  state: 'idle',
  jobs: [],
  chat: [],
  ...over,
});
const ids = (list: readonly { id: string }[]) => list.map((one) => one.id);
const key = (name: string, over = {}) => ({
  key: name,
  altKey: false,
  ctrlKey: false,
  metaKey: false,
  repeat: false,
  target: { tagName: 'SECTION' },
  ...over,
});

describe('TC-DESK-01 the order of the queue', () => {
  const list = deskEntries(
    [
      item('late', { since: 1, later: true }),
      item('b2', { project: 'Bot', since: 30 }),
      item('s1', { since: 20 }),
      item('b1', { project: 'Bot', since: 10 }),
    ],
    [],
  );

  it('keeps a project together, the oldest first, and what was put off at the end', () => {
    expect(ids(list)).toEqual(['b1', 'b2', 's1', 'late']);
    expect(deskGroups(list).map((group) => [group.title, ids(group.items)])).toEqual([
      ['Bot', ['b1', 'b2']],
      ['Shop', ['s1']],
      ['Để sau', ['late']],
    ]);
  });

  it('goes to the next one still there, and round to the start', () => {
    expect(nextOf(list, 'b1')).toBe('b2');
    expect(nextOf(list, 'late')).toBe('b1');
    expect(nextOf(list, 'b1', [list[2]])).toBe('s1');
    expect(nextOf([list[0]], 'b1')).toBeUndefined();
  });

  it('counts what waits for the user, not what waits for the asker', () => {
    const asked = item('x', { askedBack: { at: 1, text: 'Sao?' } });
    expect(deskCount([...list, asked])).toBe(4);
  });
});

describe('TC-DESK-02 the keys', () => {
  const one = item('a');

  it('chooses by number and sends with Enter', () => {
    expect(keyChoice(key('2'), one)).toEqual({ choose: 'Xanh' });
    expect(keyChoice(key('3'), one)).toBeUndefined();
    expect(keyChoice(key('0'), one)).toBeUndefined();
    expect(keyChoice(key('Enter'), one)).toEqual({ send: true });
  });

  it('leaves typing, buttons, shortcuts and a held key alone', () => {
    const typed = { target: { tagName: 'INPUT', type: 'text' } };
    expect(keyChoice(key('1', typed), one)).toBeUndefined();
    expect(keyChoice(key('Enter', typed), one)).toBeUndefined();
    expect(keyChoice(key('1', { target: { tagName: 'TEXTAREA' } }), one)).toBeUndefined();
    expect(keyChoice(key('Enter', { target: { tagName: 'BUTTON' } }), one)).toBeUndefined();
    expect(keyChoice(key('1', { ctrlKey: true }), one)).toBeUndefined();
    expect(keyChoice(key('Enter', { repeat: true }), one)).toBeUndefined();
    const radio = { target: { tagName: 'INPUT', type: 'radio' } };
    expect(keyChoice(key('Enter', radio), one)).toEqual({ send: true });
  });

  it('presses nothing on a plan: its own buttons say what runs where', () => {
    const plan = item('p', { kind: 'plan', planId: 'p1' });
    expect(keyChoice(key('1'), plan)).toBeUndefined();
    expect(keyChoice(key('Enter'), plan)).toBeUndefined();
  });
});

describe('TC-DESK-22 a page that comes while the app is open', () => {
  const page = (id: string, file: string, over = {}) =>
    item(id, {
      kind: 'page',
      options: [],
      page: { title: file, url: `/orchestra-page/${id}/${file}` },
      ...over,
    });
  it('is shown at once, but not those that waited from the start', () => {
    const { desk, push } = open([item('q'), page('a', 'a.html')]);
    expect(desk.getFresh()).toBe(0);
    push([item('q'), page('a', 'a.html'), page('b', 'b.html')]);
    expect([desk.getFresh(), desk.getShown()]).toEqual([1, 'b']);
    // The same list again, or one that was cut off for a moment, opens nothing.
    push([]);
    push([item('q'), page('a', 'a.html'), page('b', 'b.html')]);
    expect(desk.getFresh()).toBe(1);
  });
  it('does not count what waits before the list has come as the start', () => {
    const desk = new Desk(connect([]).client);
    desk.push([], [], false);
    desk.push([page('a', 'a.html')], []);
    expect(desk.getFresh()).toBe(0);
  });
  it('leaves what the user is typing at the desk in its place', () => {
    const { desk, push } = open([item('q')]);
    desk.edit({ own: 'đang gõ', other: true });
    push([item('q'), page('a', 'a.html')]);
    expect([desk.getFresh(), desk.getShown()]).toEqual([0, 'q']);
  });
  it('told by the conductor and its worker is loaded once', () => {
    const { desk, push } = open([]);
    push([page('a', 'x.html')]);
    push([page('a', 'x.html'), page('b', 'x.html', { owner: 'o2' })]);
    expect([desk.getFresh(), desk.getShown()]).toEqual([1, 'a']);
  });
});

/** A desk on a socket the test answers by hand. */
function open(items: OrchestraDeskItem[], conductors: Orchestra[] = []) {
  const { client, last } = connect(conductors);
  const desk = new Desk(client);
  const push = (next: OrchestraDeskItem[]) => desk.push(next, conductors);
  push(items);
  type Sent = (OrchestraClientMessage | OrchestraFeatureMessage) & { commandId: string };
  const sent = () => last().messages() as Sent[];
  const said = () => sent().map((one) => [one.type, 'params' in one ? one.params : undefined]);
  const settle = async (at: number, refusal?: string) => {
    const { commandId } = sent()[at];
    last().receive(
      refusal === undefined
        ? { type: 'ack', commandId }
        : { type: 'refused', commandId, message: refusal },
    );
    await new Promise((resolve) => setTimeout(resolve));
  };
  return { desk, push, sent, said, settle };
}

describe('TC-DESK-03 answering', () => {
  it('sends only that answer and shows the next', async () => {
    const { desk, said, settle } = open([item('a'), item('b'), item('c')]);
    desk.choose('Xanh');
    void desk.send();
    expect(said()).toEqual([['desk.answer', { id: 'a', values: ['Xanh'] }]]);
    expect(desk.getState().shown).toBe('a');
    await settle(0);
    expect(desk.getState().shown).toBe('b');
    expect(ids(desk.getState().entries)).toEqual(['b', 'c']);
  });

  it('takes no key for an item that came in place of another before it can be read', () => {
    const { desk, push } = open([item('a'), item('b'), item('c')]);
    expect(desk.isUnread()).toBe(false);
    push([item('b', { kind: 'permission' }), item('c')]);
    expect(desk.getState().shown).toBe('b');
    expect(desk.isUnread()).toBe(true);
    expect(desk.isUnread(Date.now() + 1000)).toBe(false);
    // What the user goes to is theirs at once.
    desk.show('c');
    expect(desk.isUnread()).toBe(false);
  });

  it('neither skips nor answers another one on a double press', async () => {
    const { desk, sent, settle } = open([item('a'), item('b'), item('c')]);
    desk.choose('Đỏ');
    void desk.send();
    void desk.send();
    expect(sent()).toHaveLength(1);
    await settle(0);
    void desk.send();
    expect(sent()).toHaveLength(1);
    expect(desk.getState().shown).toBe('b');
  });

  it('sends nothing for a permission before a choice is made', () => {
    const { desk, sent } = open([item('a', { kind: 'permission' })]);
    void desk.send();
    expect(sent()).toHaveLength(0);
  });

  it('sends the own words, and several choices where several are asked for', () => {
    const own = open([item('a')]);
    own.desk.choose('Đỏ');
    own.desk.edit({ other: true, own: '  Vàng ' });
    void own.desk.send();
    expect(own.said()).toEqual([['desk.answer', { id: 'a', values: ['Vàng'] }]]);
    const many = open([item('a', { multi: true })]);
    many.desk.choose('Đỏ');
    many.desk.choose('Xanh');
    many.desk.choose('Đỏ');
    many.desk.edit({ other: true, own: 'Vàng' });
    void many.desk.send();
    expect(many.said()).toEqual([['desk.answer', { id: 'a', values: ['Xanh', 'Vàng'] }]]);
  });

  it('keeps the item and what was typed when it is refused, with the reason', async () => {
    const { desk, settle } = open([item('a'), item('b')]);
    desk.edit({ other: true, own: 'Vàng' });
    void desk.send();
    await settle(0, 'Chưa gửi được');
    const { shown, drafts } = desk.getState();
    expect(shown).toBe('a');
    expect(drafts['a']).toMatchObject({ own: 'Vàng', busy: false, error: 'Chưa gửi được' });
  });

  it('shows an answered item again only if the server still has it', async () => {
    const { desk, push, settle } = open([item('a'), item('b')]);
    desk.choose('Đỏ');
    void desk.send();
    await settle(0);
    push([item('a'), item('b')]);
    expect(ids(desk.getState().entries)).toEqual(['a', 'b']);
    expect(desk.getState().shown).toBe('b');
  });
});

describe('TC-DESK-04 an item answered elsewhere', () => {
  it('gives way to the next, which gets nothing of what was typed for it', () => {
    const { desk, push, sent } = open([item('a'), item('b'), item('c')]);
    desk.show('b');
    desk.edit({ other: true, own: 'cho câu b' });
    push([item('a'), item('c')]);
    expect(desk.getState().shown).toBe('c');
    void desk.send();
    expect(sent()).toHaveLength(0);
    expect(desk.getState().drafts).toEqual({});
  });

  it('stays on the shown one when others arrive before it', () => {
    const { desk, push } = open([item('b', { since: 50 })]);
    push([item('a', { since: 1 }), item('b', { since: 50 })]);
    expect(desk.getState().shown).toBe('b');
  });
});

describe('TC-DESK-05 asking back and putting off', () => {
  it('asks back and keeps the item, with what was asked', async () => {
    const { desk, push, said, settle } = open([item('a'), item('b')]);
    desk.edit({ back: ' Đỏ nào? ' });
    void desk.askBack();
    expect(said()).toEqual([['desk.back', { id: 'a', text: 'Đỏ nào?' }]]);
    await settle(0);
    push([item('a', { askedBack: { at: 1, text: 'Đỏ nào?' } }), item('b')]);
    expect(desk.getState().shown).toBe('a');
    expect(desk.getState().drafts['a'].back).toBeUndefined();
  });

  it('keeps the question asked back when it is refused', async () => {
    const { desk, settle } = open([item('a')]);
    desk.edit({ back: 'Đỏ nào?' });
    void desk.askBack();
    await settle(0, 'Mất kết nối');
    expect(desk.getState().drafts['a']).toMatchObject({ back: 'Đỏ nào?', error: 'Mất kết nối' });
  });

  it('puts off and shows the next, also when the push comes before the ack', async () => {
    const { desk, push, said, settle } = open([item('a'), item('b'), item('c')]);
    void desk.putOff(true);
    expect(said()).toEqual([['desk.later', { id: 'a', on: true }]]);
    push([item('b'), item('c'), item('a', { later: true })]);
    await settle(0);
    expect(desk.getState().shown).toBe('b');
  });
});

describe('TC-DESK-06 one question asked twice', () => {
  const twins = [item('a', { text: 'Tên nào?' }), item('b', { text: 'Tên nào?', who: 'Web' })];

  it('is one item, and its answer goes to both', async () => {
    const { desk, said, settle } = open(twins);
    expect(ids(desk.getState().entries)).toEqual(['a']);
    desk.choose('Đỏ');
    void desk.send();
    expect(said().map(([, params]) => params)).toEqual([
      { id: 'a', values: ['Đỏ'] },
      { id: 'b', values: ['Đỏ'] },
    ]);
    await settle(0);
    await settle(1, 'Không tới');
    expect(desk.getState().shown).toBe('b');
    expect(desk.getState().drafts['b']).toMatchObject({ chosen: ['Đỏ'], error: 'Không tới' });
  });
});

describe('TC-DESK-07 the suggested answers', () => {
  const plain = conductor('o1', {
    ask: { id: 'x', kind: 'question', text: 'Câu a?', options: [], multi: false, plain: true },
  });

  it('takes only what the conductor marked as plain, and sends what was read', () => {
    const { desk, said } = open([item('a'), item('b')], [plain]);
    const read = desk.suggested();
    expect(read.map((one) => [one.entry.id, one.value])).toEqual([['a', 'Đỏ']]);
    desk.sendSuggested(read);
    expect(said()).toEqual([['desk.answer', { id: 'a', values: ['Đỏ'] }]]);
  });

  it('shows every answer before it is sent', () => {
    const { desk } = open([item('a')], [plain]);
    const html = renderToStaticMarkup(
      createElement(SuggestedCheck, {
        answers: desk.suggested(),
        onSend: () => {},
        onCancel: () => {},
      }),
    );
    for (const word of ['Shop', 'Câu a?', 'Đỏ', 'nổi nhất', 'Gửi các câu này', 'Thôi'])
      expect(html).toContain(word);
  });
});

describe('TC-DESK-08 a branch that waits to be pushed', () => {
  const bot = conductor('q', {
    name: 'Bot',
    jobs: [{ id: 'j1', title: 'Giá', after: [], state: 'wait', tail: [], consent: 'orch/a' }],
  });

  it('is an item of the same queue, allowed or stopped there', () => {
    const allow = open([item('a')], [bot]);
    const push = allow.desk.getState().entries.find((one) => one.push)!;
    expect([push.project, push.who, push.detail]).toEqual(['Bot', 'Giá', 'orch/a']);
    allow.desk.show(push.id);
    allow.desk.choose('allow');
    void allow.desk.send();
    expect(allow.said()).toEqual([['route.allow', { id: 'q', jobId: 'j1', branch: 'orch/a' }]]);
    const stop = open([], [bot]);
    stop.desk.choose('stop');
    void stop.desk.send();
    expect(stop.sent()[0]).toMatchObject({ type: 'stop', id: 'q', jobId: 'j1' });
  });
});

const draw = (over: Partial<OrchestraDeskItem>, draft = {}) =>
  renderToStaticMarkup(
    createElement(DeskItem, {
      entry: item('a', over),
      draft: { ...EMPTY_DRAFT, ...draft },
      now: 61_000,
      look: { hue: 1 },
      desk: open([item('a', over)]).desk,
    }),
  );

describe('TC-DESK-09 one item, large', () => {
  it('has everything needed to decide', () => {
    const html = draw({ project: 'Cửa hàng', who: 'Backend', detail: 'Nút mua' });
    for (const word of [
      ...['Cửa hàng', 'Backend', '1 phút', 'Câu a?', 'Nút mua', 'Đỏ', 'đề xuất', 'nổi nhất'],
      ...['Khác', 'Gửi', 'Hỏi lại', 'Để sau', 'type="radio"'],
    ])
      expect(html).toContain(word);
  });

  it('folds what was said around it, so the question and its choices come first', () => {
    const long = 'Nút mua nằm dưới. '.repeat(20);
    for (const html of [draw({ kind: 'choice', detail: 'Nút mua' }), draw({ detail: long })])
      expect(html).toMatch(
        /<details class="cv-desk-around"><summary>Bối cảnh<\/summary>.*Nút mua/s,
      );
    expect(draw({ detail: 'Nút mua' })).not.toContain('<details');
    // What it would run is never out of sight.
    expect(draw({ kind: 'permission', detail: long })).not.toContain('<details');
  });

  it('shows the command of a permission, and no box for own words', () => {
    const html = draw({ kind: 'permission', detail: 'gh release create v1' });
    expect(html).toMatch(/<pre[^>]*>gh release create v1/);
    expect(html).not.toContain('Khác');
  });

  it('takes several where several are asked for', () => {
    expect(draw({ multi: true })).toContain('type="checkbox"');
  });

  it('says what was asked back, and why something was refused', () => {
    const html = draw({ askedBack: { at: 1, text: 'Đỏ nào?' } }, { error: 'Mất kết nối' });
    expect(html).toContain('Đang trả lời bạn: Đỏ nào?');
    expect(html).toMatch(/role="alert"[^>]*>Mất kết nối/);
  });
});

describe('TC-DESK-10 a page a program made', () => {
  const page = { title: 'So sánh', url: '/orchestra-page/k3y/so-sanh.html' };

  it('gets a frame that may run scripts and nothing else', () => {
    const html = renderToStaticMarkup(createElement(DeskFrame, { page }));
    expect(html).toContain('sandbox="allow-scripts"');
    expect(html).toMatch(/referrerpolicy="no-referrer"/i);
    expect(html).toContain('title="So sánh"');
    // Alone in a tab it would be free to go elsewhere.
    expect(html).toContain(`href="${page.url.replace('/orchestra-page/', '/orchestra-view/')}"`);
    expect(html).toMatch(/<a [^>]*target="_blank"[^>]*rel="noopener noreferrer"/);
    expect(draw({ kind: 'page', page })).toContain('<iframe');
  });

  it('is not shown from any other address', () => {
    expect(pageHref(page.url)).toBe(page.url);
    for (const url of [
      ...['https://evil.test/orchestra-page/a', '//evil.test/orchestra-page/a', 'javascript:1'],
      ...['/orchestra-page/../api', '/orchestra-page/%2e%2e/api', '/orchestra-page/..\\api'],
      ...['/api', 'orchestra-page/a', ''],
    ]) {
      expect(pageHref(url), url).toBeUndefined();
      const html = renderToStaticMarkup(createElement(DeskFrame, { page: { ...page, url } }));
      expect(html, url).not.toMatch(/<iframe|<a /);
    }
  });
});

const drawPage = (desk: Desk, over = {}) =>
  renderToStaticMarkup(
    createElement(DeskPage, {
      desk,
      orchestras: [],
      loaded: true,
      trouble: '',
      beside: false,
      onBeside: () => {},
      onClose: () => {},
      onReasons: () => {},
      ...over,
    }),
  );

describe('TC-DESK-11 its place in the app', () => {
  const shell = {
    activePage: 'board',
    redGuardCount: 0,
    opened: null,
    sidebarCollapsed: true,
    navItems: [],
  } as unknown as BoardShellModel;
  const rail = (desk: number | null) =>
    renderToStaticMarkup(
      createElement(CanvasRail, {
        shell,
        view: 'desk',
        onView: () => {},
        conductors: {
          open: false,
          desk,
          onTrace: () => {},
          onToggle: () => {},
          onSettings: () => {},
        },
      }),
    );

  it('stands in the bar with the count of what waits, and the trace beside it', () => {
    expect(rail(3)).toMatch(/aria-label="Bàn trả lời, 3 chờ bạn" aria-current="page"/);
    expect(rail(0)).toContain('aria-label="Bàn trả lời"');
    expect(rail(0)).toContain('aria-label="Vết"');
  });

  it('is not there on a shared link, nor is the page', () => {
    expect(rail(null)).not.toMatch(/Bàn trả lời|Vết/);
    const { client, last } = connect();
    last().open();
    last().receive({ type: 'snapshot', orchestras: [], readOnly: true });
    const desk = new Desk(client);
    desk.push([item('a')], []);
    expect(drawPage(desk)).toBe('');
  });

  it('remembers that it stays open beside the canvas', () => {
    expect(parseCanvasPrefs('{"desk":true}').desk).toBe(true);
    expect(parseCanvasPrefs('{}').desk).toBe(false);
    expect(parseCanvasPrefs('{"view":"desk"}').view).toBe('desk');
  });
});

describe('TC-DESK-12 the page', () => {
  it('lists the queue by project and draws one item', () => {
    const { desk } = open([item('a'), item('b', { project: 'Bot', since: 2000 })]);
    const html = drawPage(desk);
    expect(html).toMatch(/<h2>Shop<\/h2>.*<h2>Bot<\/h2>/s);
    expect(html).toMatch(/aria-current="true"[^>]*>.*Câu a\?/s);
    expect(html.match(/<form/g)).toHaveLength(1);
  });

  it('has no queue of one', () => {
    expect(drawPage(open([item('a')]).desk)).not.toContain('Hàng chờ');
  });

  it('says when nothing waits, when it still loads and when it cannot be read', () => {
    const { desk } = open([]);
    expect(drawPage(desk)).toContain('Không còn gì chờ bạn');
    expect(drawPage(desk, { loaded: false })).toContain('Đang mở…');
    expect(drawPage(desk, { loaded: false, trouble: 'Mất bàn' })).toMatch(
      /role="alert"[^>]*>Mất bàn/,
    );
  });
});
