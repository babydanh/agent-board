import { readFileSync } from 'node:fs';

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { FACE_BEAT_MS } from '../src/company/constants.js';
import { joinFaceClock } from '../src/company/projects/faceClock.js';

const face = (mood: string) => ({ dataset: { mood } as Record<string, string | undefined> });
const beating = (faces: ReturnType<typeof face>[]) => faces.filter((one) => one.dataset.beat);

describe('one clock for all the faces', () => {
  const faces = [face('work'), face('work'), face('waiting')];
  const page = {
    hidden: false,
    reduced: false,
    heard: undefined as undefined | (() => void),
  };

  beforeEach(() => {
    vi.useFakeTimers();
    page.hidden = false;
    page.reduced = false;
    faces.forEach((one) => delete one.dataset.beat);
    vi.stubGlobal('document', {
      get hidden() {
        return page.hidden;
      },
      querySelectorAll: () => faces,
      addEventListener: (_: string, listener: () => void) => (page.heard = listener),
      removeEventListener: () => (page.heard = undefined),
    });
    vi.stubGlobal('matchMedia', () => ({ matches: page.reduced }));
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it('moves one face a beat, briefly, however many there are', () => {
    const leave = [joinFaceClock(), joinFaceClock(), joinFaceClock()];
    expect(vi.getTimerCount()).toBe(1);
    vi.advanceTimersByTime(FACE_BEAT_MS);
    expect(beating(faces)).toHaveLength(1);
    vi.advanceTimersByTime(FACE_BEAT_MS - 1);
    expect(beating(faces)).toHaveLength(0);
    leave.forEach((one) => one());
    expect(vi.getTimerCount()).toBe(0);
  });

  it('stands still while the window is hidden, and does not move with motion reduced', () => {
    const leave = joinFaceClock();
    page.hidden = true;
    page.heard?.();
    expect(vi.getTimerCount()).toBe(0);
    page.hidden = false;
    page.heard?.();
    page.reduced = true;
    vi.advanceTimersByTime(FACE_BEAT_MS);
    expect(beating(faces)).toHaveLength(0);
    leave();
  });

  it('has no animation that runs for ever in the faces or the wires', () => {
    for (const file of ['projects/SessionFace.css', 'canvas/canvas.css'])
      expect(readFileSync(`src/company/${file}`, 'utf8')).not.toContain('infinite');
    expect(readFileSync('src/company/projects/SessionFace.css', 'utf8')).not.toContain(
      'animation:',
    );
  });
});
