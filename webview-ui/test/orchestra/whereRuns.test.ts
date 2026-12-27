import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { Orchestra } from '../../../core/src/orchestra.js';
import { OrchestraClient } from '../../src/orchestra/client.js';
import { ClientContext } from '../../src/orchestra/hooks.js';
import { WhereRuns } from '../../src/orchestra/machines/WhereRuns.js';

const markup = (mode?: string) => {
  const client = new OrchestraClient(() => {
    throw new Error('no server');
  });
  const orchestra = { id: 'o3', name: 'Salesbot', ...(mode ? { mode } : {}) } as Orchestra;
  return renderToStaticMarkup(
    createElement(ClientContext, { value: client }, createElement(WhereRuns, { orchestra })),
  );
};

describe('where the workers of one project run', () => {
  it('has the choice of the project pressed', () => {
    expect(markup('cloud')).toMatch(/aria-pressed="true"[^>]*>Cloud</);
    expect(markup('home')).toMatch(/aria-pressed="true"[^>]*>Máy nhà</);
  });
  it('follows the app when the project never said', () => {
    expect(markup()).toMatch(/aria-pressed="true"[^>]*>Như chung</);
  });
});
