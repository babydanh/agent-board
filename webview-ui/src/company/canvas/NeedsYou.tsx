/**
 * "Cần bạn": every question and permission the conductors wait on, in one place. Each is answered
 * with the question's own id, so an answer given here or where it was asked counts once.
 */

import { type ReactNode, useState } from 'react';

import { Ask } from '../../orchestra/Ask.js';
import { asSuggested, type Need, sameAsked } from './needs.js';

const answerHere = (item: Need) => (
  <Ask
    orchestraId={item.orchestraId}
    ask={item.ask}
    twins={item.also?.map((twin) => ({ orchestraId: twin.orchestraId, askId: twin.ask.id }))}
  />
);

export interface Suggested {
  orchestraId: string;
  askId: string;
  value: string;
  who: string;
  text: string;
  hint?: string;
}

/** Every answer that would be given, to be read before it is. */
export function SuggestedCheck({
  answers,
  onSend,
  onCancel,
}: {
  answers: readonly Suggested[];
  onSend: () => void;
  onCancel: () => void;
}) {
  return (
    <>
      <ul className="cv-needs">
        {answers.map((one) => (
          <li key={`${one.orchestraId}:${one.askId}`}>
            <b>{one.who}</b>
            <p>{one.text}</p>
            <p>
              {one.value}
              {one.hint && <small> {one.hint}</small>}
            </p>
          </li>
        ))}
      </ul>
      <div className="btns">
        <button type="button" className="b p" onClick={onSend}>
          Gửi các câu này
        </button>
        <button type="button" className="b" onClick={onCancel}>
          Thôi
        </button>
      </div>
    </>
  );
}

function suggestedOf(item: Need): Suggested[] {
  const value = asSuggested(item.ask);
  if (value === undefined) return [];
  const hint = item.ask.options.find((option) => option.value === value)?.hint;
  const { orchestraId, who, ask } = item;
  return [{ orchestraId, askId: ask.id, value, who, text: ask.text, ...(hint ? { hint } : {}) }];
}

export function NeedsList({
  items,
  answer = answerHere,
  onSuggested,
}: {
  items: readonly Need[];
  answer?: (item: Need) => ReactNode;
  onSuggested?: (answers: readonly Suggested[]) => void;
}) {
  // What was put up for reading is what gets sent, whatever arrives meanwhile.
  const [checking, setChecking] = useState<readonly Suggested[] | null>(null);
  if (items.length === 0) return <p className="cv-needs-none">Không còn gì chờ bạn.</p>;
  if (checking) {
    const send = () => {
      onSuggested?.(checking);
      setChecking(null);
    };
    return <SuggestedCheck answers={checking} onSend={send} onCancel={() => setChecking(null)} />;
  }
  const suggested = items.flatMap(suggestedOf);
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
      {onSuggested && suggested.length > 0 && (
        <button type="button" className="b" onClick={() => setChecking(suggested)}>
          Theo đề xuất hết ({suggested.length})
        </button>
      )}
    </>
  );
}
