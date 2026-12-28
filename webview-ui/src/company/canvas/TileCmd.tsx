/**
 * TileCmd: the shell of a conductor's folder, or where a job works, in its tile on the canvas. One
 * types right in it. With `own` it is the conductor's Claude Code itself.
 */

import { type KeyboardEvent, useEffect, useRef, useState } from 'react';

import { useClient } from '../../orchestra/hooks.js';
import { reportUnscaled } from './scaledPointer.js';

/** The way out by keyboard; every other key belongs to the shell. */
const LEAVE_KEY = 'F6';

interface Props {
  id: string;
  jobId?: string;
  name: string;
  own?: boolean;
}

export function TileCmd({ id, jobId, name, own = false }: Props) {
  const client = useClient();
  const box = useRef<HTMLDivElement>(null);
  const [over, setOver] = useState('');
  const [round, setRound] = useState(0);
  useEffect(() => {
    const screen = box.current!;
    let close: (() => void) | undefined;
    let gone = false;
    void import('../../orchestra/terminal/screen.js').then(({ openScreen }) => {
      if (gone) return;
      const events = { onFound: () => {}, onOver: setOver };
      // It took the place of the box that was typed in; elsewhere the caret stays where it is.
      const focus = own && document.activeElement === document.body;
      close = openScreen(screen, client, id, events, { focus, jobId, own });
    });
    const release = reportUnscaled(screen);
    return () => {
      gone = true;
      release();
      close?.();
    };
  }, [client, id, jobId, own, round]);
  const keys = (event: KeyboardEvent) => {
    event.stopPropagation();
    if (event.key !== LEAVE_KEY) return;
    event.preventDefault();
    (event.target as Element).closest<HTMLElement>('.canvas')?.focus();
  };
  return (
    <div className="cv-tile-cmd" role="group" aria-label={`cmd của ${name}`} onKeyDown={keys}>
      <div ref={box} />
      {over && (
        <p role="alert">
          {over}
          <button
            type="button"
            onClick={() => {
              setOver('');
              setRound(round + 1);
            }}
          >
            Mở lại
          </button>
        </p>
      )}
    </div>
  );
}
