import { describe, expect, it } from 'vitest';

import type { CanvasFace } from '../src/company/canvas/canvasModel.js';
import { gateLabel, wireInto } from '../src/company/canvas/canvasWires.js';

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
