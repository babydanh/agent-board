import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { CanvasRail } from '../src/company/canvas/CanvasRail.js';
import { ConductorDock } from '../src/company/canvas/ConductorDock.js';
import type { BoardShellModel } from '../src/company/components/useBoardShell.js';

const shell = {
  activePage: 'board',
  redGuardCount: 2,
  opened: null,
  sidebarCollapsed: true,
  navItems: [
    { page: 'board', label: 'Bảng việc', icon: 'list' },
    { page: 'ledger', label: 'Cây git', icon: 'git-branch' },
    { page: 'guard', label: 'Rủi ro mất code', icon: 'shield' },
    { page: 'cloud', label: 'Cloud', icon: 'cloud' },
  ],
} as unknown as BoardShellModel;

/** The buttons on the rail itself: what is left once the folded menu is taken out. */
const onRail = (html: string) =>
  [...html.replace(/<div id="cv-more".*?<\/div>/, '').matchAll(/aria-label="([^"]*)"/g)].map(
    (match) => match[1],
  );

describe('the rail beside the canvas', () => {
  const html = renderToStaticMarkup(
    createElement(CanvasRail, {
      shell,
      view: 'canvas',
      onView: () => {},
      conductors: { open: false, onToggle: () => {}, onSettings: () => {} },
    }),
  );

  it("shows the mock-up's icons, and one button for everything else", () => {
    expect(onRail(html)).toEqual([
      'Trang',
      'Canvas',
      'Chữ của mọi con',
      'Cây git',
      'Thêm, 2 rủi ro đỏ',
      'Cài đặt nhạc trưởng',
    ]);
  });

  it('folds every other page and tool behind that button, by name', () => {
    const menu = /<div id="cv-more".*?<\/div>/.exec(html)?.[0] ?? '';
    for (const name of [
      'Bảng việc',
      'Nhạc trưởng',
      'Rủi ro mất code',
      'Cloud',
      'Danh sách phiên',
      'Tệp',
      'Vai trò',
      'Phím tắt',
    ])
      expect(menu).toContain(name);
  });
});

describe("the conductor's message box on the canvas", () => {
  it('names whom it writes to, and has one field and one button', () => {
    const html = renderToStaticMarkup(
      createElement(ConductorDock, {
        id: 'o1',
        name: 'Họa Mi',
        send: () => Promise.resolve({ ok: true }),
        onOpen: () => {},
        onOther: () => {},
      }),
    );
    expect(html).toContain('Họa Mi');
    expect(html).toContain('placeholder="Giao việc"');
    expect(html).toContain('>Gửi<');
    expect(html).toContain('aria-label="Nhắn phiên khác"');
  });
});
