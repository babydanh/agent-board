import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { OrchestraShare } from '../../../core/src/orchestra.js';
import { FEATURES } from '../../src/orchestra/features.js';
import { ShareView } from '../../src/orchestra/share/ShareView.js';

const view = (share?: OrchestraShare, error = '') =>
  renderToStaticMarkup(
    createElement(ShareView, {
      share,
      error,
      busy: false,
      onStart: () => {},
      onEnd: () => {},
      onCopy: () => {},
      copied: false,
    }),
  );

describe('F11 read-only link', () => {
  it('is a tab of the conductor', () => {
    expect(FEATURES.share.conductorTab?.label).toBe('Chia sẻ');
  });

  it('says who can read and where it opens before a link is made', () => {
    const off = view({ state: 'off', viewers: 0 });
    expect(off).toContain('Tạo link');
    expect(off).toContain('chỉ xem');
    expect(off).toContain('máy này');
    expect(off).not.toContain('Tắt link');
  });

  it('shows the link, its end and who looks, and ends by hand', () => {
    const on = view({
      state: 'on',
      url: 'http://127.0.0.1:5000/?token=t',
      endsAt: Date.UTC(2030, 0, 1),
      viewers: 2,
    });
    expect(on).toContain('http://127.0.0.1:5000/?token=t');
    expect(on).toContain('2 người đang xem');
    expect(on).toContain('Tắt link');
    expect(on).not.toContain('Tạo link');
  });

  it('shows why it failed', () => {
    expect(view(undefined, 'Đã đủ 20 link')).toContain('Đã đủ 20 link');
  });
});
