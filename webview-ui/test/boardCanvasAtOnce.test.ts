import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { type Route, RouteContext } from '../src/company/canvas/route.js';
import { Light } from '../src/company/canvas/Settings.js';

describe('TC-REUSE-06 how many work at once', () => {
  const show = (conductors: number) => {
    const route = { slots: [], limits: { freeGb: 2, conductors }, keep: () => {} };
    return renderToStaticMarkup(
      createElement(RouteContext, { value: route as unknown as Route }, createElement(Light)),
    );
  };
  it('is not limited, or one to eight', () => {
    const html = show(0);
    expect(html).toContain('aria-label="Thợ cùng lúc"');
    expect(html).toContain('<option value="0" selected="">Không giới hạn (theo sức máy)</option>');
    expect(html.match(/<option/g)).toHaveLength(9);
    expect(html).toContain('<option value="8">8</option>');
    expect(show(3)).toContain('<option value="3" selected="">3</option>');
  });
});
