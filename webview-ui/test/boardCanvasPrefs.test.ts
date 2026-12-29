import { describe, expect, it } from 'vitest';

import { DEFAULT_PREFS, keepAwake, parseCanvasPrefs } from '../src/company/canvas/canvasPrefs.js';

describe('canvas prefs', () => {
  it('reads back what was written', () => {
    const prefs = {
      view: 'kanban',
      camera: { x: -20, y: 4, k: 0.8, narrow: false },
      unfolded: ['a'],
      notify: true,
      panel: false,
      desk: true,
      tasks: false,
      moved: { 'conductor:o1': { dx: 4, dy: -2, dw: 0, dh: 10 } },
    } as const;
    expect(parseCanvasPrefs(JSON.stringify(prefs))).toEqual(prefs);
  });

  it.each([
    null,
    '',
    '[]',
    '{"camera":{"x":"1","y":0,"k":1}}',
    '{"camera":{"x":1,"y":0,"k":0,"narrow":false}}',
  ])('falls back on %s', (raw) => {
    expect(parseCanvasPrefs(raw)).toEqual(DEFAULT_PREFS);
  });
});

describe('keepAwake', () => {
  it('keeps an agent in sight for a while after it goes to rest', () => {
    const first = keepAwake(new Map(), ['a', 'b'], 0, 100);
    const later = keepAwake(first, ['b'], 60, 100);
    expect([...later.keys()]).toEqual(['a', 'b']);
    expect([...keepAwake(later, ['b'], 150, 100).keys()]).toEqual(['b']);
  });
});

it('shows the panel at the side until it was closed', () => {
  expect(parseCanvasPrefs(JSON.stringify({ view: 'canvas' })).panel).toBe(true);
});

it('remembers the page of every child as the view', () => {
  expect(parseCanvasPrefs(JSON.stringify({ view: 'text' })).view).toBe('text');
});
