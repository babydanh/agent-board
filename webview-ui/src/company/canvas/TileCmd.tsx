/**
 * TileCmd: the Claude Code of a conductor or a worker itself, in its tile on the canvas. One types right in it.
 */

import { type KeyboardEvent, useEffect, useRef, useState } from 'react';

import { useClient } from '../../orchestra/hooks.js';
import { reportUnscaled } from './scaledPointer.js';

/** The way out by keyboard; every other key belongs to the shell. */
const LEAVE_KEY = 'F6';

interface Props {
  id: string;
  name: string;
}

export function TileCmd({ id, name }: Props) {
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
      // It took the place of the box that was typed in, or its button was just pressed; elsewhere
      // the caret stays where it is.
      const at = document.activeElement;
      const opener = screen.closest('.cv-tile')?.querySelector('.cv-tile-opens');
      const focus = at === document.body || (at !== null && at === opener);
      close = openScreen(screen, client, id, events, { focus, own: true });
    });
    const release = reportUnscaled(screen);
    return () => {
      gone = true;
      release();
      close?.();
    };
  }, [client, id, round]);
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
