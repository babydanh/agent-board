import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { OrchestraAccount, OrchestraEngineInfo } from '../../../core/src/orchestra.js';
import { AccountField, AccountList } from '../../src/orchestra/accounts/views.js';
import { EngineField } from '../../src/orchestra/engines/views.js';
import { FEATURES } from '../../src/orchestra/features.js';

const engines: OrchestraEngineInfo[] = [
  { id: 'claude', name: 'Claude Code', installed: true, version: '2' },
  { id: 'omp', name: 'omp', installed: false, note: 'Chưa cài omp' },
];
const standard: OrchestraAccount = {
  id: 'standard',
  name: 'Đang đăng nhập',
  engine: 'claude',
  state: 'unknown',
  standard: true,
};
const work: OrchestraAccount = {
  id: 'Công ty',
  name: 'Công ty',
  engine: 'claude',
  state: 'signed_out',
  standard: false,
};

describe('the engine of a new conductor', () => {
  const field = (engine: 'claude' | 'omp', list = engines) =>
    renderToStaticMarkup(createElement(EngineField, { engines: list, engine }));

  it('is a field of the create form, with what is not installed off', () => {
    expect(FEATURES.engines.createForm).toBeDefined();
    const markup = field('claude');
    expect(markup).toContain('name="engine"');
    expect(markup).toMatch(/<option value="omp" disabled="">/);
  });

  it('says what the chosen engine cannot do', () => {
    expect(field('omp')).toContain('Chưa cài omp');
    expect(field('claude')).not.toContain('Chưa cài omp');
  });
});

describe('the account of a conductor', () => {
  it('has a place in the create form and in the panel', () => {
    expect(FEATURES.accounts.createForm).toBeDefined();
    expect(FEATURES.accounts.conductorTab?.label).toBe('Tài khoản');
  });

  it('is only offered when there is a choice', () => {
    const field = (accounts: OrchestraAccount[]) =>
      renderToStaticMarkup(createElement(AccountField, { accounts }));
    expect(field([standard])).toBe('');
    expect(field([standard, work])).toContain('name="account"');
  });

  it('marks the one in use and what is signed out', () => {
    const markup = renderToStaticMarkup(
      createElement(AccountList, {
        accounts: [standard, work],
        current: 'Công ty',
        busy: false,
        onChoose: () => {},
      }),
    );
    expect(markup).toMatch(/aria-pressed="false"[^>]*>Đang đăng nhập/);
    expect(markup).toMatch(/aria-pressed="true"[^>]*>Công ty/);
    expect(markup).toContain('chưa đăng nhập');
  });
});
