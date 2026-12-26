import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { Orchestra } from '../../core/src/orchestra.js';
import { asSuggested, needsYou, sameAsked } from '../src/company/canvas/needs.js';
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

const question = (id: string, text: string, labels = ['A (đề xuất)', 'B']) => ({
  id,
  kind: 'question' as const,
  text,
  options: labels.map((label) => ({ value: label, label })),
  multi: false,
});

describe('the same question and the suggested answers', () => {
  it('shows one question asked twice once, with both ids to answer', () => {
    const needs = needsYou([
      at('x', { ask: question('q1', 'Dùng tên nào?') }),
      at('y', { ask: question('q2', 'Dùng tên nào?') }),
      at('z', { ask: question('q3', 'Dùng tên nào?', ['C', 'D']) }),
    ]);
    const one = sameAsked(needs);
    expect(one.map((item) => [item.ask.id, item.also?.map((twin) => twin.ask.id)])).toEqual([
      ['q1', ['q2']],
      ['q3', undefined],
    ]);
  });

  it('keeps two permissions apart even when they read alike', () => {
    const needs = needsYou([
      at('x', { ask: ask('a1', 'Chạy?') }),
      at('y', { ask: ask('a2', 'Chạy?') }),
    ]);
    expect(sameAsked(needs)).toHaveLength(2);
  });

  it('takes the marked choice of a plain question', () => {
    expect(asSuggested(question('q1', 'Dùng tên nào?'))).toBe('A (đề xuất)');
    expect(asSuggested(question('q2', 'Thư viện nào?', ['X', 'Y (Recommended)']))).toBe(
      'Y (Recommended)',
    );
    expect(asSuggested(question('q3', 'Thư viện nào?', ['X', 'Y']))).toBeUndefined();
  });

  it('never answers for the user on push, deploy, merge, secrets, delete, money or scope', () => {
    for (const text of [
      'Đẩy lên main?',
      'Deploy bản mới?',
      'Gộp nhánh này?',
      'Xoá thư mục cũ?',
      'Đọc .env?',
      'Mua gói trả phí?',
      'Mở rộng phạm vi việc?',
      'git push origin?',
      'Publish the release?',
    ]) {
      expect(asSuggested(question('q', text)), text).toBeUndefined();
    }
    expect(asSuggested(question('q', 'Làm gì tiếp?', ['Push ngay (đề xuất)', 'Chờ']))).toBe(
      undefined,
    );
    expect(asSuggested(ask('a', 'Chạy?'))).toBeUndefined();
  });

  it('offers all as suggested only when there is one to take', () => {
    const list = (items: ReturnType<typeof needsYou>) =>
      renderToStaticMarkup(createElement(NeedsList, { items, answer: () => null }));
    const some = needsYou([at('x', { ask: question('q1', 'Dùng tên nào?') })]);
    expect(list(some)).toContain('Theo đề xuất hết (1)');
    expect(list(needsYou([at('x', { ask: ask('a1', 'Chạy?') })]))).not.toContain('Theo đề xuất');
  });
});
