import { readFileSync } from 'node:fs';

import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';

import type { Orchestra, OrchestraJob } from '../../core/src/orchestra.js';
import type { DeskEntry } from '../src/company/canvas/deskQueue.js';
import { FactoryPage, type FactoryPageProps } from '../src/company/canvas/FactoryPage.js';
import { type Route, RouteContext } from '../src/company/canvas/route.js';
import { ClientContext } from '../src/orchestra/hooks.js';
import { connect, job as running } from './orchestra/support.js';

const job = (id: string, over: Partial<OrchestraJob> = {}) => running(id, [], over);
const one = (id: string, over: Partial<Orchestra> = {}): Orchestra => ({
  id,
  name: id,
  folder: `/${id}`,
  look: 0,
  state: 'idle',
  jobs: [],
  chat: [],
  ...over,
});
const entry = (id: string, over: Partial<DeskEntry> = {}): DeskEntry => ({
  id,
  kind: 'question',
  owner: 'shop',
  who: 'Kiến',
  project: 'Shop',
  since: 1000,
  text: `Câu **${id}**?`,
  options: [],
  multi: false,
  ...over,
});
const ask = { id: 'a1', kind: 'question' as const, text: 'Màu gì?', options: [], multi: false };

function draw(orchestras: Orchestra[], over: Partial<FactoryPageProps> = {}, route?: object) {
  const { client, last } = connect(orchestras);
  const props: FactoryPageProps = {
    orchestras,
    entries: [],
    onAnswer: vi.fn(),
    opened: null,
    onOpenPart: vi.fn(),
    onSession: vi.fn(),
    readOnly: false,
    ...over,
  };
  const page = createElement(FactoryPage, props);
  const html = renderToStaticMarkup(
    createElement(
      ClientContext,
      { value: client },
      createElement(RouteContext, { value: (route as Route) ?? null }, page),
    ),
  );
  return { html, sent: last().sent };
}
const drawer = (over: Partial<OrchestraJob>, more: Partial<FactoryPageProps> = {}, extra = {}) =>
  draw([one('shop', { jobs: [job('1', over)], ...extra })], {
    opened: { id: 'shop', jobId: '1' },
    ...more,
  }).html.split('<aside')[1];
/** The column of a stage. */
const column = (html: string, stage: string) =>
  html.split(`data-stage="${stage}"`)[1].split('</section>')[0];

describe('TC-FACTORY-10 the page', () => {
  it('says how to begin when there is no work', () => {
    const { html } = draw([one('shop')]);
    expect(html).toContain('Chưa có việc nào');
    expect(html).not.toContain('cv-fx-ask');
    expect(html).not.toContain('Máy này');
  });

  it('puts each part into its stage, as a button', () => {
    const jobs = [
      job('1', { title: 'Sửa giỏ' }),
      job('2', { title: 'Ghép và test', state: 'wait', after: ['1'] }),
    ];
    const { html } = draw([one('shop', { jobs })]);
    expect(column(html, 'work')).toMatch(/<button[^>]*aria-expanded="false"[^>]*>.*Sửa giỏ/s);
    expect(column(html, 'join')).toContain('sau: Sửa giỏ');
    expect(column(html, 'review')).not.toContain('<button');
    expect(html).toContain('1 chạy · 1 chờ');
  });

  it('shows three that are over and keeps the rest behind a button', () => {
    const jobs = [1, 2, 3, 4, 5].map((at) => job(`d${at}`, { state: 'done', endedAt: at }));
    const done = column(draw([one('shop', { jobs })]).html, 'done');
    expect(done).toContain('Việc d5');
    expect(done).not.toContain('Việc d2');
    expect(done).toContain('Xem 2 việc đã xong');
  });

  it('keeps more than six of another stage behind a button', () => {
    const jobs = Array.from({ length: 8 }, (_, at) => job(`${at}`));
    expect(column(draw([one('shop', { jobs })]).html, 'work')).toContain('Thêm 2');
  });

  it('marks what failed with its reason and says apart what was dropped', () => {
    const jobs = [
      job('1', { state: 'failed', error: 'Error: thiếu quyền' }),
      job('2', { state: 'stopped' }),
    ];
    const { html } = draw([one('shop', { jobs })]);
    expect(column(html, 'work')).toMatch(/Hỏng.*thiếu quyền/s);
    expect(html).toContain('1 việc đã bỏ hoặc làm lại');
    expect(html).toContain('1 hỏng');
  });

  it('says that a part of a plan waits for the user', () => {
    const parts = [{ jobId: 'p', title: 'Mới', after: [], files: [], heavy: false, home: false }];
    const plan = { planId: 'p', goal: 'Bán được hàng', parts };
    const { html } = draw([one('shop', { plan })]);
    expect(column(html, 'wait')).toContain('chờ bạn duyệt');
    expect(html).toContain('Bán được hàng');
  });

  it('leaves out projects that were filtered away, not their questions', () => {
    const all = [one('shop', { jobs: [job('1')] }), one('web', { jobs: [job('2')] })];
    const { html } = draw(all, { only: new Set(['web']), entries: [entry('a')] });
    expect(html).not.toContain('Việc 1<');
    expect(html).toContain('Việc 2');
    expect(html).toContain('Câu a?');
  });
});

describe('TC-FACTORY-11 the questions', () => {
  it('stand in words with who asks, what waits and a button', () => {
    const jobs = [
      job('1', { title: 'Gộp', state: 'ask' }),
      job('2', { title: 'Quay phim', state: 'wait', after: ['1'] }),
    ];
    const { html } = draw([one('shop', { jobs })], { entries: [entry('a', { jobId: '1' })] });
    const strip = html.split('cv-fx-asks')[1].split('</section>')[0];
    for (const words of ['1 câu cần bạn', 'Câu a?', 'Kiến', 'Shop', 'Gộp, Quay phim', 'Trả lời'])
      expect(strip).toContain(words);
    expect(strip).not.toContain('**');
  });

  it('shows four and says how many are left', () => {
    const entries = ['a', 'b', 'c', 'd', 'e', 'f'].map((id) => entry(id));
    const { html } = draw([one('shop')], { entries });
    expect(html).toContain('6 câu cần bạn');
    expect(html).toContain('Câu d?');
    expect(html).not.toContain('Câu e?');
    expect(html).toContain('Còn 2 câu');
  });

  it('counts none that was put off or asked back', () => {
    const { html } = draw([one('shop')], { entries: [entry('a', { later: true })] });
    expect(html).not.toContain('cần bạn');
    expect(html).toContain('1 câu để sau');
  });

  it('come from the wire on a link that only reads, without a button', () => {
    const { html } = draw([one('shop', { ask })], { entries: undefined, readOnly: true });
    expect(html).toContain('Màu gì?');
    expect(html).not.toContain('Trả lời');
  });
});

describe('TC-FACTORY-12 the machines', () => {
  it('stand at the foot only when they are known', () => {
    const all = [one('shop', { jobs: [job('1')] })];
    expect(draw(all).html).not.toContain('cv-fx-machines');
    expect(draw(all, {}, { slots: [] }).html).not.toContain('cv-fx-machines');
    const slots = [{ machine: '', on: true, limit: 3 }];
    expect(draw(all, {}, { slots }).html).toMatch(/cv-fx-machines.*Máy này.*đang chạy 1\/3/s);
  });
});

describe('TC-FACTORY-13 the drawer', () => {
  it('leaves out every section without data', () => {
    const html = drawer({ state: 'wait' });
    expect(html).toContain('Việc 1');
    for (const title of [
      'Đề bài',
      'Xong khi',
      'Các bước',
      'Tệp',
      'Nhánh',
      'Máy',
      'Model',
      'Lệnh kiểm',
      'Bằng chứng',
      'Vì sao hỏng',
      'Lời cuối',
      'Câu hỏi',
    ])
      expect(html, title).not.toContain(`>${title}<`);
  });

  it('shows what is known', () => {
    const html = drawer({
      state: 'failed',
      startedAt: 1,
      endedAt: 2,
      task: 'Dòng một\nDòng hai',
      error: 'Error: hết giờ',
      report: 'Đã thử',
      branch: 'feat/x',
      folder: '/w/x',
      model: 'opus',
      machine: 'danh3',
      reason: 'còn chỗ',
      steps: [{ text: 'Viết test', state: 'done' }],
      changes: { added: 5, removed: 2, files: 3, at: 1, stale: true },
      proofs: [{ at: 1, ok: false, command: 'npm test', exit: 1, text: 'đỏ' }],
    });
    for (const words of [
      'Dòng một\nDòng hai',
      'hết giờ',
      'Đã thử',
      'feat/x',
      '/w/x',
      'opus',
      'danh3',
      'còn chỗ',
      'Viết test',
      '3 tệp',
      '+5',
      '−2',
      'số cũ',
      'npm test',
      'mã thoát 1',
      'đỏ',
    ])
      expect(html).toContain(words);
  });

  it('shows the question it asks and the box to its worker', () => {
    const more = { entries: [entry('a', { jobId: '1' })] };
    const html = drawer({ state: 'ask' }, more);
    expect(html).toContain('Câu a?');
    expect(html).toContain('Trả lời');
    expect(html).toContain('Nhắn shop về việc này');
    expect(html).toContain('Mở phiên');
  });

  it('has no box on a link that only reads', () => {
    const html = drawer({}, { readOnly: true, entries: undefined });
    expect(html).not.toContain('Nhắn shop về việc này');
    expect(html).toContain('Mở phiên');
  });

  it('is not there for a part that is gone', () => {
    const { html } = draw([one('shop')], { opened: { id: 'shop', jobId: '9' } });
    expect(html).not.toContain('<aside');
  });

  it('marks the card that is open', () => {
    const { html } = draw([one('shop', { jobs: [job('1')] })], {
      opened: { id: 'shop', jobId: '1' },
    });
    expect(column(html, 'work')).toContain('aria-expanded="true"');
  });
});

describe('TC-FACTORY-14 what it costs', () => {
  it('opens no log and draws no terminal', () => {
    const { sent } = draw([one('shop', { jobs: [job('1', { startedAt: 1 })] })], {
      opened: { id: 'shop', jobId: '1' },
    });
    expect(sent.join()).not.toContain('openLog');
    for (const file of ['FactoryPage', 'FactoryBand', 'FactoryQuestions', 'JobDrawer']) {
      const url = new URL(`../src/company/canvas/${file}.tsx`, import.meta.url);
      expect(readFileSync(url, 'utf8'), file).not.toMatch(/openLog|Terminal|SessionFace/);
    }
  });
});

describe('TC-FACTORY-22 only who is known is named', () => {
  const worker = one('w1', { name: 'Hải Ly', role: 'worker', parent: 'shop' });

  it('a part nobody was given yet says why it waits, and no name', () => {
    const waits = { state: 'wait' as const, waits: 'chờ máy rảnh' };
    const loose = draw([one('shop', { jobs: [job('1', waits)] })]).html;
    expect(column(loose, 'wait')).toMatch(/<small>\s*chờ máy rảnh<\/small>/);
    const given = draw([one('shop', { jobs: [job('1', { ...waits, to: 'w1' })] }), worker]).html;
    expect(column(given, 'wait')).toContain('Hải Ly · chờ máy rảnh');
  });

  it('the box says whom it writes to', () => {
    expect(drawer({ state: 'wait' })).toContain('placeholder="Nhắn shop về việc này"');
    const open = { opened: { id: 'shop', jobId: '1' } };
    const { html } = draw([one('shop', { jobs: [job('1', { to: 'w1' })] }), worker], open);
    expect(html).toContain('placeholder="Nhắn Hải Ly"');
  });
});

describe('TC-FACTORY-25 beside the desk', () => {
  it('leaves the room the desk takes', () => {
    expect(draw([one('shop')], { beside: 432 }).html).toContain('margin-right:432px');
    expect(draw([one('shop')]).html).not.toContain('margin-right');
  });

  it('says when the desk is cut off, and still shows what the wire knows', () => {
    const { html } = draw([one('shop', { ask })], { entries: undefined, trouble: 'Bàn đã ngắt.' });
    expect(html).toContain('role="alert"');
    expect(html).toContain('Bàn đã ngắt.');
    expect(html).toContain('Màu gì?');
  });
});
