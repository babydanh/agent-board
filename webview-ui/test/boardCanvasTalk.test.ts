import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { OrchestraTalk } from '../../core/src/orchestra.js';
import { Talk } from '../src/company/canvas/Talk.js';

const talk: OrchestraTalk[] = [
  { from: 'Gửi tin', to: 'Nhận tin', text: 'xong <a.rs>', at: 0, delivered: false },
  { from: 'Soát', to: 'Gửi tin', text: 'đã xem', at: 1, delivered: true },
];
const markup = (title?: string) =>
  renderToStaticMarkup(createElement(Talk, { talk, ...(title === undefined ? {} : { title }) }));

describe('the messages between children', () => {
  it('shows who wrote to whom, as text, and what still waits', () => {
    const html = markup();
    expect(html).toContain('Gửi tin → Nhận tin');
    expect(html).toContain('xong &lt;a.rs&gt;');
    expect(html.match(/đang chờ/g)).toHaveLength(1);
  });

  it('shows one child only what it sent or gets, and nothing when there is nothing', () => {
    expect(markup('Nhận tin')).not.toContain('Soát');
    expect(markup('Người khác')).toBe('');
    expect(renderToStaticMarkup(createElement(Talk, {}))).toBe('');
  });
});
