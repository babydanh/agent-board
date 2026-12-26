import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { ProjectTreeNode } from '../../core/src/messages.js';
import { isDrawn } from '../src/company/canvas/canvasLayout.js';
import { type CanvasGroup, panelProjects } from '../src/company/canvas/canvasModel.js';
import { ConductorDock } from '../src/company/canvas/ConductorDock.js';
import { drafts, sendDraft } from '../src/company/canvas/conductorDrafts.js';

const group = (id: string, more: Partial<CanvasGroup> = {}) =>
  ({ id, name: id, working: 0, waiting: 0, ...more }) as CanvasGroup;

describe('the projects of the side panel', () => {
  const nodes: ProjectTreeNode[] = [{ id: 'shop', kind: 'project', name: 'Shop' }];

  it('lists a project once, with what works in its repositories, also without a group of its own', () => {
    const groups = [
      group('shop:api', { project: 'shop', working: 1 }),
      group('shop:web', { project: 'shop' }),
      group('canvas:folder:v:/x', { name: 'x' }),
    ];
    expect(panelProjects(groups, nodes)).toEqual([
      { id: 'shop', name: 'Shop', active: true },
      { id: 'canvas:folder:v:/x', name: 'x', active: false },
    ]);
  });
});

describe('a big canvas', () => {
  const camera = { x: 0, y: 0, k: 1, size: { width: 100, height: 100 } };
  const far = { x: 5_000, y: 0, width: 10, height: 10 };

  it('keeps the card that has the keyboard, however far it was panned away', () => {
    expect(isDrawn(true, far, 'a', [null, null], camera)).toBe(false);
    expect(isDrawn(true, far, 'a', [null, 'a'], camera)).toBe(true);
    expect(isDrawn(true, far, 'a', ['a', null], camera)).toBe(true);
    expect(isDrawn(false, far, 'a', [null, null], camera)).toBe(true);
  });
});

describe('ConductorDock', () => {
  it('shows again what was typed to this conductor and not sent', () => {
    const dock = (id: string) =>
      renderToStaticMarkup(
        createElement(ConductorDock, {
          id,
          name: 'Cáo',
          send: () => Promise.resolve({ ok: true }),
          onOpen: () => {},
          onOther: () => {},
        }),
      );
    drafts.set('o1', 'viết dở');
    expect(dock('o1')).toContain('value="viết dở"');
    expect(dock('o2')).toContain('value=""');
    drafts.clear();
  });
});

describe('sending a draft', () => {
  const typed = (words: string) => drafts.set('o1', words);

  it('leaves the box at once, so a box opened again cannot send it twice', async () => {
    typed('làm đi');
    const sending = sendDraft('o1', 'làm đi', () => Promise.resolve({ ok: true }), typed);
    expect(drafts.get('o1')).toBe('');
    expect((await sending).ok).toBe(true);
    drafts.clear();
  });

  it('comes back when it did not go, unless something else was typed meanwhile', async () => {
    const lost = () => Promise.resolve({ ok: false });
    await sendDraft('o1', 'làm đi', lost, typed);
    expect(drafts.get('o1')).toBe('làm đi');
    const sending = sendDraft('o1', 'làm đi', lost, typed);
    typed('việc khác');
    await sending;
    expect(drafts.get('o1')).toBe('việc khác');
    drafts.clear();
  });
});
