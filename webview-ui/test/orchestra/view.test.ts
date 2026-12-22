import { describe, expect, it } from 'vitest';

import { boardColumns, folderName, info, JOB_WORD } from '../../src/orchestra/view.js';
import { job, sample } from './support.js';

const ask = {
  id: 'q',
  kind: 'question' as const,
  text: 'Gộp phần này?',
  options: [{ value: 'yes', label: 'Gộp' }],
  multi: false,
};

describe('words', () => {
  it('names the last folder of a path, Windows or not', () => {
    expect(folderName('C:\\work\\sporto\\')).toBe('sporto');
    expect(folderName('/home/me/bot')).toBe('bot');
  });

  it('sums up a conductor, questions first, its own question included', () => {
    const o = sample();
    expect(info(o)).toBe('1 việc chờ bạn');
    expect(info({ ...o, ask })).toBe('2 việc chờ bạn');
    expect(info({ ...o, state: 'running', jobs: [job('a'), job('b')] })).toBe('2 việc đang chạy');
    expect(info({ ...o, state: 'running', jobs: [] })).toBe('Đang làm');
    expect(info({ ...o, state: 'idle', jobs: [job('a', [], { state: 'done' })] })).toBe('Xong hết');
    expect(info({ ...o, state: 'idle', jobs: [] })).toBe('Đang rảnh');
    expect(info({ ...o, state: 'error', jobs: [] })).toBe('Có lỗi');
    expect(info({ ...o, state: 'signed_out', jobs: [] })).toBe('Chưa đăng nhập');
    // A turn that ended with a failed or stopped job is not "all done".
    expect(info({ ...o, state: 'idle', jobs: [job('a', [], { state: 'failed' })] })).toBe(
      'Đang rảnh',
    );
  });
});

describe('kanban columns', () => {
  it('files failed and stopped under Xong, and a conductor question under Cần bạn', () => {
    const states = ['wait', 'run', 'ask', 'done', 'failed', 'stopped'] as const;
    const jobs = states.map((state) => job(state, [], { state }));
    const columns = boardColumns([{ ...sample(), jobs, ask }]);
    expect(columns.map((c) => c.title)).toEqual(['Chờ', 'Đang chạy', 'Cần bạn', 'Xong']);
    expect(columns.map((c) => c.cards.map((card) => card.job?.id ?? 'own'))).toEqual([
      ['wait'],
      ['run'],
      ['own', 'ask'],
      ['done', 'failed', 'stopped'],
    ]);
    expect([JOB_WORD.failed, JOB_WORD.stopped]).toEqual(['lỗi', 'đã dừng']);
  });
});
