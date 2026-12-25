import { describe, expect, it } from 'vitest';

import type { Orchestra } from '../../core/src/orchestra.js';
import { shownProject } from '../src/company/canvas/canvasModel.js';
import { sameCanvasState, sameValue } from '../src/company/canvas/canvasSame.js';
import { conductorCards } from '../src/company/canvas/conductorCards.js';
import { emptyCompanyState } from '../src/company/companyState.js';
import { camera, START } from '../src/orchestra/camera.js';

const stage = { width: 1388, height: 740 };
const at = { ...START, size: stage };
const big = { width: 2600, height: 1900 };

describe('the first look at a crowded canvas', () => {
  it('keeps text at reading size and starts at the top left, to pan from there', () => {
    const seen = camera(at, { type: 'fit', box: big, reserved: 116, list: false, floor: 1 });
    expect([seen.k, seen.far]).toEqual([1, false]);
    expect(seen.x).toBeGreaterThan(0);
    expect(seen.y).toBeGreaterThan(0);
  });

  it('still shrinks to fit where no floor is asked for', () => {
    expect(camera(at, { type: 'fit', box: big, reserved: 116, list: false }).far).toBe(true);
  });

  it('centres what is narrower than the window even when it is too tall', () => {
    const box = { width: 600, height: 3000 };
    const seen = camera(at, { type: 'fit', box, reserved: 116, list: false, floor: 1 });
    expect(seen.x).toBe((stage.width - box.width) / 2);
  });
});

describe('the first look with the plan open', () => {
  const open = { type: 'fit' as const, box: { width: 900, height: 600 }, reserved: 116 };

  it('shows the whole picture from its top when no room is left beside the plan', () => {
    const seen = camera(at, { ...open, list: false, floor: 1, beside: stage.width - 300 });
    expect(seen.k).toBeLessThan(1);
    expect(open.box.width * seen.k).toBeLessThanOrEqual(stage.width);
    expect([seen.y, seen.far]).toEqual([24, false]);
  });

  it('keeps the reading size where the plan leaves room beside it', () => {
    expect(camera(at, { ...open, list: false, floor: 1, beside: 100 }).k).toBe(1);
  });
});

describe('shownProject', () => {
  const nodes = [{ id: 'shop', kind: 'project' as const, name: 'shop' }];
  it('drops a choice whose project is gone, so the canvas is never stuck empty', () => {
    expect(shownProject('shop', nodes)).toBe('shop');
    expect(shownProject('deleted', nodes)).toBeNull();
    expect(shownProject(null, nodes)).toBeNull();
  });
});

describe('what makes the canvas draw again', () => {
  it('is not a keystroke in the message box', () => {
    const state = emptyCompanyState();
    expect(sameCanvasState(state, { ...state, prompt: { ...state.prompt } })).toBe(true);
    expect(sameCanvasState(state, { ...state, sessions: { ...state.sessions } })).toBe(false);
  });

  it('is a changed value, not a new object with the same one', () => {
    const face = { id: 'a', subject: { kind: 'node', node: { id: 'n' } }, live: 'x' };
    expect(sameValue(face, { ...face, subject: { kind: 'node', node: { id: 'n' } } })).toBe(true);
    expect(sameValue(face, { ...face, live: 'y' })).toBe(false);
    expect(sameValue([1, 2], [1])).toBe(false);
    expect(sameValue({ a: undefined }, { b: undefined })).toBe(false);
  });
});
describe('conductorCards', () => {
  const conductor: Orchestra = {
    id: 'c1',
    name: 'Lan',
    folder: 'V:/work/shop',
    look: 1,
    state: 'asking',
    jobs: (['wait', 'run', 'ask', 'done', 'failed', 'stopped'] as const).map((state) => ({
      id: state,
      title: state,
      after: [],
      state,
      tail: [],
    })),
    chat: [],
  };

  it("puts every conductor's job in one of the Board's own columns", () => {
    expect(conductorCards([conductor]).map(({ lane, job }) => [job?.id, lane])).toEqual([
      ['wait', 'ready'],
      ['run', 'running'],
      ['ask', 'needs_input'],
      ['done', 'done'],
      ['failed', 'failed'],
      ['stopped', 'failed'],
    ]);
  });

  it('shows a question the conductor itself asks, even with no job at all', () => {
    const ask = {
      id: 'q',
      kind: 'question' as const,
      text: 'Chọn màu?',
      options: [],
      multi: false,
    };
    const cards = conductorCards([{ ...conductor, jobs: [], ask }]);
    expect(cards.map(({ lane, ask: shown }) => [lane, shown?.id])).toEqual([['needs_input', 'q']]);
  });
});
