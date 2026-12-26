import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { expect, it } from 'vitest';

import { ConductorDock } from '../src/company/canvas/ConductorDock.js';

it('wears the head conductor’s own face, as its card does', () => {
  const drawn = renderToStaticMarkup(
    createElement(ConductorDock, {
      id: 'h',
      name: 'Tổng',
      head: true,
      send: () => Promise.resolve({ ok: true }),
      onOpen: () => {},
      onOther: () => {},
    }),
  );
  expect(drawn).toContain('session-face--head');
});
