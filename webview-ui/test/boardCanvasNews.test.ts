import { describe, expect, it } from 'vitest';

import type { Orchestra, OrchestraJob } from '../../core/src/orchestra.js';
import { parseCanvasPrefs } from '../src/company/canvas/canvasPrefs.js';
import { finished } from '../src/company/canvas/news.js';

const conductor = (...states: OrchestraJob['state'][]) =>
  [
    {
      id: 'o1',
      name: 'Cáo',
      jobs: states.map((state, at) => ({
        id: `j${at}`,
        title: `Việc ${at}`,
        state,
        after: [],
        tail: [],
      })),
    },
  ] as unknown as Orchestra[];

describe('what is worth telling while the user looks away', () => {
  it('names each child that has just finished or failed', () => {
    expect(finished(conductor('run', 'run', 'done'), conductor('done', 'failed', 'done'))).toEqual([
      'Cáo: Việc 0 đã xong',
      'Cáo: Việc 1 bị lỗi',
    ]);
  });

  it('says nothing of what was already over when the page opened', () => {
    expect(finished([], conductor('done'))).toEqual([]);
  });

  it('is off until the user turns it on', () => {
    expect(parseCanvasPrefs(null).notify).toBe(false);
    expect(parseCanvasPrefs('{"notify":true}').notify).toBe(true);
  });
});
