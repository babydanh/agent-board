import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';

import type { OrchestraEngineInfo } from '../../core/src/orchestra.js';
import { engineWords, watchSignIn, whenOpen } from '../src/company/canvas/signIn.js';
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

describe('asking who is signed in', () => {
  it('asks once the line to the engine opens, and again after it was lost', () => {
    let connection = 'connecting';
    let changed = () => {};
    const request = vi.fn(() => Promise.resolve({ ok: false }));
    const client = {
      getState: () => ({ connection }),
      subscribe: (listener: () => void) => {
        changed = listener;
        return () => {};
      },
      request,
    } as unknown as Parameters<typeof watchSignIn>[0];
    watchSignIn(client, () => {});
    const at = (next: string) => {
      connection = next;
      changed();
      return request.mock.calls.length;
    };
    expect(request).not.toHaveBeenCalled();
    expect([at('open'), at('open'), at('closed'), at('open')]).toEqual([1, 1, 1, 2]);
  });
});

describe('what Settings says of an engine', () => {
  it('says signed in only when that is known', () => {
    const known = claude({ version: '2.1.0', signedIn: true });
    expect(engineWords(known)).toBe('đã đăng nhập');
    expect(engineWords(claude({ version: '2.1.0' }))).toBe('2.1.0');
    expect(engineWords(claude({ signedOut: true, note: 'Chưa đăng nhập' }))).toBe('Chưa đăng nhập');
    expect(engineWords(claude({ installed: false }))).toBe('chưa cài');
  });
});

describe('a list the clean-up window asks for', () => {
  it('is asked each time the line opens, never while it is down, and no more once closed', () => {
    let connection = 'lost';
    const listeners = new Set<() => void>();
    const client = {
      getState: () => ({ connection }),
      subscribe: (listener: () => void) => {
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
    } as unknown as Parameters<typeof whenOpen>[0];
    const ask = vi.fn();
    const stop = whenOpen(client, ask);
    const at = (next: string) => {
      connection = next;
      for (const listener of listeners) listener();
      return ask.mock.calls.length;
    };
    expect(ask).not.toHaveBeenCalled();
    expect([at('open'), at('open'), at('lost'), at('open')]).toEqual([1, 1, 1, 2]);
    stop();
    expect([at('lost'), at('open')]).toEqual([2, 2]);
  });
});
