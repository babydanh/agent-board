/** The canvas as it is drawn first, on a wide window and on a phone: what is folded, and its wires. */

import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it, vi } from 'vitest';

import type { Orchestra } from '../../core/src/orchestra.js';
import { BoardCanvas, type BoardCanvasProps } from '../src/company/canvas/BoardCanvas.js';
import { buildCanvas } from '../src/company/canvas/canvasModel.js';
import { emptyCompanyState } from '../src/company/companyState.js';
import { ClientContext } from '../src/orchestra/hooks.js';
import { connect } from './orchestra/support.js';

// There is no page here: a store is read as it stands.
vi.mock('react', async (original) => ({
  ...(await original<typeof import('react')>()),
  useSyncExternalStore: (_: unknown, get: () => unknown) => get(),
}));
afterEach(() => vi.unstubAllGlobals());

const one = (id: string, over: Partial<Orchestra> = {}): Orchestra => ({
  id,
  name: id,
  folder: `/w/${id}`,
  look: 0,
  state: 'idle',
  jobs: [],
  chat: [],
  ...over,
});
const worker = (id: string, over: Partial<Orchestra> = {}) =>
  one(id, { role: 'worker', parent: 'shop', ...over });
const orchestras = [
  one('head', { role: 'lead' }),
  one('shop', { parent: 'head' }),
  worker('busy', { state: 'running' }),
  worker('r1'),
  worker('r2'),
];

function draw(over: Partial<BoardCanvasProps> = {}, width = 1400): string {
  vi.stubGlobal('window', { innerWidth: width, setTimeout, clearTimeout });
  const state = emptyCompanyState();
  const groups = buildCanvas({
    state,
    nodes: [],
    conductors: orchestras,
    unfolded: new Set(),
    awake: new Set(),
    selection: { sessionId: null, paneId: null },
  } as unknown as Parameters<typeof buildCanvas>[0]);
  const props = {
    groups,
    state,
    nodes: [],
    cloud: false,
    targetPath: null,
    camera: null,
    unfolded: new Set<string>(),
    project: null,
    readOnly: false,
    moved: {},
    orchestras,
    ...over,
  } as unknown as BoardCanvasProps;
  const canvas = createElement(BoardCanvas, props);
  return renderToStaticMarkup(createElement(ClientContext, { value: connect([]).client }, canvas));
}
const has = (html: string, id: string) => html.includes(`data-key="conductor:${id}"`);

describe.each([
  ['a wide window', 1400],
  ['a phone', 390],
])('TC-REST-10 workers at rest on %s', (_, width) => {
  it('are one row until it is opened', () => {
    const folded = draw({}, width);
    expect(folded).toContain('2 thợ rảnh');
    expect([has(folded, 'busy'), has(folded, 'r1'), has(folded, 'r2')]).toEqual([
      true,
      false,
      false,
    ]);
    const open = draw({ unfolded: new Set(['conductor:shop:rest']) }, width);
    expect([has(open, 'r1'), has(open, 'r2')]).toEqual([true, true]);
  });
  it('are drawn when looked for or asked about, the others stay folded', () => {
    const finding = { key: 'conductor:r2', under: 'conductor:shop', round: 1 };
    const asked = [{ id: 'q', keys: ['conductor:r2', 'conductor:shop'] }];
    for (const html of [draw({ finding }, width), draw({ asked }, width)])
      expect([has(html, 'r1'), has(html, 'r2')]).toEqual([false, true]);
  });
  it('have one still line for each wire, and none to the row', () => {
    const html = draw({}, width);
    expect(html).toContain('data-wire="conductor:busy"');
    expect(html).not.toContain('data-wire="conductor:shop:rest"');
    expect(html).not.toContain('cv-edge-dash');
  });
});
