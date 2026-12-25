import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { OrchestraEngineInfo } from '../../core/src/orchestra.js';
import { SignInLine } from '../src/company/canvas/SignInNote.js';

const claude = (more: Partial<OrchestraEngineInfo> = {}): OrchestraEngineInfo => ({
  id: 'claude',
  name: 'Claude Code',
  installed: true,
  ...more,
});

const line = (engines: OrchestraEngineInfo[]) =>
  renderToStaticMarkup(createElement(SignInLine, { engines, onAgain: () => {} }));

describe('the line about signing in', () => {
  it('says what to do when nobody is signed in', () => {
    const html = line([claude({ signedOut: true, note: 'Chưa đăng nhập: mở trang Terminal' })]);
    expect(html).toContain('role="alert"');
    expect(html).toContain('Claude Code. Chưa đăng nhập: mở trang Terminal');
    expect(html).toContain('>Thử lại</button>');
  });

  it('is not there otherwise', () => {
    expect(line([claude()])).toBe('');
    expect(line([])).toBe('');
  });
});
