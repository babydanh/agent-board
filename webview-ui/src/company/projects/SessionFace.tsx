import './SessionFace.css';

import { type CSSProperties, useEffect, useRef, useState } from 'react';

import { joinFaceClock } from './faceClock.js';
import {
  finishedTurn,
  SESSION_FACE_CHEER_MS,
  type SessionFaceMood,
  type SessionFaceShape,
  shownFaceMood,
} from './projectTreeView.js';

/** The body's outline in a 48x48 box, by role; a cloud for an agent on a cloud machine. */
const BODY: Record<SessionFaceShape | 'cloud', string> = {
  round: 'M24 3a21 21 0 1 1 0 42a21 21 0 1 1 0-42z',
  square:
    'M15 4h18a11 11 0 0 1 11 11v18a11 11 0 0 1-11 11H15A11 11 0 0 1 4 33V15A11 11 0 0 1 15 4z',
  arch: 'M5 24a19 19 0 0 1 38 0v13a7 7 0 0 1-7 7H12a7 7 0 0 1-7-7z',
  drop: 'M24 3a21 21 0 1 1-21 21V11a8 8 0 0 1 8-8z',
  hex: 'M20 4.3a8 8 0 0 1 8 0l11 6.4a8 8 0 0 1 4 6.9v12.8a8 8 0 0 1-4 6.9l-11 6.4a8 8 0 0 1-8 0L9 37.3a8 8 0 0 1-4-6.9V17.6a8 8 0 0 1 4-6.9z',
  flower:
    'M15 3a12 12 0 0 1 9 4a12 12 0 0 1 17 17a12 12 0 0 1-17 17a12 12 0 0 1-17-17A12 12 0 0 1 15 3z',
  cloud: 'M13 42a11 11 0 0 1-2-21.8A13 13 0 0 1 36 17a12.5 12.5 0 0 1-1 25z',
};

/** Two pill eyes, `width` by `height`, centred at height `y`. */
function pills(width: number, height: number, y: number) {
  return [17.5, 31.5].map((x) => (
    <rect
      key={x}
      x={x - width / 2}
      y={y - height / 2}
      width={width}
      height={height}
      rx={Math.min(width, height) / 2}
    />
  ));
}

/** The eyes say the state: lines asleep, wide when it needs you, slanted stuck, smiling done. */
function eyesOf(mood: SessionFaceMood) {
  if (mood === 'sleep') return pills(8, 2.6, 25);
  if (mood === 'waiting') return pills(7.4, 16, 22);
  if (mood === 'error') return <path className="session-face__stroke" d="M15 26l5-4M34 26l-5-4" />;
  if (mood === 'idle') return pills(5.4, 7, 23);
  if (mood === 'done')
    return <path className="session-face__stroke" d="M13.5 24.5q4-7 8 0M27.5 24.5q4-7 8 0" />;
  return pills(5.4, 13.5, 22);
}

/**
 * A session's face: one flat shape in its project's colour with two eyes in the card's colour. No
 * mouth, shine or badge. The eyes say the state and move a few beats when it changes (transform and
 * opacity only). When a session finishes a turn, it smiles for a moment before settling.
 */
export function SessionFace({
  mood,
  hue,
  size = 'md',
  variant,
  shape = 'round',
}: {
  mood: SessionFaceMood;
  hue: number;
  size?: 'sm' | 'md' | 'lg';
  variant?: 'cloud' | 'head';
  shape?: SessionFaceShape;
}) {
  const previous = useRef(mood);
  const [cheering, setCheering] = useState(false);

  // Every mood change decides the cheer afresh: a finished turn starts it, anything else ends it.
  // Deferred a tick, so the state change follows the mood change rather than sitting in its render.
  useEffect(() => {
    const was = previous.current;
    previous.current = mood;
    const cheer = finishedTurn(was, mood);
    const decide = window.setTimeout(() => setCheering(cheer), 0);
    return () => window.clearTimeout(decide);
  }, [mood]);

  // The cheer ends on its own clock, which no mood change can cancel and leave it standing.
  useEffect(() => {
    if (!cheering) return undefined;
    const stop = window.setTimeout(() => setCheering(false), SESSION_FACE_CHEER_MS);
    return () => window.clearTimeout(stop);
  }, [cheering]);

  const style = { '--face-hue': hue } as CSSProperties;
  const shown = shownFaceMood(mood, cheering);
  const moves = shown === 'work' || shown === 'waiting';
  useEffect(() => (moves ? joinFaceClock() : undefined), [moves]);
  return (
    <span
      aria-hidden="true"
      className={`session-face${size === 'md' ? '' : ` session-face--${size}`}${variant === undefined ? '' : ` session-face--${variant}`}`}
      data-mood={shown}
      style={style}
    >
      <svg viewBox="0 0 48 48">
        <path className="session-face__body" d={BODY[variant === 'cloud' ? 'cloud' : shape]} />
        <g className="session-face__eyes">{eyesOf(shown)}</g>
      </svg>
    </span>
  );
}
