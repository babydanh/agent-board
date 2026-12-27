import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { Orchestra } from '../../core/src/orchestra.js';
import { answerHere } from '../src/company/canvas/answerHere.js';
import { asSuggested, needsYou, sameAsked } from '../src/company/canvas/needs.js';
import { NeedsList, SuggestedCheck } from '../src/company/canvas/NeedsYou.js';
import { OrchestraClient } from '../src/orchestra/client.js';
import { ClientContext } from '../src/orchestra/hooks.js';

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

describe('a branch that waits to be pushed', () => {
  const job = (id: string, over = {}) => ({
    id,
    title: 'Sửa giá',
    after: [],
    state: 'wait' as const,
    tail: [],
    machine: 'danh1',
    consent: 'orch/a, cloud/danh1-a',
    ...over,
  });

  it('is asked in the box too, and allowed there', () => {
    const items = needsYou([at('q', { name: 'Bot', jobs: [job('j1')] })]);
    expect(items.map((one) => [one.who, one.push])).toEqual([
      ['Bot › Sửa giá', { jobId: 'j1', branch: 'orch/a, cloud/danh1-a' }],
    ]);
    const client = new OrchestraClient(() => {
      throw new Error('no server');
    });
    const html = renderToStaticMarkup(
      createElement(ClientContext, { value: client }, answerHere(items[0])),
    );
    expect(html).toContain('cloud/danh1-a');
    expect(html).toContain('Cho đẩy');
  });

  it('is asked once when the job was handed to a worker', () => {
    const items = needsYou([
      at('p', { jobs: [job('j1', { to: 'w' })] }),
      at('w', { role: 'worker', parent: 'p', jobs: [job('j2')] }),
    ]);
    expect(items.map((one) => one.jobId)).toEqual(['j2']);
  });
});

const question = (id: string, text: string, labels = ['A (đề xuất)', 'B']) => ({
  id,
  kind: 'question' as const,
  text,
  options: labels.map((label) => ({ value: label, label })),
  multi: false,
  plain: true,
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
      renderToStaticMarkup(
        createElement(NeedsList, { items, answer: () => null, onSuggested: () => {} }),
      );
    const some = needsYou([at('x', { ask: question('q1', 'Dùng tên nào?') })]);
    expect(list(some)).toContain('Theo đề xuất hết (1)');
    expect(list(needsYou([at('x', { ask: ask('a1', 'Chạy?') })]))).not.toContain('Theo đề xuất');
  });
});

describe('words that must not be answered for the user, wherever they are', () => {
  const hinted = (hint: string) => ({
    ...question('q', 'Làm gì tiếp?', ['Tiếp tục (đề xuất)', 'Chờ']),
    options: [
      { value: 'Tiếp tục (đề xuất)', label: 'Tiếp tục (đề xuất)', hint },
      { value: 'Chờ', label: 'Chờ' },
    ],
  });

  it('reads the explanation of each choice too', () => {
    expect(asSuggested(hinted('push nhánh lên origin rồi deploy'))).toBeUndefined();
    expect(asSuggested(hinted('chạy tiếp test'))).toBe('Tiếp tục (đề xuất)');
  });

  it('knows other words for the same things, however the letters are built', () => {
    for (const text of [
      'Triển khai bản mới?',
      'Hợp nhất hai nhánh?',
      'Huỷ phần đang chạy?',
      'Ghi đè tệp cũ?',
      'Thanh toán ngay?',
      'Rebase lên bản mới?',
      'Nhập API key?',
      'Gỡ bảng cũ?',
      'Dọn thư mục tạm?',
      'Bỏ nhánh cũ?',
      'Run rm -rf build?',
      'Truncate the table?',
      'Wipe the cache folder?',
      'Destroy the machine?',
      'Upgrade to the paid plan ($20/month)?',
      'It costs more, go on?',
      'Subscribe to it?',
      'Turn on billing?',
      'Đẩy lên nhé?'.normalize('NFD'),
    ]) {
      expect(asSuggested(question('q', text)), text).toBeUndefined();
    }
  });

  it('never joins two such questions, nor two that explain themselves differently', () => {
    const push = (id: string) => at(id, { ask: question(id, 'Đẩy nhánh này?', ['Có', 'Không']) });
    expect(sameAsked(needsYou([push('x'), push('y')]))).toHaveLength(2);
    const told = (id: string, hint: string) => at(id, { ask: { ...hinted(hint), id } });
    expect(sameAsked(needsYou([told('x', 'tệp A'), told('y', 'tệp B')]))).toHaveLength(2);
  });

  it('shows every answer it would give before sending it', () => {
    const html = renderToStaticMarkup(
      createElement(SuggestedCheck, {
        answers: [
          { orchestraId: 'x', askId: 'q', value: 'A', who: 'Bot', text: 'Tên nào?', hint: 'ngắn' },
        ],
        onSend: () => {},
        onCancel: () => {},
      }),
    );
    for (const word of ['Bot', 'Tên nào?', 'A', 'ngắn', 'Gửi các câu này', 'Thôi']) {
      expect(html).toContain(word);
    }
  });
});

describe('a list that cannot answer', () => {
  it('offers no press to whoever may only look', () => {
    const items = needsYou([at('x', { ask: question('q1', 'Dùng tên nào?') })]);
    const html = renderToStaticMarkup(createElement(NeedsList, { items, answer: () => null }));
    expect(html).not.toContain('Theo đề xuất');
  });
});

describe('a question the conductor did not mark as plain', () => {
  it('stays with the user, however harmless its words read', () => {
    const marked = question('q1', 'Dùng tên nào?');
    expect(asSuggested(marked)).toBe('A (đề xuất)');
    expect(asSuggested({ ...marked, plain: undefined })).toBeUndefined();
  });
});
