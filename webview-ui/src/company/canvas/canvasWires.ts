/** What a wire of the workflow shows, and what the check node at its end says. Pure. */

import type { CanvasFace } from './canvasModel.js';

/** `ask`: it leads to who waits for the user; `off`: to who sleeps. */
export type WireState = 'run' | 'wait' | 'ask' | 'off' | 'on';

const ENDED = new Set(['done', 'stopped']);

/** By the card the wire runs into. */
export function wireInto(face: CanvasFace | undefined): WireState {
  if (face === undefined) return 'on';
  const state = face.job?.state;
  if (state === 'wait') return 'wait';
  if (state === 'ask' || (!state && face.mood === 'waiting')) return 'ask';
  if (!state && face.mood === 'sleep') return 'off';
  return (state ? state === 'run' : face.mood === 'work') ? 'run' : 'on';
}

export function gateLabel(lead: CanvasFace, children: readonly CanvasFace[]): string {
  const states = children.map((face) => face.job?.state ?? 'done');
  if (states.includes('failed')) return 'có con hỏng';
  if (!states.every((state) => ENDED.has(state))) return 'chờ các con';
  if (lead.mood === 'waiting') return 'chờ bạn';
  return lead.mood === 'work' ? 'đang kiểm' : 'các con đã xong';
}

/** Whose wires are meant by what the pointer or the keyboard is on: a frame and the row of those at
 * rest stand for their lead. */
export function litKey(key: string | undefined): string | null {
  return key?.replace(/^frame:/, '').replace(/:rest$/, '') ?? null;
}
