import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { START } from '../../src/orchestra/camera.js';
import { Surface } from '../../src/orchestra/Surface.js';

describe('the zoom buttons', () => {
  it('say whether the picture was moved, so a phone shows them only then', () => {
    const drawn = (held: boolean) =>
      renderToStaticMarkup(
        createElement(Surface, {
          camera: { ...START, held },
          move: () => {},
          box: { width: 100, height: 100 },
          reserved: 0,
          list: false,
          children: null,
        }),
      );
    expect(drawn(false)).toContain('class="zoom" data-held="false"');
    expect(drawn(true)).toContain('class="zoom" data-held="true"');
  });
});
