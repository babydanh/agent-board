import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { OrchestraSession } from '../../../core/src/orchestra.js';
import { FEATURES } from '../../src/orchestra/features.js';
import { SessionList } from '../../src/orchestra/sessions/SessionList.js';
import { nameFor } from '../../src/orchestra/sessions/words.js';

const session = (x: Partial<OrchestraSession>): OrchestraSession => ({
  sessionId: 'a',
  engine: 'claude',
  title: 'Sửa <b>',
  folder: 'C:\\du-an\\giai-dau',
  updatedAt: 0,
  source: 'terminal',
  live: false,
  ...x,
});

const markup = (sessions: OrchestraSession[]) =>
  renderToStaticMarkup(
    createElement(SessionList, { sessions, onRead: () => {}, onTake: () => {} }),
  );

describe('F6 sessions elsewhere', () => {
  it('is loaded from the registry', () => {
    expect(FEATURES.sessions.allView).toBeTypeOf('function');
  });

  it('offers to take over only a Claude Code session that does not run', () => {
    const list = markup([
      session({}),
      session({ sessionId: 'b', live: true, source: 'herdr' }),
      session({ sessionId: 'c', engine: 'omp' }),
    ]);
    expect(list).toContain('Sửa &lt;b&gt;');
    expect(list.match(/>Xem</g)).toHaveLength(3);
    expect(list.match(/>Tiếp tục</g)).toHaveLength(1);
    expect(list).toContain('đang chạy');
    expect(list).toContain('herdr');
    expect(list).toContain('giai-dau');
  });

  it('says when there is none', () => {
    expect(markup([])).toContain('Không có phiên nào');
  });

  it('names a new conductor after the project folder, short enough to show', () => {
    expect(nameFor('C:\\du-an\\giai-dau\\')).toBe('giai-dau');
    expect(nameFor('/home/x/a-very-long-project-name')).toBe('a-very-long-proj');
    expect(nameFor('/')).toBe('Phiên cũ');
  });
});
