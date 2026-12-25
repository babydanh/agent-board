import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { ToolSet } from '../../src/orchestra/tools/views.js';

const markup = (tools: string[] | undefined, servers?: string[]) =>
  renderToStaticMarkup(
    createElement(ToolSet, {
      tools,
      ...(servers ? { servers } : {}),
      busy: false,
      onChoose: () => {},
    }),
  );

describe('the tool set of a conductor', () => {
  it('lists the servers to tick when lean, a ticked one even when it is gone', () => {
    const html = markup(['mine'], ['codegraph']);
    expect(html).toContain('codegraph');
    expect(html).toContain('mine');
    expect(html.match(/type="checkbox"/g)).toHaveLength(2);
  });

  it('has nothing to tick when it starts every server', () => {
    expect(markup(undefined, ['codegraph'])).not.toContain('type="checkbox"');
  });
});
