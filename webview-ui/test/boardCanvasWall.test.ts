import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { Orchestra, OrchestraJob } from '../../core/src/orchestra.js';
import { childName } from '../src/company/canvas/childName.js';
import { TextWall } from '../src/company/canvas/TextWall.js';
import { followedKeys, wallCards } from '../src/company/canvas/wallCards.js';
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

  it('reads in the order of the tree: the head, each project, then its workers', () => {
    const tree: Orchestra[] = [
      { ...conductor('w', [job('of-w', 'run')]), role: 'worker', parent: 'p2' },
      { ...conductor('p1', [job('of-p1', 'run')]), parent: 'h' },
      { ...conductor('p2', [job('of-p2', 'run')]), parent: 'h' },
      { ...conductor('h', [job('of-h', 'run')]), role: 'lead' },
    ];
    expect(ids(wallCards(tree, null, false))).toEqual(['of-h', 'of-p1', 'of-p2', 'of-w']);
    const tabs = [...markup(tree).matchAll(/aria-pressed="(?:true|false)">(Nhóm \w+|Tất cả)</g)];
    expect(tabs.map((tab) => tab[1])).toEqual(['Tất cả', 'Nhóm h', 'Nhóm p1', 'Nhóm p2', 'Nhóm w']);
  });

  it('follows fewer logs than the server allows, so the panel can still open one', () => {
    const many = conductor(
      'a',
      Array.from({ length: 20 }, (_, i) => job(`j${i}`, 'run')),
    );
    const followed = followedKeys(
      wallCards([many, conductor('b', [job('w', 'wait')])], null, false),
    );
    expect(followed.size).toBe(15);
    expect(followed.has('b/w')).toBe(false);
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
    expect(html).toContain(`aria-label="Dừng ${childName('a', 'busy')}"`);
    expect(html).not.toContain(`aria-label="Dừng ${childName('a', 'old')}"`);
    expect(html).toContain(`aria-label="Xem ${childName('a', 'old')} trên canvas"`);
    // Sixteen live regions would drown a screen reader.
    expect(html).toContain('aria-live="off"');
  });

  it('offers a stop only for one that is working, and names the command that asks', () => {
    const ask = {
      id: 'p',
      kind: 'permission' as const,
      text: 'Cho chạy lệnh này?',
      detail: 'pnpm db:generate',
      options: [],
      multi: false,
    };
    const html = markup([conductor('a', [job('near', 'wait'), job('q', 'ask', { ask })])]);
    expect(html).not.toContain('aria-label="Dừng');
    expect(html).toContain('<span class="cv-wall-state">pnpm db:generate</span>');
  });

  it('says in the box of a waiting child what it waits for', () => {
    const html = markup([
      conductor('a', [job('far', 'run'), job('near', 'wait', { after: ['far'] })]),
    ]);
    const boxes = html.match(/role="log".*?<\/div><\/div><\/div>/g) ?? [];
    expect(boxes.filter((box) => box.includes(`chờ ${childName('a', 'far')}`))).toHaveLength(1);
  });

  it('heads a card with the child, its task and its machine, and ends it with its state', () => {
    const html = markup([
      conductor('a', [
        job('far', 'run', { task: 'Sửa vòng chạy', machine: 'danh' }),
        job('near', 'wait', { after: ['far'] }),
        job('bad', 'failed', { error: 'CloudControlError: Chưa có kho' }),
      ]),
    ]);
    expect(html).toContain('Sửa vòng chạy');
    expect(html).toContain('>danh<');
    expect(html).toContain('Máy nhà');
    expect(html).toContain('Đang làm');
    expect(html).toContain(`chờ ${childName('a', 'far')}`);
    expect(html).toContain('>Chưa có kho<');
    expect(html).not.toContain('CloudControlError');
  });

  it('shows no engine refusal for a stopped child', () => {
    const html = markup([
      conductor('a', [job('s', 'stopped', { tail: ["The user doesn't want this."] })]),
    ]);
    expect(html).not.toContain('The user');
    expect(html).toContain('Đã dừng, giữ việc');
  });

  it('says so when there is no child', () => {
    expect(markup([])).toContain('Chưa có con nào');
  });
});
