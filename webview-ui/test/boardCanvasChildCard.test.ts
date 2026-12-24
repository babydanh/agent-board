import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { OrchestraJob } from '../../core/src/orchestra.js';
import { ChildCard } from '../src/company/canvas/ChildCard.js';

const markup = (more: Partial<OrchestraJob>, readOnly = false) =>
  renderToStaticMarkup(
    createElement(ChildCard, {
      job: { id: 'j1', title: 'Sửa đăng nhập', after: [], state: 'run', tail: [], ...more },
      hue: 0,
      selected: false,
      readOnly,
      box: { x: 0, y: 0, width: 220, height: 100 },
      onOpen: () => {},
      onAct: () => Promise.resolve(''),
    }),
  );

describe("a child's card", () => {
  it('shows its two newest lines and its branch, and can be stopped', () => {
    const html = markup({ tail: ['một', 'hai', 'ba'], branch: 'worktree-agent-1' });
    expect(html).not.toContain('một');
    expect(html).toContain('hai');
    expect(html).toContain('ba');
    expect(html).toContain('worktree-agent-1');
    expect(html).toContain('>Dừng<');
    expect(html).not.toContain('Chạy lại');
  });

  it('shows its lines without markdown bold', () => {
    expect(markup({ tail: ['**Kế hoạch:** sửa nút'] })).toContain('Kế hoạch: sửa nút');
  });

  it('says why it failed and offers to run it again', () => {
    const html = markup({ state: 'failed', error: 'Hết bộ nhớ', tail: ['cuối'] });
    expect(html).toContain('Hết bộ nhớ');
    expect(html).not.toContain('cuối');
    expect(html).toContain('Chạy lại');
    expect(html).not.toContain('Đưa về nhà');
    expect(html).not.toContain('>Dừng<');
  });

  it('offers to bring home what failed on another machine', () => {
    const html = markup({ state: 'failed', machine: 'danh' });
    expect(html).toContain('Đưa về nhà');
    expect(html).toContain('danh');
  });

  it('can run a stopped one again, and offers nothing once done', () => {
    expect(markup({ state: 'stopped' })).toContain('Chạy lại');
    expect(markup({ state: 'done' })).not.toContain('Chạy lại');
    expect(markup({ state: 'done' })).not.toContain('>Dừng<');
  });

  it('says what it asks and on which branch to a screen reader', () => {
    const ask = {
      id: 'a',
      kind: 'permission' as const,
      text: 'Cho đẩy không?',
      options: [],
      multi: false,
    };
    const html = markup({ state: 'ask', ask, branch: 'worktree-agent-1' });
    const label = /aria-label="([^"]*)"/.exec(html)?.[1];
    expect(label).toContain('Cho đẩy không?');
    expect(label).toContain('worktree-agent-1');
  });

  it('has no control behind a read-only link', () => {
    expect(markup({ state: 'failed', machine: 'danh' }, true)).not.toContain('cv-child-actions');
  });
});
