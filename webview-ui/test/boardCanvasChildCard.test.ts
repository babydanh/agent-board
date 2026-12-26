import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { OrchestraJob } from '../../core/src/orchestra.js';
import { ChildCard } from '../src/company/canvas/ChildCard.js';

const STOP = 'aria-label="Dừng Hải Ly"';

const markup = (more: Partial<OrchestraJob>, readOnly = false, waits?: string) =>
  renderToStaticMarkup(
    createElement(ChildCard, {
      job: { id: 'j1', title: 'Sửa đăng nhập', after: [], state: 'run', tail: [], ...more },
      name: 'Hải Ly',
      hue: 0,
      selected: false,
      readOnly,
      ...(waits === undefined ? {} : { waits }),
      model: 'Sonnet',
      box: { x: 0, y: 0, width: 220, height: 100 },
      onOpen: () => {},
      onAct: () => Promise.resolve(''),
    }),
  );

describe("a child's card", () => {
  it('marks each line of its terminal, and cuts a long branch with an ellipsis', () => {
    const html = markup({ tail: ['⎿ cây', 'Đọc a.rs'], branch: 'cloud/danh-orch-1' });
    expect(html).toContain('● Đọc a.rs');
    expect(html).not.toContain('● ⎿');
    expect(html).toContain('<i>cloud/danh-orch-1</i>');
  });

  it('shows its two newest lines and its branch, and can be stopped', () => {
    const html = markup({ tail: ['một', 'hai', 'ba'], branch: 'worktree-agent-1' });
    expect(html).not.toContain('một');
    expect(html).toContain('hai');
    expect(html).toContain('ba');
    expect(html).toContain('worktree-agent-1');
    expect(html).toContain(STOP);
    expect(html).toContain('Sonnet');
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
    expect(html).not.toContain('Về máy nhà');
    expect(html).not.toContain(STOP);
  });

  it('offers to bring home what failed on another machine', () => {
    const html = markup({ state: 'failed', machine: 'danh' });
    expect(html).toContain('Về máy nhà');
    expect(html).toContain('danh');
  });

  it('sums up a done one in a line, with no terminal', () => {
    const html = markup({ state: 'done', tail: ['Đọc', 'Xong, 34 tệp'] });
    expect(html).toContain('Xong, 34 tệp');
    expect(html).not.toContain('cv-tty');
  });

  it('can run a stopped one again, and offers nothing once done', () => {
    expect(markup({ state: 'stopped' })).toContain('Chạy lại');
    expect(markup({ state: 'done' })).not.toContain('Chạy lại');
    expect(markup({ state: 'done' })).not.toContain(STOP);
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

  it('says what it does, and shows no engine refusal once stopped', () => {
    const html = markup({
      state: 'stopped',
      task: 'Viết lại lớp terminal',
      tail: ["The user doesn't want to proceed with this tool use."],
      error: "The user doesn't want to take this action right now.",
    });
    expect(html).toContain('Viết lại lớp terminal');
    expect(html).not.toContain('The user');
    expect(html).toContain('Đã dừng, giữ việc');
  });

  it('says for whom a waiting one waits, and why it was put there', () => {
    const html = markup({ state: 'wait', reason: 'Bạn chọn' }, false, 'chờ Giọng nói');
    expect(html).toContain('chờ Giọng nói');
    expect(html).toContain('Bạn chọn');
    expect(html).toContain('data-state="wait"');
  });

  it('asks before a command runs, and before a new branch is pushed', () => {
    const ask = {
      id: 'a',
      kind: 'permission' as const,
      text: 'Cho chạy lệnh này?',
      detail: 'git push',
      options: [],
      multi: false,
    };
    const asking = markup({ state: 'ask', ask });
    expect(asking).toContain('Cho chạy<');
    expect(asking).toContain('>Không<');
    expect(asking).toContain('git push');
    const push = markup({ state: 'wait', consent: 'cloud/danh4-orch-1' });
    expect(push).toContain('cloud/danh4-orch-1');
    expect(push).toContain('Cho đẩy<');
  });

  it('gives no yes on the card for a command it cannot show whole', () => {
    const ask = {
      id: 'a',
      kind: 'permission' as const,
      text: 'Cho chạy lệnh này?',
      options: [],
      multi: false,
    };
    for (const detail of [
      'echo "lời nhắn rất dài" && rm -rf build/cache',
      'git log\nrm -rf build',
      'echo **a**',
    ]) {
      const html = markup({ state: 'ask', ask: { ...ask, detail } });
      expect(html).not.toContain('Cho chạy<');
      expect(html).toContain('Xem lệnh<');
      expect(html).toContain('>Không<');
    }
  });

  it('drops the class name of an error before its words', () => {
    const html = markup({ state: 'failed', error: 'CloudControlError: Máy chưa có kho' });
    expect(html).toContain('>Máy chưa có kho<');
  });

  it('gives the place of its foot to the answers, and keeps the stop among them', () => {
    const ask = {
      id: 'a',
      kind: 'permission' as const,
      text: 'Cho chạy lệnh này?',
      detail: 'git push',
      options: [],
      multi: false,
    };
    const html = markup({ state: 'ask', ask, branch: 'worktree-agent-1' });
    expect(html).not.toContain('cv-foot');
    expect(html).toContain(STOP);
    expect(markup({ state: 'run' })).toContain('cv-foot');
  });

  it('has no control behind a read-only link', () => {
    expect(markup({ state: 'failed', machine: 'danh' }, true)).not.toContain('cv-child-actions');
  });
});
