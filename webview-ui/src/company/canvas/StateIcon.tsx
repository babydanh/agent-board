/** The sign of how a piece of work stands. Its shape says it too, not its colour alone. */

import type { ReactNode } from 'react';

import type { MarkState } from './tasks.js';

const SIGNS: Readonly<Record<MarkState, ReactNode>> = {
  done: <path d="m8.5 12.2 2.4 2.4 4.6-5" />,
  run: <path d="m10.5 9 4.5 3-4.5 3z" fill="currentColor" />,
  ask: <path d="M10 10a2 2 0 1 1 2.6 1.9c-.4.2-.6.5-.6 1M12 15.6v.1" />,
  failed: <path d="m9.5 9.5 5 5m0-5-5 5" />,
  stopped: <path d="M10 9.5v5m4-5v5" />,
  wait: null,
  rest: <path d="M9.5 12h5" />,
};

/** Without `label` the words beside it say the same. */
export function StateIcon({ state, label }: { state: MarkState; label?: string }) {
  return (
    <svg
      className="cv-state"
      data-state={state}
      viewBox="0 0 24 24"
      {...(label === undefined ? { 'aria-hidden': true } : { role: 'img', 'aria-label': label })}
    >
      <circle cx="12" cy="12" r="8" strokeDasharray={state === 'wait' ? '2 4' : undefined} />
      {SIGNS[state]}
    </svg>
  );
}
