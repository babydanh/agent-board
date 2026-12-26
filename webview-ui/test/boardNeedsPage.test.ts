import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { byProject, type Need, needsYou } from '../src/company/canvas/needs.js';
import { NeedsPage } from '../src/company/canvas/NeedsPage.js';

const need = (orchestraId: string, who: string, id: string): Need => ({
  orchestraId,
  who,
  ask: { id, kind: 'question', text: `câu ${id}`, options: [], multi: false },
});
const needs = [
  need('w1', 'Giải đấu › Backend', 'a1'),
  need('b', 'Bot', 'a2'),
  need('w2', 'Giải đấu › Web', 'a3'),
];

describe('the page of everything that waits', () => {
  it('puts the questions of one project together', () => {
    expect(byProject(needs).map((group) => [group.project, group.items.length])).toEqual([
      ['Giải đấu', 2],
      ['Bot', 1],
    ]);
  });

  it('asks each with the same id as the box, and takes a remark for the one who asked', () => {
    const html = renderToStaticMarkup(
      createElement(NeedsPage, {
        items: needs,
        answer: (item) => createElement('button', null, `trả lời ${item.ask.id}`),
        onRemark: () => Promise.resolve({ ok: true as const }),
      }),
    );
    for (const id of ['a1', 'a2', 'a3']) expect(html).toContain(`trả lời ${id}`);
    expect(html).toContain('Góp ý cho Giải đấu › Web');
  });

  it('offers no remark to one who may only look', () => {
    const html = renderToStaticMarkup(
      createElement(NeedsPage, { items: needs, answer: () => null }),
    );
    expect(html).not.toContain('Góp ý');
  });
});

it('knows which job a question is about, so a remark reaches it', () => {
  const ask = { id: 'a', kind: 'question' as const, text: 'câu', options: [], multi: false };
  const one = {
    id: 'w',
    name: 'Web',
    folder: '/w',
    look: 0,
    state: 'running' as const,
    chat: [],
    ask,
    jobs: [{ id: 'j1', title: 'Sửa', after: [], state: 'ask' as const, tail: [], ask }],
  };
  expect(needsYou([one]).map((each) => each.jobId)).toEqual([undefined, 'j1']);
});
