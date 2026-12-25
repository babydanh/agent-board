import { describe, expect, it } from 'vitest';

import { type Camera, camera, groundStep, START } from '../../src/orchestra/camera.js';

const size = { width: 1376, height: 824 };
const small = { type: 'fit', box: { width: 888, height: 300 }, reserved: 82, list: false } as const;
const huge = { ...small, box: { width: 3000, height: 900 } };
const sized = camera(START, { type: 'resize', size });

describe('the ground', () => {
  it('never draws its dots closer than they can be told apart', () => {
    expect(groundStep(1)).toBe(26);
    expect(groundStep(0.3)).toBeCloseTo(31.2);
    expect(groundStep(0)).toBe(0);
  });
});

describe('camera', () => {
  it('centres what fits and does not glide on the first fit', () => {
    const c = camera(sized, small);
    expect(c).toMatchObject({ k: 1.1, far: false, ease: false });
    expect(c.x * 2 + 888 * 1.1).toBeCloseTo(size.width);
    expect(camera(c, { ...small, box: { width: 900, height: 300 } }).ease).toBe(true);
  });

  it('switches to big titles once when the picture is large, and stays there', () => {
    let c = camera(sized, huge);
    expect(c.far).toBe(true);
    // The far layout is smaller; even if it fits at 1:1 the titles must not flip back and forth.
    for (let i = 0; i < 4; i++) c = camera(c, small);
    expect(c.far).toBe(true);
    expect(c.k).toBeLessThanOrEqual(0.9);
    expect(camera(c, { type: 'refit' }).far).toBe(false);
  });

  it('with a floor of its own, shrinks the whole picture and keeps every word', () => {
    const c = camera(sized, { ...huge, floor: 0.3 });
    expect(c.far).toBe(false);
    expect(c.k).toBeLessThan(0.6);
    expect(c.k).toBeGreaterThanOrEqual(0.3);
  });

  it('shrinks down to that floor for a picture just too wide, so none of it is cut off', () => {
    const size = { width: 488, height: 848 };
    const at = camera(START, { type: 'resize', size });
    const box = { width: 1454, height: 700 };
    const c = camera(at, { type: 'fit', box, reserved: 116, list: false, floor: 0.3 });
    expect(c.k).toBe(0.3);
    expect(c.x + box.width * c.k).toBeLessThanOrEqual(size.width);
  });

  it('keeps the whole picture left of a panel that lies over its right side', () => {
    const at = camera(START, { type: 'resize', size: { width: 1100, height: 800 } });
    const box = { width: 900, height: 400 };
    const c = camera(at, { type: 'fit', box, reserved: 0, list: false, floor: 0.3, beside: 376 });
    expect(c.x + box.width * c.k).toBeLessThanOrEqual(1100 - 376);
  });

  it('takes the whole width where such a panel would leave no room to read', () => {
    const at = camera(START, { type: 'resize', size: { width: 500, height: 800 } });
    const box = { width: 400, height: 300 };
    const whole = camera(at, { type: 'fit', box, reserved: 0, list: false, floor: 0.3 });
    const c = camera(at, { type: 'fit', box, reserved: 0, list: false, floor: 0.3, beside: 376 });
    expect(c.k).toBe(whole.k);
  });

  it('does not grow the picture when asked to shrink one fitted under the usual least', () => {
    const at = camera(START, { type: 'resize', size: { width: 488, height: 848 } });
    const box = { width: 1454, height: 700 };
    const fitted = camera(at, { type: 'fit', box, reserved: 0, list: false, floor: 0.3 });
    expect(camera(fitted, { type: 'zoom', factor: 0.8, ease: false }).k).toBe(0.3);
  });

  it('stands the first project in the middle of a phone, with more below it', () => {
    const phone = camera(START, { type: 'resize', size: { width: 330, height: 652 } });
    const box = { width: 1400, height: 1100 };
    const at = camera(phone, {
      type: 'fit',
      box,
      reserved: 82,
      list: false,
      floor: 0.36,
      tall: 2000,
    });
    // Above the message box, as if nothing stood below.
    expect(at.y).toBeCloseTo((652 - 82 - 1100 * 0.36) / 2);
  });

  it('leaves the picture alone after the user moved it, until asked to fit', () => {
    const moved = camera(camera(sized, small), { type: 'pan', dx: 50, dy: -20 });
    expect(camera(moved, huge)).toBe(moved);
    const again: Camera = camera(camera(moved, { type: 'refit' }), small);
    expect(again.held).toBe(false);
    expect(again.x).toBeCloseTo(camera(sized, small).x);
  });

  it('zooms around the pointer, within limits', () => {
    const c = camera(sized, small);
    const at = { x: 300, y: 200 };
    const under = (s: Camera) => [(at.x - s.x) / s.k, (at.y - s.y) / s.k];
    const next = camera(c, { type: 'zoom', factor: 1.25, at, ease: true });
    expect(next.k).toBeCloseTo(1.375);
    expect(under(next)[0]).toBeCloseTo(under(c)[0]);
    expect(under(next)[1]).toBeCloseTo(under(c)[1]);
    let out = c;
    for (let i = 0; i < 30; i++) out = camera(out, { type: 'zoom', factor: 0.8, ease: true });
    expect(out.k).toBe(0.35);
    expect(out.far).toBe(true);
  });

  it('shows a list at reading size on a phone', () => {
    const phone = camera(START, { type: 'resize', size: { width: 375, height: 600 } });
    const c = camera(phone, { ...small, box: { width: 264, height: 3000 }, list: true });
    expect(c).toMatchObject({ k: 1, y: 56, far: false });
  });
});

describe('a first picture with more below than the window holds', () => {
  const at = camera(START, { type: 'resize', size: { width: 1600, height: 900 } });
  const box = { width: 600, height: 300 };

  it('starts at its top', () => {
    const seen = camera(at, { type: 'fit', box, reserved: 0, list: false, floor: 0.3, tall: 2000 });
    expect(seen.y).toBe(24);
  });

  it('stays in the middle when all of it is in sight', () => {
    const seen = camera(at, { type: 'fit', box, reserved: 0, list: false, floor: 0.3, tall: 300 });
    expect(seen.y).toBeGreaterThan(24);
  });
});
