import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { QuietList } from '../src/company/canvas/QuietSessions.js';
import { quietText } from '../src/company/canvas/tidyList.js';

const session = (sessionId: string, reason?: string) => ({
  sessionId,
  name: sessionId,
  folder: '/work',
  quietMinutes: 45,
  bytes: 5 * 1024 * 1024,
  ...(reason ? { reason } : {}),
});

describe('the sessions left quiet', () => {
  it('lets only a free one be ticked and says why not', () => {
    const html = renderToStaticMarkup(
      createElement(QuietList, {
        items: [session('free'), session('at-work', 'Đang làm')],
        ticked: new Set<string>(),
        busy: false,
        onTick: () => {},
        onSleep: () => {},
      }),
    );
    expect(html.match(/disabled=""/g)).toHaveLength(2);
    expect(html).toContain('Đang làm');
    expect(html).not.toContain('checked=""');
  });

  it('says how long in minutes, then hours', () => {
    expect([quietText(45), quietText(200)]).toEqual(['để yên 45 phút', 'để yên 3 giờ']);
  });
});
