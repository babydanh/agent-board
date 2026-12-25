import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { Orchestra } from '../../core/src/orchestra.js';
import { type Route, RouteContext } from '../src/company/canvas/route.js';
import { SidePanel } from '../src/company/canvas/SidePanel.js';

const route = (more: Partial<Route> = {}): Route => ({
  slots: [
    { machine: '', on: true, limit: 3 },
    { machine: 'danh', on: false, limit: 2 },
  ],
  mode: 'cloud',
  flip: () => {},
  setMode: () => {},
  keep: () => {},
  move: () => {},
  trouble: '',
  ...more,
});

const orchestras = [
  {
    id: 'o1',
    jobs: [
      { id: 'j1', title: 'Chạy', state: 'run', after: [], tail: [] },
      { id: 'j2', title: 'Đợi', state: 'wait', machine: 'danh', after: [], tail: [] },
    ],
  },
] as unknown as Orchestra[];

const projects = [
  { id: 'a', name: 'Agent Board', active: true },
  { id: 'b', name: 'Salesbot', active: false },
];

const markup = (value: Route | null) =>
  renderToStaticMarkup(
    createElement(
      RouteContext,
      { value },
      createElement(SidePanel, { projects, chosen: 'a', onProject: () => {}, orchestras }),
    ),
  );

describe('the panel at the left of the canvas', () => {
  it('lists the projects, the active one marked, the chosen one pressed', () => {
    const html = markup(route());
    expect(html).toContain('Dự án');
    expect(html.match(/data-active="true"/g)).toHaveLength(1);
    expect(html).toMatch(/aria-pressed="true"[^>]*>(?:(?!<\/button>).)*Agent Board/);
  });

  it('shows where new work runs, and each machine with its switch and load', () => {
    const html = markup(route());
    expect(html).toMatch(/aria-pressed="true"[^>]*>Cloud</);
    expect(html).toContain('Tự chia');
    expect(html).toContain('1/3');
    expect(html).toContain('tắt');
    expect(html.match(/role="switch"/g)).toHaveLength(2);
    // What waits for a machine can still be sent elsewhere.
    expect(html).toContain('Đợi');
  });

  it('has only the projects where nothing is known of the machines', () => {
    const html = markup(null);
    expect(html).toContain('Salesbot');
    expect(html).not.toContain('role="switch"');
  });
});
