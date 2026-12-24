import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { Orchestra, OrchestraJob } from '../../core/src/orchestra.js';
import { TextWall } from '../src/company/canvas/TextWall.js';
import { wallCards } from '../src/company/canvas/wallCards.js';
import { OrchestraClient } from '../src/orchestra/client.js';

const job = (id: string, state: OrchestraJob['state'], more: Partial<OrchestraJob> = {}) => ({
  id,
  title: `Việc ${id}`,
  after: [],
  state,
  tail: [],
  ...more,
});

const conductor = (id: string, jobs: OrchestraJob[]): Orchestra => ({
  id,
  name: `Nhóm ${id}`,
  folder: '/work',
  look: 0,
  state: 'running',
  jobs,
  chat: [],
});

const everyone = [
  conductor('a', [job('old', 'done', { endedAt: 1 }), job('next', 'wait')]),
  conductor('b', [job('new', 'failed', { endedAt: 9 }), job('busy', 'run'), job('q', 'ask')]),
];
const ids = (cards: ReturnType<typeof wallCards>) => cards.map((card) => card.job.id);

describe('the page of every child', () => {
  it('puts what works first, then what waits, then what ended, the newest first', () => {
    expect(ids(wallCards(everyone, null, false))).toEqual(['busy', 'q', 'next', 'new', 'old']);
  });

  it('shows one conductor, or only what works', () => {
    expect(ids(wallCards(everyone, 'a', false))).toEqual(['next', 'old']);
    expect(ids(wallCards(everyone, null, true))).toEqual(['busy', 'q']);
  });

  const markup = (orchestras: Orchestra[]) =>
    renderToStaticMarkup(
      createElement(TextWall, {
        client: new OrchestraClient(() => {
          throw new Error('no socket');
        }),
        orchestras,
        onShow: () => {},
      }),
    );

  it("shows a child's lines, and a stop only for what can still run", () => {
    const html = markup([
      conductor('a', [job('busy', 'run', { tail: ['$ npm test'] }), job('old', 'done')]),
    ]);
    expect(html).toContain('$ npm test');
    expect(html).toContain('aria-label="Dừng Việc busy"');
    expect(html).not.toContain('aria-label="Dừng Việc old"');
  });

  it('says so when there is no child', () => {
    expect(markup([])).toContain('Chưa có con nào');
  });
});
