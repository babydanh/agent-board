import { readFileSync } from 'node:fs';

import { describe, expect, it } from 'vitest';

import type { Orchestra, OrchestraJob } from '../../core/src/orchestra.js';
import { BUMP_SECONDS, FLY_SECONDS } from '../src/company/canvas/effects.js';
import { arc, canvasEvents } from '../src/company/canvas/events.js';
import {
  motionPlan,
  motionSlots,
  progressOf,
  TOTAL_SECONDS,
  turnsOf,
} from '../src/company/canvas/motion.js';

const job = (id: string, more: Partial<OrchestraJob> = {}): OrchestraJob => ({
  id,
  title: id.toUpperCase(),
  after: [],
  state: 'run',
  tail: [],
  ...more,
});

const one = (jobs: OrchestraJob[], talk: Orchestra['talk'] = []): Orchestra => ({
  id: 'o1',
  name: 'Họa Mi',
  folder: '/w',
  look: 0,
  state: 'running',
  chat: [],
  jobs,
  ...(talk ? { talk } : {}),
});

const said = (from: string, to: string, at: number) => ({
  from,
  to,
  text: `t${at}`,
  at,
  delivered: true,
});

describe('what happened between two pictures', () => {
  it('has nothing to show on the first picture or for a conductor that just appeared', () => {
    const now = [one([job('a', { machine: 'danh' })], [said('A', 'B', 1)])];
    expect(canvasEvents(undefined, now)).toEqual([]);
    expect(canvasEvents([], now)).toEqual([]);
  });

  it('sends a package when a child is given to another machine', () => {
    const before = [one([job('a'), job('b', { machine: 'danh' })])];
    const after = [
      one([
        job('a', { machine: 'danh' }),
        job('b', { machine: 'danh' }),
        job('c', { machine: 'danh' }),
      ]),
    ];
    expect(canvasEvents(before, after)).toEqual([
      { kind: 'package', from: 'conductor:o1', to: 'job:o1:a' },
      { kind: 'package', from: 'conductor:o1', to: 'job:o1:c' },
    ]);
  });

  it('flows a finished child back to where it is checked and merged', () => {
    const before = [one([job('a'), job('b', { state: 'done' })])];
    const after = [one([job('a', { state: 'done' }), job('b', { state: 'done' })])];
    expect(canvasEvents(before, after)).toEqual([
      { kind: 'back', from: 'job:o1:a', to: 'conductor:o1:gate' },
    ]);
  });

  it('flies a new message from who said it to who it is for', () => {
    const jobs = [job('a'), job('b')];
    const before = [one(jobs, [said('A', 'B', 1)])];
    const after = [one(jobs, [said('A', 'B', 1), said('B', 'Họa Mi', 2)])];
    expect(canvasEvents(before, after)).toEqual([
      { kind: 'letter', from: 'job:o1:b', to: 'conductor:o1', title: 'B → Họa Mi', text: 't2' },
    ]);
  });

  it('keeps to a few at a time', () => {
    const before = [one([])];
    const after = [one(Array.from({ length: 40 }, (_, i) => job(`j${i}`, { machine: 'danh' })))];
    expect(canvasEvents(before, after)).toHaveLength(8);
  });

  it('flies along an arc that lifts off the straight way', () => {
    const from = { x: 0, y: 100 };
    const to = { x: 200, y: 100 };
    expect(arc(from, to, 0)).toEqual(from);
    expect(arc(from, to, 1)).toEqual(to);
    expect(arc(from, to, 0.5).y).toBeLessThan(100);
  });
});

describe('children leave their conductor one after another', () => {
  const places = new Map([['p', { x: 0, y: 0 }]]);
  const parents = new Map([
    ['a', 'p'],
    ['b', 'p'],
  ]);

  it('numbers those that appear', () => {
    const plan = motionPlan(
      { places, parents },
      {
        places: new Map([...places, ['a', { x: 10, y: 0 }], ['b', { x: 10, y: 20 }]]),
        parents,
      },
    );
    expect([...turnsOf(plan.moves)]).toEqual([
      ['a', 0],
      ['b', 1],
    ]);
  });

  it('starts each a moment after the one before, and all arrive', () => {
    const early = TOTAL_SECONDS / 4;
    expect(progressOf(early, 0)).toBeGreaterThan(progressOf(early, 2));
    for (const order of [0, 3, 40]) {
      expect(progressOf(0, order)).toBe(0);
      expect(progressOf(TOTAL_SECONDS, order)).toBe(1);
    }
  });
});

describe('a canvas with no news keeps still', () => {
  const read = (file: string) =>
    readFileSync(new URL(`../src/company/${file}`, import.meta.url), 'utf8');

  it('has no effect that goes on for ever', () => {
    for (const file of ['canvas/canvas.css', 'projects/SessionFace.css'])
      expect(read(file), file).not.toContain('infinite');
    for (const file of ['canvas/BoardCanvas.tsx', 'canvas/motion.ts', 'canvas/effects.ts'])
      expect(read(file), file).not.toMatch(/animateMotion|repeat:\s*(-1|Infinity)|ticker\.add/);
  });

  it('moves six things at once at most, and takes the next when one has ended', () => {
    const slots = motionSlots();
    const held = Array.from({ length: 6 }, () => slots.take());
    expect(held.every((end) => end !== null)).toBe(true);
    expect(slots.take()).toBeNull();
    held[0]?.();
    held[0]?.();
    expect(slots.take()).not.toBeNull();
    expect(slots.take()).toBeNull();
  });

  it('keeps every flight under eight tenths of a second', () => {
    expect(TOTAL_SECONDS).toBeLessThan(0.8);
    expect(FLY_SECONDS + BUMP_SECONDS).toBeLessThan(0.8);
  });
});
