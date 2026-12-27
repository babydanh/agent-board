/** TileCmd: the shell of a conductor's folder, in its tile on the canvas. One types right in it. */

import { type KeyboardEvent, useEffect, useRef, useState } from 'react';

import { useClient } from '../../orchestra/hooks.js';
import { reportUnscaled } from './scaledPointer.js';

/** The way out by keyboard; every other key belongs to the shell. */
const LEAVE_KEY = 'F6';

export function TileCmd({ id, name }: { id: string; name: string }) {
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
      close = openScreen(screen, client, id, events, { focus: false });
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
