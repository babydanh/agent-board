import { readFileSync } from 'node:fs';

import { createElement, isValidElement, type ReactElement, type ReactNode } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';

import type { Orchestra, OrchestraDeskItem } from '../../core/src/orchestra.js';
import { CanvasRail, type CanvasView } from '../src/company/canvas/CanvasRail.js';
import { DeskItem } from '../src/company/canvas/DeskItem.js';
import { DeskPage } from '../src/company/canvas/DeskPage.js';
import { Desk, EMPTY_DRAFT } from '../src/company/canvas/deskQueue.js';
import { keyUnderDesk, leavesDesk } from '../src/company/canvas/leaveDesk.js';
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
    { value: 'Đỏ', label: 'Đỏ (đề xuất)' },
    { value: 'Xanh', label: 'Xanh' },
  ],
  multi: false,
  ...over,
});
const conductor = (over: Partial<Orchestra> = {}): Orchestra => ({
  id: 'o1',
  name: 'Shop',
  folder: '/w/shop',
  look: 0,
  state: 'idle',
  jobs: [],
  chat: [],
  ...over,
});

function open(items: OrchestraDeskItem[], conductors: Orchestra[] = []) {
  const { client, last } = connect(conductors);
  const desk = new Desk(client);
  const push = (next: OrchestraDeskItem[]) => desk.push(next, conductors);
  push(items);
  const settle = async (at: number, refusal?: string) => {
    const { commandId } = last().messages()[at] as unknown as { commandId: string };
    last().receive(
      refusal === undefined
        ? { type: 'ack', commandId }
        : { type: 'refused', commandId, message: refusal },
    );
    await new Promise((resolve) => setTimeout(resolve));
  };
  return { desk, push, settle };
}
const drawPage = (desk: Desk, orchestras: Orchestra[] = []) =>
  renderToStaticMarkup(
    createElement(DeskPage, {
      desk,
      orchestras,
      loaded: true,
      trouble: '',
      beside: false,
      onClose: () => {},
      onReasons: () => {},
    }),
  );

describe('TC-DESK-13 what opens a panel leaves the whole-page desk', () => {
  /** Presses a button of the rail by its name; the rail has no hooks, so it is called as it is. */
  function press(label: string, over: object = {}, open = false, view: CanvasView = 'desk') {
    const did = {
      onView: vi.fn(),
      onToggle: vi.fn(),
      toggleSidebar: vi.fn(),
      toggleFiles: vi.fn(),
      selectPage: vi.fn(),
    };
    const shell = {
      activePage: 'board',
      redGuardCount: 0,
      opened: null,
      sidebarCollapsed: true,
      navItems: [],
      ...did,
      ...over,
    } as unknown as BoardShellModel;
    const nothing = () => {};
    const conductors = {
      open,
      desk: 1,
      onTrace: nothing,
      onToggle: did.onToggle,
      onSettings: nothing,
    };
    const find = (node: ReactNode): ReactElement<{ onClick: () => void }> | undefined => {
      if (Array.isArray(node)) return node.map(find).find(Boolean);
      if (!isValidElement<{ children?: ReactNode; onClick: () => void }>(node)) return undefined;
      return node.key === label ? node : find(node.props.children);
    };
    find(CanvasRail({ shell, view, onView: did.onView, conductors }))!.props.onClick();
    return did;
  }

  it('from the rail, and opens it', () => {
    for (const [label, opens] of [
      ['Nhạc trưởng', 'onToggle'],
      ['Danh sách phiên', 'toggleSidebar'],
      ['Tệp', 'toggleFiles'],
    ] as const) {
      const did = press(label);
      expect(did.onView, label).toHaveBeenCalledWith('canvas');
      expect(did[opens], label).toHaveBeenCalledOnce();
    }
  });

  it('does not close what was open out of sight', () => {
    const over = { sidebarCollapsed: false, opened: { kind: 'files' } };
    for (const [label, opens] of [
      ['Nhạc trưởng', 'onToggle'],
      ['Danh sách phiên', 'toggleSidebar'],
      ['Tệp', 'toggleFiles'],
    ] as const) {
      expect(press(label, over, true)[opens], label).not.toHaveBeenCalled();
      expect(press(label, over, true, 'canvas')[opens], label).toHaveBeenCalledOnce();
    }
  });

  it('also from another page, where the desk would come back', () => {
    const did = press('Nhạc trưởng', { activePage: 'usage' });
    expect(did.onView).toHaveBeenCalledWith('canvas');
    expect(did.selectPage).toHaveBeenCalledWith('board');
  });

  it('TC-FACTORY-21 the rail names the factory first, then the terminals', () => {
    const shell = { activePage: 'board', navItems: [], redGuardCount: 0, opened: null };
    const draw = (conductors: object | null) =>
      renderToStaticMarkup(
        createElement(CanvasRail, {
          shell: shell as unknown as BoardShellModel,
          view: 'factory',
          onView: () => {},
          conductors: conductors as Parameters<typeof CanvasRail>[0]['conductors'],
        }),
      );
    const names = (html: string) =>
      [...html.matchAll(/aria-label="([^"]+)"/g)].map((one) => one[1]);
    const html = draw({ open: false, desk: 0, onTrace: vi.fn(), onToggle: vi.fn() });
    expect(names(html).slice(1, 3)).toEqual(['Xưởng', 'Phiên']);
    expect(html).toMatch(/aria-label="Xưởng" aria-current="page"/);
    expect(html).not.toContain('Canvas');
    // Without conductors there is no work of theirs to show: the terminals are what is seen.
    const plain = draw(null);
    expect(names(plain)).not.toContain('Xưởng');
    expect(plain).toMatch(/aria-label="Phiên" aria-current="page"/);
  });

  it('from the search, but not for a window or a page of its own', () => {
    expect(leavesDesk({ kind: 'session', sessionId: 's' })).toBe(true);
    expect(leavesDesk({ kind: 'herdr', paneId: 'p' })).toBe(true);
    expect(leavesDesk({ kind: 'action', action: 'open-files' })).toBe(true);
    expect(leavesDesk({ kind: 'action', action: 'open-agents' })).toBe(true);
    expect(leavesDesk({ kind: 'action', action: 'show-shortcuts' })).toBe(false);
    expect(leavesDesk({ kind: 'action', action: 'open-usage' })).toBe(false);
  });

  it('with a shortcut, which does not close what was open out of sight either', () => {
    const none = { sidebarCollapsed: true, opened: null };
    expect(keyUnderDesk('board.sidebar', none)).toBe('opens');
    expect(keyUnderDesk('board.files', none)).toBe('opens');
    expect(keyUnderDesk('board.sidebar', { ...none, sidebarCollapsed: false })).toBe('open');
    expect(keyUnderDesk('board.files', { ...none, opened: { kind: 'files' } })).toBe('open');
    expect(keyUnderDesk('board.palette', none)).toBeUndefined();
    expect(keyUnderDesk(null, none)).toBeUndefined();
  });
});

describe('TC-DESK-14 the item typed in goes by itself', () => {
  const later = () => Date.now() + 60_000;

  it('takes no key until the user picks or changes something, and says why', () => {
    const { desk, push } = open([item('a'), item('b', { kind: 'permission' }), item('c')]);
    push([item('b', { kind: 'permission' }), item('c')]);
    desk.hold();
    expect(desk.isUnread(later())).toBe(true);
    expect(drawPage(desk)).toMatch(/role="status"[^>]*>Mục bạn đang gõ không còn chờ/);
    desk.show('b');
    expect(desk.isUnread(later())).toBe(false);
    expect(drawPage(desk)).not.toContain('Mục bạn đang gõ');
    push([item('c')]);
    desk.hold();
    desk.release();
    expect(desk.isUnread(later())).toBe(false);
  });

  it('stays quiet when the user answered it', async () => {
    const { desk, settle } = open([item('a'), item('b')]);
    desk.edit({ other: true, own: 'Vàng' });
    void desk.send();
    await settle(0);
    desk.hold();
    expect(desk.getState().shown).toBe('b');
    expect(desk.isUnread(later())).toBe(false);
  });

  it('stays quiet when the list without it comes before the answer to the answer', () => {
    const { desk, push } = open([item('a'), item('b')]);
    desk.edit({ other: true, own: 'Vàng' });
    void desk.send();
    push([item('b')]);
    desk.hold();
    expect(desk.isUnread(later())).toBe(false);
  });
});

describe('TC-DESK-15 the field to ask back', () => {
  it('does not take the keyboard by being drawn', () => {
    const { desk } = open([item('a')]);
    const draft = { ...EMPTY_DRAFT, back: 'Đỏ nào?' };
    const html = renderToStaticMarkup(
      createElement(DeskItem, { desk, entry: item('a'), draft, now: 0, look: { hue: 1 } }),
    );
    expect(html).toContain('name="back"');
    expect(html).not.toMatch(/autofocus/i);
  });
});

describe('TC-DESK-16 the choices of a plan', () => {
  const planned = conductor({
    plan: { planId: 'p1', parts: [{ jobId: 'j1', title: 'Giỏ', task: 'Sửa', after: [] }] },
  } as unknown as Partial<Orchestra>);
  const plan = item('p', { kind: 'plan', planId: 'p1', options: [] });

  it('are still there after another item was looked at, and go with the plan', () => {
    const { desk, push } = open([plan, item('z', { since: 2000 })], [planned]);
    desk.keepPlan('p1', { machines: {}, models: { j1: 'haiku' } });
    desk.show('z');
    desk.show('p');
    expect(drawPage(desk, [planned])).toMatch(/<option value="haiku" selected=""/);
    push([item('z')]);
    push([plan, item('z')]);
    expect(desk.planOf('p1')).toBeUndefined();
  });
});

describe('TC-DESK-17 the item looked at becomes one with an equal one', () => {
  const twin = (id: string, since: number) => item(id, { text: 'Tên nào?', since });

  it('stays in sight, with what was typed', () => {
    const { desk, push } = open([twin('b', 50), item('c', { since: 60 })]);
    desk.edit({ other: true, own: 'Vàng' });
    push([twin('a', 10), twin('b', 50), item('c', { since: 60 })]);
    const { shown, drafts } = desk.getState();
    expect(shown).toBe('a');
    expect(drafts['a']).toMatchObject({ other: true, own: 'Vàng' });
  });

  it('does not write over what was typed there', () => {
    const { desk, push } = open([item('a', { since: 10 }), twin('b', 50)]);
    desk.edit({ other: true, own: 'cũ' });
    desk.show('b');
    desk.edit({ other: true, own: 'mới' });
    push([twin('a', 10), twin('b', 50)]);
    expect(desk.getState().shown).toBe('a');
    expect(desk.getState().drafts['a'].own).toBe('cũ');
  });

  it('is not left busy by an answer on its way', async () => {
    const { desk, push, settle } = open([twin('b', 50)]);
    desk.choose('Đỏ');
    void desk.send();
    push([twin('a', 10), twin('b', 50)]);
    await settle(0);
    expect(desk.getState().drafts['a'].busy).toBe(false);
  });
});

describe('TC-DESK-18 the suggested answers that do not get through', () => {
  it('are counted and said until the user goes on', async () => {
    const { desk, settle } = open([item('a'), item('b')]);
    const [a, b] = desk.getState().entries;
    const sent = desk.sendSuggested([
      { entry: a, value: 'Đỏ' },
      { entry: b, value: 'Đỏ' },
    ]);
    await settle(0);
    await settle(1, 'Mất kết nối');
    await sent;
    expect(drawPage(desk)).toMatch(/role="alert"[^>]*>1 câu chưa gửi được/);
    desk.show('b');
    expect(drawPage(desk)).not.toContain('chưa gửi được');
  });
});

describe('TC-DESK-19 desk.css', () => {
  it('names no family in a font shorthand that a browser would drop', () => {
    const css = readFileSync(new URL('../src/company/canvas/desk.css', import.meta.url), 'utf8');
    expect(css).not.toMatch(/font:\s*[^;]+\sinherit;/);
  });

  it('TC-DESK-20 has a second column only beside a queue: one item alone takes all the room', () => {
    const css = readFileSync(new URL('../src/company/canvas/desk.css', import.meta.url), 'utf8');
    const rules = [...css.matchAll(/(\.cv-desk-body(?::has\([^{}]*\))?) \{([^{}]*)\}/g)];
    const wide = rules.filter(([, , body]) =>
      /grid-template[^;]*px[^;]*minmax\(0, 1fr\)/.test(body),
    );
    expect(wide.length).toBeGreaterThan(0);
    for (const [, selector] of wide) expect(selector).toContain(':has(> nav)');
  });
});
