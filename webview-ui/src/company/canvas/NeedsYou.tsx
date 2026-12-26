/**
 * "Cần bạn": every question and permission the conductors wait on, in one place. Each is answered
 * with the question's own id, so an answer given here or where it was asked counts once.
 */

import type { ReactNode } from 'react';

import { Ask } from '../../orchestra/Ask.js';
import type { Need } from './needs.js';

const answerHere = (item: Need) => <Ask orchestraId={item.orchestraId} ask={item.ask} />;

export function NeedsList({
  items,
  answer = answerHere,
}: {
  items: readonly Need[];
  answer?: (item: Need) => ReactNode;
}) {
  if (items.length === 0) return <p className="cv-needs-none">Không còn gì chờ bạn.</p>;
  return (
    <ul className="cv-needs">
      {items.map((item) => (
        <li key={`${item.orchestraId}:${item.ask.id}`}>
          <b>{item.who}</b>
          {answer(item)}
        </li>
      ))}
    </ul>
  );
}
