import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { Orchestra } from '../../core/src/orchestra.js';
import { DeskPage } from '../src/company/canvas/DeskPage.js';
import { Desk, type DeskEntry } from '../src/company/canvas/deskQueue.js';
import { contextOf, lookOf, optionWords, titleParts } from '../src/company/canvas/deskWords.js';
import { sessionFaceHue } from '../src/company/projects/projectTreeView.js';
import { camera, START } from '../src/orchestra/camera.js';
import { connect } from './orchestra/support.js';

const conductor = (id: string, over: Partial<Orchestra> = {}): Orchestra => ({
  id,
  name: id,
  folder: `/w/${id}`,
  look: 0,
  state: 'idle',
  jobs: [],
  chat: [],
  ...over,
});
const said = [
  '**Đã xem qua**',
  '- Phiên `2ceb68b8` còn chậm.',
  '',
  '2. Phần ghi chú chờ chọn:',
  '   - **A (đề xuất):** sửa chỗ nghẽn luôn.',
  '   - **B:** đo trước rồi mới sửa.',
].join('\n');
const choice = (over: Partial<DeskEntry> = {}): DeskEntry => ({
  id: 'c1',
  kind: 'choice',
  owner: 'o1',
  who: 'Tổng',
  project: 'Tổng',
  since: 1000,
  text: '2. Phần ghi chú chờ chọn:',
  detail: said,
  options: [
    { value: 'A', label: 'A. (đề xuất): sửa chỗ nghẽn luôn.' },
    { value: 'B', label: 'B. đo trước rồi mới sửa.' },
  ],
  multi: false,
  ...over,
});
const words = (parts: { text: string }[]) => parts.map((one) => one.text).join('');

describe('TC-DESK-20 the words of a choice', () => {
  it('shows no marks of the text it was written in', () => {
    expect(words(titleParts(choice()))).toBe('Phần ghi chú chờ chọn:');
    // Cut off in the middle, half a mark is left.
    expect(words(titleParts(choice({ text: 'Không chụp của chị**, vì trên' })))).toBe(
      'Không chụp của chị, vì trên',
    );
    expect(words(titleParts(choice({ text: 'Xoá src/**/a.ts?' })))).toBe('Xoá src/**/a.ts?');
  });

  it('leaves what a permission is asked for as it is', () => {
    const entry = choice({ kind: 'permission', text: '2. **rm**', detail: said });
    expect(words(titleParts(entry))).toBe('2. **rm**');
    expect(contextOf(entry)).toBe(said);
  });

  it('says the question and its choices once', () => {
    expect(contextOf(choice())).toBe('**Đã xem qua**\n- Phiên `2ceb68b8` còn chậm.');
    // Offered elsewhere in the text, it is no choice of this question.
    const other = `C. Một lối khác\n${said}`;
    expect(contextOf(choice({ detail: other }))).toContain('C. Một lối khác');
  });

  it('tells the letter and the suggestion from the words', () => {
    expect(optionWords('A. (đề xuất): sửa chỗ nghẽn luôn.')).toEqual({
      letter: 'A',
      suggested: true,
      text: 'sửa chỗ nghẽn luôn.',
    });
    expect(optionWords('Đỏ (đề xuất)')).toEqual({ suggested: true, text: 'Đỏ' });
    expect(optionWords('Xanh')).toEqual({ suggested: false, text: 'Xanh' });
    expect(optionWords('(đề xuất)').text).toBe('(đề xuất)');
  });
});

describe('TC-DESK-21 whose it is', () => {
  const shop = conductor('o1');
  const worker = conductor('w1', { role: 'worker', parent: 'o1' });

  it('has the face and the colour its tile has on the canvas', () => {
    expect(lookOf(choice(), [shop]).hue).toBe(sessionFaceHue('o1'));
    // A worker wears its project's.
    expect(lookOf(choice({ owner: 'w1' }), [shop, worker]).hue).toBe(sessionFaceHue('o1'));
    expect(lookOf(choice({ owner: 'gone' }), []).hue).toBe(sessionFaceHue('gone'));
    expect(lookOf(choice(), [conductor('o1', { role: 'lead' })]).variant).toBe('head');
  });

  it('has the colour of the project its folder belongs to', () => {
    const head = conductor('o9', { role: 'lead' });
    const under = [shop, conductor('o2', { folder: shop.folder })].map((one) => ({
      ...one,
      parent: 'o9',
    }));
    expect(lookOf(choice({ owner: 'o2' }), [head, ...under]).hue).toBe(sessionFaceHue('o1'));
    expect(lookOf(choice({ owner: 'o9' }), [head, ...under]).hue).toBe(sessionFaceHue('o9'));
  });

  it('is drawn with it, in the queue and on the item', () => {
    const { client, last } = connect();
    last().open();
    last().receive({ type: 'snapshot', orchestras: [shop] });
    const desk = new Desk(client);
    desk.push([choice()], [shop]);
    const html = renderToStaticMarkup(
      createElement(DeskPage, {
        desk,
        orchestras: [shop],
        loaded: true,
        trouble: '',
        beside: true,
        onClose: () => {},
        onReasons: () => {},
      }),
    );
    expect(html.match(/class="session-face/g)!.length).toBeGreaterThanOrEqual(2);
    expect(html).toContain(`--face-hue:${sessionFaceHue('o1')}`);
    expect(html).not.toContain('**');
  });

  it('names the tiles that may stand for it, the nearest first', () => {
    const { client } = connect();
    const desk = new Desk(client);
    desk.push([choice({ owner: 'w1', jobId: 'j1' })], [shop, worker]);
    const before = desk.getAsked();
    expect(JSON.parse(before)).toEqual([['c1', 'w1', 'j1']]);
    // Only what is asked may draw the canvas again.
    desk.push([choice({ owner: 'w1', jobId: 'j1' })], [{ ...shop }, worker]);
    expect(desk.getAsked()).toBe(before);
  });
});

describe('TC-DESK-22 the canvas goes to who asks', () => {
  const at = camera(START, { type: 'resize', size: { width: 1400, height: 900 } });
  const box = { x: 2000, y: 1000, width: 480, height: 300 };
  const aim = { type: 'aim', box, beside: 460, reserved: 100, least: 0.8 } as const;

  it('puts it in the middle of what the desk leaves free, large enough to read', () => {
    const seen = camera({ ...at, k: 0.24 }, aim);
    expect(seen.k).toBe(0.8);
    expect(seen.x + (box.x + box.width / 2) * seen.k).toBeCloseTo((1400 - 460) / 2);
    expect(seen.y + (box.y + box.height / 2) * seen.k).toBeCloseTo((900 - 100) / 2);
    expect(seen).toMatchObject({ held: true, ease: true });
  });

  it('keeps a larger picture, as far as the tile fits', () => {
    expect(camera({ ...at, k: 1.2 }, aim).k).toBe(1.2);
    const tall = camera({ ...at, k: 1.2 }, { ...aim, box: { ...box, height: 1600 } });
    expect(tall.k * 1600).toBeLessThanOrEqual(800);
  });
});
