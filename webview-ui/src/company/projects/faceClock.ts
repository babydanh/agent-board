/**
 * One clock moves the faces: a beat moves one of them for a moment and the rest stand still. An
 * animation for ever on every face cost most of a processor core with six agents at work (ORC5f).
 */

import { FACE_BEAT_MS, FACE_BLINK_MS, FACE_LOOK_MS } from '../constants.js';

/** What a face at each mood that moves does, turn by turn. */
const MOVES: Record<string, readonly string[]> = {
  work: ['left', 'blink', 'right', 'blink'],
  waiting: ['hop'],
};
const MOVERS = '.session-face[data-mood="work"], .session-face[data-mood="waiting"]';
const BRIEF = new Set(['blink', 'hop']);

let members = 0;
let beats = 0;
let timer: ReturnType<typeof setInterval> | undefined;

function beat(): void {
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  const faces = document.querySelectorAll<HTMLElement>(MOVERS);
  if (faces.length === 0) return;
  const face = faces[beats % faces.length]!;
  const moves = MOVES[face.dataset.mood ?? ''] ?? MOVES.work!;
  // Each time round the faces, the next of its moves.
  const move = moves[Math.floor(beats / faces.length) % moves.length]!;
  beats += 1;
  face.dataset.beat = move;
  setTimeout(() => delete face.dataset.beat, BRIEF.has(move) ? FACE_BLINK_MS : FACE_LOOK_MS);
}

/** The clock ticks only while a face can move and the window is seen. */
function sync(): void {
  const run = members > 0 && !document.hidden;
  if (run && timer === undefined) timer = setInterval(beat, FACE_BEAT_MS);
  if (run || timer === undefined) return;
  clearInterval(timer);
  timer = undefined;
}

/** A face that can move joins; the returned function takes it out again. */
export function joinFaceClock(): () => void {
  if (members === 0) document.addEventListener('visibilitychange', sync);
  members += 1;
  sync();
  return () => {
    members -= 1;
    if (members === 0) document.removeEventListener('visibilitychange', sync);
    sync();
  };
}
