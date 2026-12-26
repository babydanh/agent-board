import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { CloudKept } from '../src/company/canvas/CloudKept.js';

const markup = (items: Parameters<typeof CloudKept>[0]['items']) =>
  renderToStaticMarkup(createElement(CloudKept, { items }));

describe('what stays on the cloud, in the clean-up window', () => {
  it('says the machine, the task, why it is there and its size, with nothing to tick', () => {
    const html = markup([
      { machine: 'danh3', slug: 'orch-o1-p1-1', why: 'Chưa gộp vào nhánh đang mở', kb: 2048 },
      { machine: 'danh4', slug: 'orch-o1-p1-2', why: 'Đã dừng', kb: 0 },
    ]);
    expect(html).toContain('Trên cloud');
    expect(html).toContain('danh3 · orch-o1-p1-1');
    expect(html).toContain('Chưa gộp vào nhánh đang mở');
    expect(html).toContain('2 MB');
    expect(html).toContain('Đã dừng');
    expect(html).not.toContain('<input');
  });

  it('is not there when nothing is', () => {
    expect(markup([])).toBe('');
  });
});
