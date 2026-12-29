import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { CanvasRail } from '../src/company/canvas/CanvasRail.js';
import { ConductorDock } from '../src/company/canvas/ConductorDock.js';
import type { BoardShellModel } from '../src/company/components/useBoardShell.js';
import { sessionFaceHue } from '../src/company/projects/projectTreeView.js';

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
  [...html.replace(/<div id="cv-rail-menu".*?<\/div>/, '').matchAll(/aria-label="([^"]*)"/g)].map(
    (match) => match[1],
  );

describe('the rail beside the canvas', () => {
  const html = renderToStaticMarkup(
    createElement(CanvasRail, {
      shell,
      view: 'canvas',
      onView: () => {},
      conductors: {
        open: false,
        desk: 0,
        onTrace: () => {},
        onToggle: () => {},
        onSettings: () => {},
      },
    }),
  );

  it("shows the mock-up's icons, and one button for everything else", () => {
    expect(onRail(html)).toEqual([
      'Trang',
      'Xưởng',
      'Phiên',
      'Chữ của mọi con',
      'Cây git',
      'Bàn trả lời',
      'Vết',
      'Thêm, 2 rủi ro đỏ',
      'Cài đặt nhạc trưởng',
    ]);
  });

  it('folds every other page and tool behind that button, by name', () => {
    const menu = /<div id="cv-rail-menu".*?<\/div>/.exec(html)?.[0] ?? '';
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

describe('the colours of faces', () => {
  it('tells apart children whose ids differ by one character', () => {
    const hues = Array.from({ length: 7 }, (_, at) => sessionFaceHue(`conductor:o1:j${at}`));
    for (const [at, hue] of hues.entries())
      for (const other of hues.slice(at + 1)) expect(Math.abs(hue - other)).toBeGreaterThan(8);
  });
});
