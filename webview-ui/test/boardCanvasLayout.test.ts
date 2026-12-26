import { describe, expect, it } from 'vitest';

import {
  type Box,
  inView,
  layoutCanvas,
  type LayoutGroup,
  type LayoutItem,
  PHONE_ZOOM,
} from '../src/company/canvas/canvasLayout.js';

const face = (key: string, children: LayoutItem[] = []): LayoutItem => ({
  key,
  size: 'face',
  children,
});
const child = (key: string, extra: Partial<LayoutItem> = {}): LayoutItem => ({
  key,
  size: 'live',
  children: [],
  ...extra,
});
const lead = (key: string, children: LayoutItem[]): LayoutItem => ({
  key,
  size: 'lead',
  children,
  gate: `${key}:gate`,
});
const group = (id: string, items: LayoutItem[], strip = false): LayoutGroup => ({
  id,
  items,
  strip,
});

/** Two projects: a conductor with children on two machines, and sessions with subagents. */
const scene = (): LayoutGroup[] => [
  group('a', [
    lead('lead', [
      child('a1', { band: 'Máy nhà' }),
      child('a2', { band: 'Máy nhà', size: 'child' }),
      child('b1', { band: 'danh' }),
      child('b2', { band: 'danh', size: 'ask' }),
      child('b3', { band: 'danh', size: 'child', after: 'b1' }),
    ]),
  ]),
  group('b', [face('s', [{ key: 'sub', size: 'sub', children: [] }]), face('t')], true),
  group('c', []),
];

const apart = (a: Box, b: Box) =>
  a.x + a.width <= b.x || b.x + b.width <= a.x || a.y + a.height <= b.y || b.y + b.height <= a.y;
const inside = (a: Box, b: Box) =>
  a.x >= b.x && a.y >= b.y && a.x + a.width <= b.x + b.width && a.y + a.height <= b.y + b.height;
const middle = (box: Box) => box.y + box.height / 2;

describe('layoutCanvas, a workflow from left to right', () => {
  const layout = layoutCanvas(scene());
  const at = (key: string) => layout.items.get(key)!;

  it('stands the project, then its conductor, then the children', () => {
    const project = layout.projects.get('a')!;
    expect(at('lead').x).toBeGreaterThan(project.x + project.width);
    for (const key of ['a1', 'a2', 'b1', 'b2'])
      expect(at(key).x).toBeGreaterThan(at('lead').x + at('lead').width);
    expect(middle(project)).toBe(middle(at('lead')));
    expect(at('sub').x).toBeGreaterThan(at('s').x + at('s').width);
  });

  it('puts a waiting child right of the one it waits for', () => {
    expect(at('b3').x).toBeGreaterThan(at('b1').x + at('b1').width);
    expect(middle(at('b3'))).toBe(middle(at('b1')));
  });

  it('ends a conductor with the check node, fed by every child nothing waits for', () => {
    const gate = at('lead:gate');
    for (const key of ['a1', 'a2', 'b1', 'b2', 'b3'])
      expect(gate.x).toBeGreaterThan(at(key).x + at(key).width);
    const into = layout.edges.filter((edge) => edge.to === 'lead:gate').map((edge) => edge.from);
    expect(into.sort()).toEqual(['a1', 'a2', 'b2', 'b3']);
  });

  it('wires the project to its roots, the conductor to its children, and a wait to its cause', () => {
    const ends = layout.edges
      .filter((edge) => edge.to !== 'lead:gate')
      .map((edge) => `${edge.from}>${edge.to}`);
    expect(ends.sort()).toEqual(
      [
        'project:a>lead',
        'lead>a1',
        'lead>a2',
        'lead>b1',
        'lead>b2',
        'b1>b3',
        'project:b>s',
        'project:b>t',
        's>sub',
      ].sort(),
    );
  });

  it('draws each wire as a curve from a right side to a left side', () => {
    const edge = layout.edges.find((one) => one.to === 'a1')!;
    const numbers = edge.path.match(/-?[\d.]+/g)!.map(Number);
    expect(edge.path).toMatch(/^M.*C/);
    expect(numbers.slice(0, 2)).toEqual([at('lead').x + at('lead').width, middle(at('lead'))]);
    expect(numbers.slice(-2)).toEqual([at('a1').x, middle(at('a1'))]);
  });

  it('frames each machine around its own cards', () => {
    expect(layout.bands.map((band) => band.name)).toEqual(['Máy nhà', 'danh']);
    const [home, danh] = layout.bands.map((band) => band.box);
    for (const key of ['a1', 'a2']) expect(inside(at(key), home!)).toBe(true);
    for (const key of ['b1', 'b2', 'b3']) expect(inside(at(key), danh!)).toBe(true);
    expect(apart(home!, danh!)).toBe(true);
  });

  it('overlaps no two cards, holds them in their frame, and stands projects under each other', () => {
    const cards = [...layout.items.values(), ...layout.projects.values()];
    cards.forEach((a, i) => cards.slice(i + 1).forEach((b) => expect(apart(a, b)).toBe(true)));
    const world = { x: 0, y: 0, width: layout.width, height: layout.height };
    for (const [key, box] of layout.items)
      expect(inside(box, layout.groups.get(layout.groupOf.get(key)!)!)).toBe(true);
    const frames = ['a', 'b', 'c'].map((id) => layout.groups.get(id)!);
    for (const frame of frames) expect(inside(frame, world)).toBe(true);
    for (const [i, frame] of frames.entries()) {
      expect(frame.x).toBe(0);
      if (i > 0) expect(frame.y).toBeGreaterThan(frames[i - 1]!.y + frames[i - 1]!.height);
    }
  });

  it('follows no loop of waiting children', () => {
    const loop = [lead('l', [child('x', { after: 'y' }), child('y', { after: 'x' })])];
    const { items } = layoutCanvas([group('g', loop)]);
    expect(items.has('x') && items.has('y')).toBe(true);
  });

  it('gives an empty board no size to divide by', () => {
    const { width, height } = layoutCanvas([]);
    expect(Math.min(width, height)).toBeGreaterThan(0);
  });
});

describe('what a big canvas draws', () => {
  const size = { width: 1000, height: 800 };
  const card = (x: number, y: number) => ({ x, y, width: 200, height: 60 });

  it('is what the window shows and half a window around it', () => {
    const camera = { x: 0, y: 0, k: 1, size };
    expect(inView(card(100, 100), camera)).toBe(true);
    expect(inView(card(100, 1100), camera)).toBe(true);
    expect(inView(card(100, 1300), camera)).toBe(false);
    expect(inView(card(-900, 100), camera)).toBe(false);
  });

  it('follows the camera', () => {
    expect(inView(card(100, 1300), { x: 0, y: -700, k: 1, size })).toBe(true);
    expect(inView(card(100, 1300), { x: 0, y: 0, k: 0.5, size })).toBe(true);
  });
});

describe('layoutCanvas, projects under a head', () => {
  it('keeps the machines of one project clear of the next one', () => {
    const project = (id: string) =>
      lead(id, [
        child(`${id}1`, { band: 'Máy nhà' }),
        child(`${id}2`, { band: 'danh' }),
        child(`${id}3`, { band: 'danh' }),
      ]);
    const layout = layoutCanvas([group('a', [lead('head', [project('p'), project('q')])])]);
    const bands = layout.bands.map((band) => band.box);
    expect(bands).toHaveLength(4);
    bands.forEach((a, i) => bands.slice(i + 1).forEach((b) => expect(apart(a, b)).toBe(true)));
  });
});

describe('layoutCanvas, a phone: the tree from top to bottom', () => {
  const layout = layoutCanvas(scene(), true);
  const at = (key: string) => layout.items.get(key)!;

  it('puts what a card started under it, a step to the right', () => {
    const project = layout.projects.get('a')!;
    expect(at('lead').y).toBeGreaterThanOrEqual(project.y + project.height);
    expect(at('lead').x).toBeGreaterThan(project.x);
    for (const key of ['a1', 'a2', 'b1', 'b2']) {
      expect(at(key).y).toBeGreaterThan(at('lead').y);
      expect(at(key).x).toBeGreaterThan(at('lead').x);
    }
    // What waits for another stands under that one.
    expect(at('b3').x).toBeGreaterThan(at('b1').x);
  });

  it('is read at a size a phone can read, not shrunk to fit', () => {
    // Cards shrunk below this have text under 11px.
    expect(PHONE_ZOOM).toBeGreaterThanOrEqual(0.8);
  });

  it('is narrow enough for a phone to show whole, with no card over another or out', () => {
    // 321px of canvas at the closest zoom a phone keeps its cards at.
    expect(layout.width).toBeLessThanOrEqual(321 / 0.8);
    const boxes = [...layout.items.values()];
    for (const [i, a] of boxes.entries()) {
      for (const b of boxes.slice(i + 1)) expect(apart(a, b)).toBe(true);
    }
    for (const [key, box] of layout.items) {
      expect(inside(box, layout.groups.get(layout.groupOf.get(key)!)!)).toBe(true);
    }
  });

  it('runs its wires down the gap beside the cards, never over one', () => {
    for (const edge of layout.edges) {
      const [, x] = /^M([\d.]+) [\d.]+V/.exec(edge.path)!;
      const to = layout.items.get(edge.to)!;
      // Left of the card it ends at, and of every card between.
      expect(Number(x)).toBeLessThan(to.x);
    }
  });
});
