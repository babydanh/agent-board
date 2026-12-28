import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { Orchestra } from '../../core/src/orchestra.js';
import { ConductorPane } from '../src/company/canvas/ConductorPane.js';
import { connect, job } from './orchestra/support.js';

const one = (id: string, name: string, over: Partial<Orchestra> = {}): Orchestra => ({
  id,
  name,
  folder: '/w',
  look: 0,
  state: 'idle',
  chat: [],
  jobs: [],
  ...over,
});
const head = one('t', 'Tổng', { role: 'lead' });
const cup = one('g', 'Giải đấu', { parent: 't' });

const pane = (orchestras: Orchestra[], target: { id: string; jobId?: string }) =>
  renderToStaticMarkup(
    createElement(ConductorPane, {
      client: connect(orchestras).client,
      orchestras,
      target,
      folder: null,
      onOpen: () => {},
      onClose: () => {},
    }),
  );

describe('what goes on, at the side of the canvas', () => {
  it('is what one sees first, with the talk and the box to write beside it', () => {
    const html = pane([head, cup], { id: 't' });
    expect(html).toMatch(/aria-pressed="true"[^>]*>Theo dõi</);
    expect(html).toMatch(/aria-pressed="false"[^>]*>Trò chuyện</);
    expect(html).toContain('Nhắn Tổng');
  });
  it('names each project below the head with what it does now', () => {
    const jobs = [job('1', [], { title: 'Sửa đăng nhập', state: 'run' })];
    const html = pane([head, { ...cup, state: 'running', jobs }, one('l', 'Lanta')], { id: 't' });
    expect(html).toContain('Giải đấu');
    expect(html).toContain('Sửa đăng nhập');
    expect(html).toContain('Lanta');
    expect(html).toContain('Đang rảnh');
  });
  it('names only the workers and the own jobs of a project, a job handed on once', () => {
    const web = one('w', 'Web', { role: 'worker', parent: 'g' });
    const jobs = [
      job('1', [], { title: 'Giao cho Web', to: 'w' }),
      job('2', [], { title: 'Tự làm', state: 'done' }),
    ];
    const html = pane([head, { ...cup, jobs }, web, one('l', 'Lanta')], { id: 'g' });
    expect(html).toContain('Tự làm');
    expect(html).toContain('>Web<');
    expect(html).not.toContain('Giao cho Web');
    expect(html).not.toContain('Lanta');
  });
  it('says that a plan waits, and the last answer', () => {
    const part = { jobId: 'a', title: 'A', after: [], files: [], heavy: false, home: false };
    const plan = { planId: 'p', goal: 'Đăng nhập lại được', parts: [part, part] };
    const chat: Orchestra['chat'] = [{ id: 'c', at: 1, kind: 'text', text: 'Đã chia hai phần.' }];
    const html = pane([{ ...head, plan, chat }, cup], { id: 't' });
    expect(html).toContain('Kế hoạch 2 phần chờ bạn bấm chạy');
    expect(html).toContain('Đăng nhập lại được');
    expect(html).toContain('Đã chia hai phần.');
  });
  it('leaves a job with its log', () => {
    const html = pane([{ ...cup, jobs: [job('1')] }], { id: 'g', jobId: '1' });
    expect(html).toMatch(/aria-pressed="true"[^>]*>Nhật ký</);
    expect(html).not.toContain('Theo dõi');
  });
});
