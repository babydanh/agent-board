/**
 * "Cần bạn": every question and permission the conductors wait on, in one place. Each is answered
 * with the question's own id, so an answer given here or where it was asked counts once.
 */

import type { ReactNode } from 'react';

import { Ask } from '../../orchestra/Ask.js';
import { asSuggested, type Need, sameAsked } from './needs.js';

const answerHere = (item: Need) => (
  <Ask
    orchestraId={item.orchestraId}
    ask={item.ask}
    twins={item.also?.map((twin) => ({ orchestraId: twin.orchestraId, askId: twin.ask.id }))}
  />
);

export function NeedsList({
  items,
  answer = answerHere,
  onSuggested,
}: {
  items: readonly Need[];
  answer?: (item: Need) => ReactNode;
  onSuggested?: (answers: { orchestraId: string; askId: string; value: string }[]) => void;
}) {
  if (items.length === 0) return <p className="cv-needs-none">Không còn gì chờ bạn.</p>;
  const suggested = items.flatMap((item) => {
    const value = asSuggested(item.ask);
    const to = { orchestraId: item.orchestraId, askId: item.ask.id };
    return value === undefined ? [] : [{ ...to, value }];
  });
  return (
    <>
      <ul className="cv-needs">
        {sameAsked(items).map((item) => (
          <li key={`${item.orchestraId}:${item.ask.id}`}>
            <b>{[item.who, ...(item.also?.map((twin) => twin.who) ?? [])].join(', ')}</b>
            {answer(item)}
          </li>
        ))}
      </ul>
      {suggested.length > 0 && (
        <button type="button" className="b" onClick={() => onSuggested?.(suggested)}>
          Theo đề xuất hết ({suggested.length})
        </button>
      )}
    </>
  );
}
