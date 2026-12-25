/** What a wire of the workflow shows, and what the check node at its end says. Pure. */

import type { CanvasFace } from './canvasModel.js';

export type WireState = 'run' | 'wait' | 'on';

const ENDED = new Set(['done', 'stopped']);

/** By the card the wire runs into. */
export function wireInto(face: CanvasFace | undefined): WireState {
  if (face === undefined) return 'on';
  const state = face.job?.state;
  if (state === 'wait') return 'wait';
  return (state ? state === 'run' || state === 'ask' : face.mood === 'work') ? 'run' : 'on';
}

export function gateLabel(lead: CanvasFace, children: readonly CanvasFace[]): string {
  const states = children.map((face) => face.job?.state ?? 'done');
  if (states.includes('failed')) return 'có con hỏng';
  if (!states.every((state) => ENDED.has(state))) return 'chờ các con';
  if (lead.mood === 'waiting') return 'chờ bạn';
  return lead.mood === 'work' ? 'đang kiểm' : 'các con đã xong';
}
