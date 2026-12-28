import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { Orchestra, OrchestraAsk } from '../../core/src/orchestra.js';
import type { DeskEntry } from '../src/company/canvas/deskQueue.js';
import { asSuggested, pushAsk, pushesOf, sameAsked } from '../src/company/canvas/needs.js';
import { PushAsk } from '../src/company/canvas/PushAsk.js';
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

/** The question as the desk lists it, asked by `owner`. */
const entry = (owner: string, asked: OrchestraAsk): DeskEntry => ({
  ...asked,
  owner,
  who: owner,
  project: owner,
  since: 1,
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

  it('is asked at the desk, with its project, who waits and what it would push', () => {
    const items = pushesOf([
      at('p', { name: 'Giải đấu' }),
      at('w', { name: 'Backend', role: 'worker', parent: 'p', jobs: [job('j1')] }),
    ]);
    expect(items.map((one) => [one.project, one.who, one.push])).toEqual([
      ['Giải đấu', 'Backend › Sửa giá', { jobId: 'j1', branch: 'orch/a, cloud/danh1-a' }],
    ]);
  });

  it('is asked in its tile too, and allowed there', () => {
    const branch = 'orch/a, cloud/danh1-a';
    const client = new OrchestraClient(() => {
      throw new Error('no server');
    });
    const item = { orchestraId: 'q', who: 'Bot', ask: pushAsk('j1', branch) };
    const html = renderToStaticMarkup(
      createElement(
        ClientContext,
        { value: client },
        createElement(PushAsk, { item, push: { jobId: 'j1', branch } }),
      ),
    );
    expect(html).toContain('cloud/danh1-a');
    expect(html).toContain('Cho đẩy');
  });

  it('is asked once when the job was handed to a worker', () => {
    const items = pushesOf([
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
    const needs = [
      entry('x', question('q1', 'Dùng tên nào?')),
      entry('y', question('q2', 'Dùng tên nào?')),
      entry('z', question('q3', 'Dùng tên nào?', ['C', 'D'])),
    ];
    const one = sameAsked(needs);
    expect(one.map((item) => [item.id, item.also?.map((twin) => twin.id)])).toEqual([
      ['q1', ['q2']],
      ['q3', undefined],
    ]);
  });

  it('keeps two permissions apart even when they read alike', () => {
    const needs = [entry('x', ask('a1', 'Chạy?')), entry('y', ask('a2', 'Chạy?'))];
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
    const push = (id: string) => entry(id, question(id, 'Đẩy nhánh này?', ['Có', 'Không']));
    expect(sameAsked([push('x'), push('y')])).toHaveLength(2);
    const told = (id: string, hint: string) => entry(id, { ...hinted(hint), id });
    expect(sameAsked([told('x', 'tệp A'), told('y', 'tệp B')])).toHaveLength(2);
  });
});

describe('a question the conductor did not mark as plain', () => {
  it('stays with the user, however harmless its words read', () => {
    const marked = question('q1', 'Dùng tên nào?');
    expect(asSuggested(marked)).toBe('A (đề xuất)');
    expect(asSuggested({ ...marked, plain: undefined })).toBeUndefined();
  });
});
