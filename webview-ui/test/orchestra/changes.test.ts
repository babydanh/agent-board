import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { OrchestraChanges } from '../../../core/src/orchestra.js';
import { Diff, FileList } from '../../src/orchestra/changes/views.js';
import { FEATURES } from '../../src/orchestra/features.js';

const list = (changes?: OrchestraChanges) =>
  renderToStaticMarkup(createElement(FileList, { changes, onPick: () => {} }));

describe('the changes of a job', () => {
  it('is a tab of the job panel', () => {
    expect(FEATURES.changes.jobTab?.label).toBe('Thay đổi');
  });

  it('lists each file with what happened to it and its lines', () => {
    const markup = list({
      branch: 'worktree-agent-x',
      base: '1234abcd',
      truncated: true,
      files: [
        { path: 'src/a.ts', state: 'modified', added: 14, removed: 3 },
        { path: 'src/new.ts', from: 'src/old.ts', state: 'renamed', added: 0, removed: 0 },
        { path: 'logo.png', state: 'added' },
      ],
    });
    expect(markup.match(/<button/g)).toHaveLength(3);
    for (const shown of ['src/a.ts', '+14', '−3', 'src/old.ts', 'đổi tên', 'mới', 'còn nữa']) {
      expect(markup).toContain(shown);
    }
  });

  it('says when there is nothing to tell', () => {
    expect(list()).toContain('Đang đọc');
    expect(list({ files: [], truncated: false })).toContain('không có worktree riêng');
    expect(list({ branch: 'b', files: [], truncated: false })).toContain('Chưa đổi tệp nào');
  });

  it('says when the end of a diff is not there', () => {
    const diff = (cut: boolean) =>
      renderToStaticMarkup(createElement(Diff, { hunks: [], binary: false, cut }));
    expect(diff(true)).toContain('không hiện hết');
    expect(diff(false)).not.toContain('không hiện hết');
  });

  it('colours the lines of a diff and says when a file is binary', () => {
    const markup = renderToStaticMarkup(
      createElement(Diff, {
        hunks: [{ header: '@@ -1 +1 @@', lines: ['-a', '+b', ' c'] }],
        binary: false,
      }),
    );
    expect(markup).toContain('class="del">-a');
    expect(markup).toContain('class="add">+b');
    const binary = renderToStaticMarkup(createElement(Diff, { hunks: [], binary: true }));
    expect(binary).toContain('không xem được');
  });
});
