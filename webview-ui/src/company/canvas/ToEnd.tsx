import { type RefObject, useEffect, useState } from 'react';

import { Icon } from '../components/Icon.js';
import { AT_END, endOf } from './tileEnd.js';

interface Props {
  text: RefObject<HTMLDivElement | null>;
  /** Names the newest line. */
  latest?: string;
}

/**
 * The way back to the newest line, for one who scrolled up; it says when something new came.
 * Nothing but the press of it moves the text of one who reads further up.
 */
export function ToEnd({ text, latest }: Props) {
  const [end, setEnd] = useState(AT_END);
  useEffect(() => {
    const box = text.current!;
    const look = () => setEnd((before) => endOf(before, box.scrollTop, latest));
    look();
    box.addEventListener('scroll', look, { passive: true });
    return () => box.removeEventListener('scroll', look);
  }, [text, latest]);
  if (!end.up) return null;
  return (
    <button
      type="button"
      className="cv-tile-end"
      data-fresh={end.fresh}
      aria-label={end.fresh ? 'Có tin mới, xuống cuối' : 'Xuống cuối'}
      onClick={() => {
        text.current!.scrollTop = 0;
      }}
    >
      {end.fresh && 'Tin mới'}
      <Icon name="chevron-down" />
    </button>
  );
}
