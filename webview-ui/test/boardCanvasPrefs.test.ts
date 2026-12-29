import { afterEach, describe, expect, it, vi } from 'vitest';

import {
  DEFAULT_PREFS,
  keepAwake,
  parseCanvasPrefs,
  readCanvasPrefs,
  writeCanvasPrefs,
} from '../src/company/canvas/canvasPrefs.js';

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

describe('TC-FACTORY-20 the first screen', () => {
  const saved = (entries: Record<string, unknown>) => {
    const kept = new Map(Object.entries(entries).map(([key, one]) => [key, JSON.stringify(one)]));
    vi.stubGlobal('window', {
      localStorage: {
        getItem: (key: string) => kept.get(key) ?? null,
        setItem: (key: string, text: string) => kept.set(key, text),
      },
    });
  };
  afterEach(() => vi.unstubAllGlobals());

  it('is the factory for somebody new', () => {
    saved({});
    expect(readCanvasPrefs().view).toBe('factory');
  });

  it('takes who kept the canvas there once, with the rest as it was', () => {
    const camera = { x: 1, y: 2, k: 1, narrow: false };
    saved({ 'company.canvas.v5': { view: 'canvas', camera, unfolded: ['a'], tasks: false } });
    const first = readCanvasPrefs();
    expect(first).toMatchObject({ view: 'factory', camera, unfolded: ['a'], tasks: false });
    // Chosen again since, it stays.
    writeCanvasPrefs({ ...first, view: 'canvas' });
    expect(readCanvasPrefs().view).toBe('canvas');
  });

  it('leaves a view alone that was picked by hand', () => {
    saved({ 'company.canvas.v5': { view: 'kanban' } });
    expect(readCanvasPrefs().view).toBe('kanban');
  });

  it('also comes from the layout before, without its places', () => {
    const camera = { x: 1, y: 2, k: 1, narrow: false };
    saved({ 'company.canvas.v4': { view: 'canvas', camera, unfolded: ['a'] } });
    expect(readCanvasPrefs()).toMatchObject({ view: 'factory', camera: null, unfolded: ['a'] });
  });
});
