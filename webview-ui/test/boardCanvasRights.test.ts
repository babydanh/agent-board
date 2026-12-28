import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { OrchestraDefaults } from '../../core/src/orchestra.js';
import { Switches } from '../src/company/canvas/Settings.js';

const show = (defaults: OrchestraDefaults) =>
  renderToStaticMarkup(
    createElement(Switches, {
      defaults,
      change: () => Promise.resolve(),
      notify: false,
      onNotify: () => {},
    }),
  );
const button = (html: string, name: string) =>
  new RegExp(`<button[^>]*aria-label="${name}"[^>]*>`).exec(html)?.[0];

describe('full rights in the settings', () => {
  it('TC-RIGHTS-01 are a switch of their own, on when nothing was saved, and say what still asks', () => {
    const html = show({ askPlan: false, keepAwake: true });
    expect(button(html, 'Toàn quyền')).toContain('="true"');
    expect(button(html, 'Hỏi trước khi chạy kế hoạch')).not.toContain('="true"');
    for (const still of ['nhánh chung', 'GitHub', 'deploy', 'publish', 'bí mật'])
      expect(html).toContain(still);
    const off = show({ askPlan: true, fullRights: false, keepAwake: true });
    expect(button(off, 'Toàn quyền')).not.toContain('="true"');
  });
});
