import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { Orchestra } from '../../core/src/orchestra.js';
import { needsYou } from '../src/company/canvas/needs.js';
import { NeedsList } from '../src/company/canvas/NeedsYou.js';

const at = (id: string, over: Partial<Orchestra> = {}): Orchestra => ({
  id,
  name: id,
  folder: `V:/work/${id}`,
  look: 0,
  state: 'idle',
  jobs: [],
  chat: [],
  ...over,
});
const ask = (id: string, text: string) => ({
  id,
  kind: 'permission' as const,
  text,
  detail: 'git push',
  options: [{ value: 'allow', label: 'Cho chạy' }],
  multi: false,
});

describe('one box for everything that waits for the user', () => {
  const conductors = [
    at('h', { name: 'Tổng', role: 'lead' }),
    at('p', { name: 'Giải đấu', parent: 'h' }),
    at('w', { name: 'Backend', role: 'worker', parent: 'p', ask: ask('a1', 'Đẩy?') }),
    at('q', {
      name: 'Bot',
      parent: 'h',
      jobs: [
        { id: 'j1', title: 'Sửa giá', after: [], state: 'ask', tail: [], ask: ask('a2', 'Xoá?') },
        { id: 'j2', title: 'Xong', after: [], state: 'done', tail: [] },
      ],
    }),
  ];

  it('lists each question with its project and who waits', () => {
    expect(needsYou(conductors).map((one) => [one.orchestraId, one.who, one.ask.id])).toEqual([
      ['w', 'Giải đấu › Backend', 'a1'],
      ['q', 'Bot › Sửa giá', 'a2'],
    ]);
  });

  it('shows the question and what would run, to be answered there', () => {
    const html = renderToStaticMarkup(
      createElement(NeedsList, {
        items: needsYou(conductors),
        answer: (item) => createElement('button', null, `trả lời ${item.ask.id}`),
      }),
    );
    expect(html).toContain('Giải đấu › Backend');
    expect(html).toContain('trả lời a2');
  });
});
