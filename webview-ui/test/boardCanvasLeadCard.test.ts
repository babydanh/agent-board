import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { CanvasFace } from '../src/company/canvas/canvasModel.js';
import { LeadCard } from '../src/company/canvas/LeadCard.js';

const face = (kids: CanvasFace['kids'], more: Partial<CanvasFace> = {}): CanvasFace => ({
  id: 'conductor:o1',
  subject: { kind: 'conductor', id: 'o1' },
  name: 'Họa Mi',
  mood: 'work',
  hue: 160,
  cloud: false,
  stateLabel: 'đang chạy',
  model: 'Claude Code',
  live: 'Đang chạy.',
  selected: false,
  kids,
  ...more,
});

const card = (shown: CanvasFace, readOnly = false) =>
  renderToStaticMarkup(
    createElement(LeadCard, {
      face: shown,
      box: { x: 0, y: 0, width: 216, height: 128 },
      readOnly,
      onOpen: () => {},
      onHalt: () => {},
    }),
  );

const kids = [
  { id: 'a', hue: 10, state: 'run' as const },
  { id: 'b', hue: 20, state: 'done' as const },
];

describe("a conductor's card", () => {
  it('says how many children run, shows a dot for each and the total', () => {
    const html = card(face(kids));
    expect(html).toContain('1 con đang chạy');
    expect(html.match(/class="cv-kid"/g)).toHaveLength(2);
    expect(html).toContain('2 con');
    expect(html).toContain('aria-label="Giao thêm việc cho Họa Mi"');
    expect(html).toContain('aria-label="Tắt cả đàn của Họa Mi"');
  });

  it('says what it asks while children run, and nothing else it last said', () => {
    const waits = (speaks: boolean) =>
      card(face(kids, { mood: 'waiting', live: 'Đang chạy.', speaks }));
    expect(waits(false)).not.toContain('Đang chạy.</span>');
    expect(waits(true)).toContain('<span class="cv-live">Đang chạy.</span>');
  });

  it('says it is the one that directs', () => {
    expect(card(face(kids))).toContain('Điều phối');
  });

  it('is never blank while it rests: its last words, or a button that gives work', () => {
    const rests = (live: string | null) => card(face([], { mood: 'idle', live }));
    expect(rests('Đã gộp xong 3 phần.')).toContain(
      '<span class="cv-live">Đã gộp xong 3 phần.</span>',
    );
    expect(rests(null)).toContain('Chưa giao việc');
    expect(rests(null)).toContain('>Giao việc</button>');
    // One that has children was given work, whatever its talk still shows.
    const done = kids.map((kid) => ({ ...kid, state: 'done' as const }));
    expect(card(face(done, { mood: 'idle', live: null }))).not.toContain('Chưa giao việc');
    // While children run, the dots tell; the line stays out of the way.
    expect(card(face(kids))).not.toContain('class="cv-live"');
  });

  it('keeps its state in words when nothing runs, and has no switch then', () => {
    const html = card(face([], { mood: 'idle', stateLabel: 'đang nghỉ' }));
    expect(html).toContain('đang nghỉ');
    expect(html).not.toContain('Tắt cả đàn');
  });

  it('offers nothing to press but itself on a read-only page', () => {
    const html = card(face(kids), true);
    expect(html).not.toContain('Giao thêm việc');
    expect(html).not.toContain('Tắt cả đàn');
  });

  it('keeps the stop button in its place with nothing left to stop, switched off', () => {
    const done = kids.map((kid) => ({ ...kid, state: 'done' as const }));
    const stop = (shown: CanvasFace) =>
      card(shown).match(/<button[^>]*aria-label="Tắt cả đàn[^>]*>/)?.[0];
    expect(stop(face(done))).toContain('disabled=""');
    expect(stop(face(kids))).not.toContain('disabled');
    expect(stop(face([]))).toBeUndefined();
  });

  it('says it waits for the user before it says how many run', () => {
    for (const state of ['ask', 'failed'] as const) {
      const html = card(
        face([
          { id: 'a', hue: 10, state: 'run' },
          { id: 'b', hue: 20, state },
        ]),
      );
      expect(html).toContain('<span class="cv-state">chờ bạn</span>');
    }
    const planned = card(face(kids, { mood: 'waiting', stateLabel: 'chờ duyệt kế hoạch' }));
    expect(planned).toContain('<span class="cv-state">chờ duyệt kế hoạch</span>');
  });

  it('keeps its own error or sleep over a failed child, and says aloud what it shows', () => {
    const failed: CanvasFace['kids'] = [{ id: 'a', hue: 10, state: 'failed' }];
    const broken = card(face(failed, { mood: 'error', stateLabel: 'chưa đăng nhập' }));
    expect(broken).toContain('<span class="cv-state">chưa đăng nhập</span>');
    const asleep = card(face(failed, { mood: 'sleep', stateLabel: 'ngủ' }));
    expect(asleep).toContain('<span class="cv-state">ngủ</span>');
    const working = card(face(failed));
    expect(working).toMatch(/aria-label="[^"]*Điều phối, chờ bạn/);
  });
});

describe('a card of the one tree', () => {
  const card = (more: Partial<CanvasFace>) =>
    renderToStaticMarkup(
      createElement(LeadCard, {
        face: face([], more),
        box: { x: 0, y: 0, width: 200, height: 100 },
        readOnly: false,
        onOpen: () => {},
        onHalt: () => {},
        onToggle: () => {},
      }),
    );

  it('says its tier instead of calling every level a coordinator', () => {
    expect(card({ tier: 'Dự án' })).toContain('Dự án');
    expect(card({ tier: 'Dự án' })).not.toContain('Điều phối');
    expect(card({ tier: '' })).not.toContain('Điều phối');
  });

  it('opens and closes the workers of a project', () => {
    const html = card({ tier: 'Dự án', branch: { count: 3, open: false } });
    expect(html).toContain('3 thợ');
    expect(html).toContain('aria-expanded="false"');
    expect(card({})).not.toContain(' thợ<');
    // The workers are counted once: two numbers do not fit in one row.
    const kids = [{ id: 'j1', hue: 1, state: 'run' as const }];
    expect(card({ kids })).toContain('1 con</em>');
    expect(card({ kids, branch: { count: 3, open: false } })).not.toContain('</em>');
  });
});
