import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { layoutCanvas, type LayoutItem } from '../src/company/canvas/canvasLayout.js';
import type { CanvasFace } from '../src/company/canvas/canvasModel.js';
import { gateLabel, litKey, wireInto } from '../src/company/canvas/canvasWires.js';
import { createLit } from '../src/company/canvas/lit.js';
import {
  dropped,
  frameKey,
  layoutTiles,
  type MovedTiles,
  moveTiles,
  STILL,
  type TileLayout,
} from '../src/company/canvas/tileLayout.js';
import { type DrawnWire, Wires } from '../src/company/canvas/Wires.js';
import { cornersOf, piecesOf, runTogether, tangles } from './wireGeometry.js';

const face = (mood: string, state?: string) =>
  ({ mood, ...(state ? { job: { state } } : {}) }) as unknown as CanvasFace;

describe('wires of the workflow', () => {
  it('runs into a working card, is dashed into a waiting one, and rests otherwise', () => {
    expect(wireInto(face('work', 'run'))).toBe('run');
    expect(wireInto(face('idle', 'wait'))).toBe('wait');
    expect(wireInto(face('idle', 'done'))).toBe('on');
    expect(wireInto(face('work'))).toBe('run');
    expect(wireInto(undefined)).toBe('on');
    // Who waits for the user is found along the wire, and so is who sleeps.
    expect(wireInto(face('waiting', 'ask'))).toBe('ask');
    expect(wireInto(face('waiting'))).toBe('ask');
    expect(wireInto(face('sleep'))).toBe('off');
  });

  it('never says work was merged that it cannot know of', () => {
    const done = [face('idle', 'done'), face('idle', 'stopped')];
    expect(gateLabel(face('work'), [...done, face('work', 'run')])).toBe('chờ các con');
    expect(gateLabel(face('work'), [...done, face('error', 'failed')])).toBe('có con hỏng');
    expect(gateLabel(face('waiting'), done)).toBe('chờ bạn');
    expect(gateLabel(face('work'), done)).toBe('đang kiểm');
    expect(gateLabel(face('idle'), done)).toBe('các con đã xong');
  });
});

const lead = (key: string, children: LayoutItem[] = [], over: Partial<LayoutItem> = {}) =>
  ({ key, size: 'lead', children, ...over }) satisfies LayoutItem;
const job = (key: string, over: Partial<LayoutItem> = {}) =>
  ({ key, size: 'live', children: [], ...over }) satisfies LayoutItem;
const under = (items: LayoutItem[]) => [{ id: 'g', strip: false, items }];
const crew = (key: string, count: number) =>
  Array.from({ length: count }, (_, i) => job(`${key}.${i}`));

/** The same numbers each time, so that what fails fails again. */
function dice(seed: number) {
  let at = seed;
  return (most: number) => {
    at = (at * 1103515245 + 12345) % 2147483648;
    return Math.floor((at / 2147483648) * most);
  };
}

/** Projects of every kind: with none to nine workers, leads below leads, waits and rows at rest. */
function anyScene(seed: number): LayoutItem[] {
  const roll = dice(seed);
  const workers = (key: string) => {
    const some: LayoutItem[] = crew(key, roll(10));
    return some.map((one, i) => ({
      ...one,
      ...(i > 0 && roll(4) === 0 ? { after: `${key}.${roll(i)}` } : {}),
    }));
  };
  const project = (_: unknown, i: number): LayoutItem => {
    const key = `p${i}`;
    const kids = workers(key);
    if (roll(3) === 0) kids.push(lead(`${key}.web`, [lead(`${key}.deep`, crew(`${key}.d`, 2))]));
    if (roll(3) === 0) {
      kids.push({ key: `${key}:rest`, size: 'rest', children: [] });
      kids.push(...[0, 1, 2].map((n) => lead(`${key}.r${n}`, [], { rests: true })));
    }
    if (roll(4) === 0) kids.push(lead(`${key}.peer`, crew(`${key}.q`, 2), { peer: true }));
    return lead(key, kids);
  };
  const projects = Array.from({ length: 1 + roll(8) }, project);
  return [lead('head', [...projects, ...crew('h', roll(3))])];
}

/** Some tiles folded, some stretched. */
function resized(layout: TileLayout, seed: number): MovedTiles {
  const roll = dice(seed);
  return Object.fromEntries(
    [...layout.items.keys()].flatMap((key) => {
      if (key.endsWith(':rest') || roll(4) > 0) return [];
      const size = { dw: roll(400) - 150, dh: roll(500) - 150 };
      return [[key, roll(2) === 0 ? { ...size, folded: true } : size]];
    }),
  );
}

const SEEDS = Array.from({ length: 40 }, (_, i) => i + 1);

describe('wires that can be followed', () => {
  it('TC-WIRE-01 give every project a lane and a start of its own', () => {
    for (let count = 1; count <= 8; count += 1) {
      const items = [
        lead(
          'head',
          Array.from({ length: count }, (_, i) => lead(`p${i}`, crew(`p${i}`, i))),
        ),
      ];
      const layout = layoutTiles(under(items));
      expect(tangles(layout, ['head']), `${count} projects`).toEqual([]);
      const wires = layout.edges.filter((one) => one.from === 'head');
      const starts = wires.map((one) => cornersOf(one.path)[0].x).sort((a, b) => a - b);
      starts.slice(1).forEach((x, i) => expect(x - starts[i]).toBeGreaterThanOrEqual(14));
    }
  });

  it('TC-WIRE-02 cross no other wire of the head on the way to a project', () => {
    const items = [
      lead(
        'head',
        Array.from({ length: 8 }, (_, i) => lead(`p${i}`, crew(`p${i}`, i % 4))),
      ),
    ];
    const wires = layoutTiles(under(items)).edges.filter((one) => one.from === 'head');
    const across = (a: string, b: string) =>
      piecesOf(a).some(([p, q]) =>
        piecesOf(b).some(
          ([r, s]) =>
            p.y === q.y &&
            r.x === s.x &&
            Math.min(p.x, q.x) < r.x &&
            r.x < Math.max(p.x, q.x) &&
            Math.min(r.y, s.y) < p.y &&
            p.y < Math.max(r.y, s.y),
        ),
      );
    for (const a of wires)
      for (const b of wires) if (a !== b) expect(across(a.path, b.path)).toBe(false);
  });

  it('TC-WIRE-03 leave more room above the projects the more of them there are', () => {
    const room = (count: number) => {
      const items = [
        lead(
          'head',
          Array.from({ length: count }, (_, i) => lead(`p${i}`)),
        ),
      ];
      const { items: at } = layoutTiles(under(items));
      return at.get('p0')!.y - at.get('head')!.y - at.get('head')!.height;
    };
    expect(room(8) - room(2)).toBeGreaterThanOrEqual(6 * 14);
  });

  it('TC-WIRE-04 share no stretch and pass through no tile, in projects of every kind', () => {
    for (const seed of SEEDS)
      expect(tangles(layoutTiles(under(anyScene(seed))), ['head']), `scene ${seed}`).toEqual([]);
  });

  it('TC-WIRE-05 the same with tiles folded and stretched', () => {
    for (const seed of SEEDS) {
      const items = under(anyScene(seed));
      const layout = layoutTiles(items, resized(layoutTiles(items), seed));
      expect(tangles(layout, ['head']), `scene ${seed}`).toEqual([]);
    }
  });

  it('TC-WIRE-06 the same with frames and tiles the user put elsewhere', () => {
    for (const seed of SEEDS) {
      const roll = dice(seed * 7);
      const items = under(anyScene(seed));
      let moved: MovedTiles = {};
      for (let turn = 0; turn < 3; turn += 1) {
        const now = layoutTiles(items, moved);
        const keys = [...now.items.keys()].filter((key) => !key.endsWith(':rest'));
        const frames = now.frames.map((one) => frameKey(one.lead));
        const from = turn === 1 ? keys.filter((key) => !frames.includes(frameKey(key))) : frames;
        const key = from[roll(from.length)];
        const far = { dx: roll(3000) - 1500, dy: roll(2400) - 700 };
        moved = dropped(now, moved, key, far);
        expect(tangles(layoutTiles(items, moved), ['head']), `scene ${seed}, ${key}`).toEqual([]);
      }
    }
  });

  it('TC-WIRE-07 stay whole while something is held, and inside its frame go along with it', () => {
    const items = [lead('head', [lead('a', crew('a', 5)), lead('b', crew('b', 2))])];
    const layout = layoutTiles(under(items));
    const now = moveTiles(layout, { [frameKey('a')]: { ...STILL, dx: 90, dy: 700 } });
    const at = (one: TileLayout, to: string) =>
      cornersOf(one.edges.find((edge) => edge.to === to)!.path);
    at(now, 'a.4').forEach((point, i) => {
      expect(point.x).toBeCloseTo(at(layout, 'a.4')[i].x + 90);
      expect(point.y).toBeCloseTo(at(layout, 'a.4')[i].y + 700);
    });
    expect(at(now, 'a').at(-1)!.y).toBe(now.frames[0].box.y);
    expect(at(now, 'b.1')).toEqual(at(layout, 'b.1'));
  });

  it('TC-WIRE-08 on a phone share no stretch between leads and pass through no card', () => {
    for (const seed of SEEDS) {
      const gated = (item: LayoutItem): LayoutItem => ({
        ...item,
        children: item.children.map(gated),
        ...(item.size === 'lead' && item.key !== 'head' ? { gate: `${item.key}:gate` } : {}),
      });
      const layout = layoutCanvas(under(anyScene(seed).map(gated)), true);
      expect(tangles(layout), `scene ${seed}`).toEqual([]);
    }
  });

  it('TC-WIRE-09 finds the tangles of wires that do run together or through a tile', () => {
    const box = { x: 0, y: 0, width: 10, height: 10 };
    expect(piecesOf('M0 0L0 20Q0 30 10 30L50 30')).toHaveLength(3);
    expect(
      runTogether(
        [
          { x: 0, y: 5 },
          { x: 9, y: 5 },
        ],
        [
          { x: 8, y: 7 },
          { x: 20, y: 7 },
        ],
        3,
      ),
    ).toBe(true);
    const layout = layoutTiles(under([lead('a', [job('b')])]));
    const edges = [
      { from: 'x', to: 'y', path: 'M-5 5L30 5' },
      { from: 'z', to: 'y', path: 'M20 5L40 5' },
    ];
    expect(tangles({ ...layout, frames: [], items: new Map([['t', box]]), edges })).toEqual([
      'x>y runs together with z>y',
      'x>y passes through t',
    ]);
  });
});

describe('TC-WIRE-10 what the wires show', () => {
  const wire = (from: string, to: string, state: DrawnWire['state'] = 'on'): DrawnWire => ({
    from,
    to,
    state,
    hue: 120,
    project: false,
    path: 'M0 0L0 9',
  });
  const wires = [wire('a', 'b', 'run'), wire('b', 'c'), wire('d', 'e', 'wait')];
  const draw = (key: string | null, still = false) => {
    const lit = createLit();
    lit.set(key);
    return renderToStaticMarkup(createElement(Wires, { wires, lit, still }));
  };
  const order = (html: string) => [...html.matchAll(/data-wire="(\w)"/g)].map((one) => one[1]);

  it('lifts those of the tile that is meant, on top of the rest, and tells the others to dim', () => {
    const html = draw('b');
    expect(html.match(/data-lit="true"/g)).toHaveLength(3);
    expect(html).toMatch(/^<svg[^>]*data-lit="true"/);
    expect(order(html).slice(0, 1)).toEqual(['e']);
  });
  it('dims nothing for a tile without wires, without one, or while something is dragged', () => {
    for (const html of [draw('peer'), draw(null), draw('b', true)])
      expect(html).not.toContain('data-lit="true"');
  });
  it('has what runs above what rests', () => {
    expect(order(draw(null)).at(-1)).toBe('b');
  });
  it('is one still line each: nothing in it moves', () => {
    expect(draw(null).match(/<path/g)).toHaveLength(3);
  });
  it('means the orchestra by its frame and by the row of its workers at rest', () => {
    expect(litKey('frame:a')).toBe('a');
    expect(litKey('a:rest')).toBe('a');
    expect(litKey('a')).toBe('a');
    expect(litKey(undefined)).toBeNull();
  });
});
