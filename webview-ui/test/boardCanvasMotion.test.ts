import { readdirSync, readFileSync } from 'node:fs';

import { describe, expect, it } from 'vitest';

import * as motion from '../src/company/canvas/motion.js';
import { motionPlan, stands, wireTransform } from '../src/company/canvas/motion.js';

const box = (x: number, y: number) => ({ x, y, width: 100, height: 40 });
const map = (entries: Record<string, ReturnType<typeof box>>) => new Map(Object.entries(entries));
// The picture drawn now knows nothing of the card that left: only the one before does.
const parentsBefore = new Map([
  ['child', 'lead'],
  ['gone', 'lead'],
]);
const parents = new Map([
  ['child', 'lead'],
  ['new', 'lead'],
]);

describe('what moves when the layout changes', () => {
  const before = map({ lead: box(0, 0), child: box(0, 100), gone: box(200, 100) });
  const after = map({ lead: box(50, 0), child: box(50, 200), new: box(250, 100) });
  const plan = motionPlan({ places: before, parents: parentsBefore }, { places: after, parents });

  it('starts a moved card where it was and a new child at its parent', () => {
    expect(plan.moves).toEqual([
      { key: 'lead', dx: -50, dy: 0, appears: false },
      { key: 'child', dx: -50, dy: -100, appears: false },
      { key: 'new', dx: -200, dy: -100, appears: true },
    ]);
  });

  it('sends a card that is gone back to its parent', () => {
    expect(plan.leaving).toEqual([{ key: 'gone', into: 'lead', dx: -150, dy: -100 }]);
  });

  it('moves nothing on the first picture or when nothing changed', () => {
    const now = { places: after, parents };
    expect(motionPlan({ places: new Map(), parents }, now)).toEqual({ moves: [], leaving: [] });
    expect(motionPlan(now, now)).toEqual({ moves: [], leaving: [] });
  });
});

describe('a wire follows its two cards', () => {
  const from = { x: 10, y: 10 };
  const to = { x: 30, y: 50 };

  it('stands where the cards were at the start and as drawn at the end', () => {
    const was = { from: { x: 0, y: 0 }, to: { x: 40, y: 80 } };
    // (10,10) goes to (0,0) and (30,50) to (40,80).
    expect(wireTransform({ from, to }, was)).toBe('matrix(2 0 0 2 -20 -20)');
    expect(wireTransform({ from, to }, { from, to })).toBe('matrix(1 0 0 1 0 0)');
  });

  it('is only shifted along an axis it has no length in', () => {
    const flat = { from, to: { x: 10, y: 50 } };
    const moved = { from: { x: 15, y: 10 }, to: { x: 15, y: 50 } };
    expect(wireTransform(flat, moved)).toBe('matrix(1 0 0 1 5 0)');
  });
});

describe('TC-LIGHT-01 the cost of standing by', () => {
  it('has no animation for ever: the page would be drawn sixty times a second for it', () => {
    const folder = new URL('../src/company/canvas/', import.meta.url);
    const sheets = readdirSync(folder).filter((name) => name.endsWith('.css'));
    expect(sheets.length).toBeGreaterThan(1);
    for (const name of sheets)
      expect(readFileSync(new URL(name, folder), 'utf8'), name).not.toContain('infinite');
  });
  it('TC-WIRE-11 has no clock that moves the wires, nor dashes that run', () => {
    expect(Object.keys(motion)).not.toContain('useFlow');
    for (const name of ['canvas.css', 'tiles.css']) {
      const sheet = readFileSync(new URL(`../src/company/canvas/${name}`, import.meta.url), 'utf8');
      expect(sheet, name).not.toMatch(/cv-edge-dash|cv-dash|dashoffset/);
    }
  });
});

describe('whether anything may move', () => {
  it('stands still with reduced motion or a hidden window', () => {
    expect(stands(true, false)).toBe(true);
    expect(stands(false, true)).toBe(true);
    expect(stands(false, false)).toBe(false);
  });
});
