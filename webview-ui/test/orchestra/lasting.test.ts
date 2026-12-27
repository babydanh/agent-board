import { createElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { FEATURES } from '../../src/orchestra/features.js';
import { HabitCard } from '../../src/orchestra/habit/HabitCard.js';
import { ClientContext } from '../../src/orchestra/hooks.js';
import ProofsTab from '../../src/orchestra/proofs/Tab.js';
import { RoutineRow } from '../../src/orchestra/routines/Tab.js';
import { connect, job, sample } from './support.js';

const html = (element: ReactElement) =>
  renderToStaticMarkup(createElement(ClientContext, { value: connect([]).client }, element));

describe('the proof of a job', () => {
  const show = (proofs?: Parameters<typeof job>[2]) =>
    html(createElement(ProofsTab, { orchestra: sample(), job: job('j1', [], proofs) }));

  it('has its place on the job', () => {
    expect(FEATURES.proofs.jobTab?.label).toBe('Bằng chứng');
  });
  it('tells a failed command from a passed one, in words', () => {
    const passed = show({ proofs: [{ at: 1, ok: true, command: 'npm test', exit: 0 }] });
    const failed = show({ proofs: [{ at: 1, ok: false, command: 'npm test', exit: 1 }] });
    expect(passed).toContain('Đạt');
    expect(failed).toContain('Hỏng');
    expect(failed).toContain('mã thoát 1');
  });
  it('says so when nothing proves it', () => {
    expect(show()).toContain('Chưa có bằng chứng');
  });
});

describe('a correction that waits', () => {
  it('can be read, changed, kept and dropped', () => {
    const habit = { name: 'gen', when: 'Khi sửa code', always: true, text: 'Không sửa gen/' };
    const shown = html(createElement(HabitCard, { id: 'o1', habit }));
    expect(shown).toContain('Không sửa gen/');
    expect(shown).toContain('>Giữ<');
    expect(shown).toContain('>Bỏ<');
  });
});

describe('repeated work', () => {
  const routine = {
    id: 'r1',
    owner: 'o1',
    name: 'Canh lỗi',
    on: 'hour' as const,
    script: 'soi',
    words: 'Sửa',
    proven: false,
    alone: false,
  };
  const row = (over = {}) =>
    html(createElement(RoutineRow, { routine: { ...routine, ...over }, onAct: () => {} }));

  it('may run alone only after a clean run by hand', () => {
    expect(row()).toMatch(/<input[^>]*disabled/);
    expect(row({ proven: true })).not.toMatch(/<input[^>]*disabled/);
  });
  it('is not started twice', () => {
    expect(row({ running: true })).toMatch(/<button[^>]*disabled[^>]*>Đang chạy/);
  });
  it('says why the last run failed', () => {
    expect(row({ last: { at: 1, ended: 'failed', text: 'Lệnh dò bị lỗi' } })).toContain(
      'Lệnh dò bị lỗi',
    );
  });
});
