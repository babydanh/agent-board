/** FactoryQuestions: every open question in its own words, with who asks and what waits for it. */

import { useState } from 'react';

import { sinceOf, whoOf } from './deskQueue.js';
import type { Question, Questions } from './factory.js';
import { plain } from './plain.js';

/** How many stand there before the rest is asked for. */
const FIRST = 4;
/** More titles than this say no more than their number. */
const TITLES = 3;

function heldWords(holds: readonly string[]): string {
  const more = holds.length - TITLES;
  return holds.slice(0, TITLES).join(', ') + (more > 0 ? ` và ${more} việc nữa` : '');
}

interface RowProps {
  question: Question;
  now: number;
  onAnswer?: (id: string) => void;
}

function Row({ question: { entry, holds }, now, onAnswer }: RowProps) {
  const who = whoOf(entry);
  const since = sinceOf(entry, now);
  // A plan is pressed and a page is looked at: neither takes an answer in words.
  const verb = entry.kind === 'plan' || entry.kind === 'page' ? 'Xem' : 'Trả lời';
  return (
    <li className="cv-fx-ask">
      <div>
        <p>{plain(entry.text)}</p>
        {entry.kind === 'permission' && entry.detail && <code>{entry.detail}</code>}
        <small>
          <b>{who}</b>
          {entry.project !== who && ` · ${entry.project}`}
          {since && ` · hỏi ${since}`}
          {entry.askedBack && ' · bạn đã hỏi lại, chờ họ trả lời'}
        </small>
        {holds.length > 0 && <small>Đang chờ câu này: {heldWords(holds)}</small>}
      </div>
      {onAnswer && (
        <button type="button" className="cv-fx-answer" onClick={() => onAnswer(entry.id)}>
          {verb}
          <span className="sr-only"> {who}</span>
        </button>
      )}
    </li>
  );
}

const quietWords = (quiet: readonly Question[]): string => {
  const later = quiet.filter(({ entry }) => entry.later).length;
  const back = quiet.length - later;
  return [later && `${later} câu để sau`, back && `${back} câu bạn đã hỏi lại`]
    .filter(Boolean)
    .join(' · ');
};

type Props = Omit<RowProps, 'question'> & { questions: Questions };

export function FactoryQuestions({ questions: { open, quiet }, ...rest }: Props) {
  const [all, setAll] = useState(false);
  if (open.length + quiet.length === 0) return null;
  const shown = all ? open : open.slice(0, FIRST);
  const rows = (list: readonly Question[]) => (
    <ul>
      {list.map((question) => (
        <Row key={question.entry.id} question={question} {...rest} />
      ))}
    </ul>
  );
  return (
    <section className="cv-fx-asks" data-open={open.length > 0} aria-label="Câu hỏi đang mở">
      {open.length > 0 && (
        <>
          <h2>{open.length} câu cần bạn</h2>
          {rows(shown)}
        </>
      )}
      {open.length > FIRST && (
        <button
          type="button"
          className="cv-fx-more"
          aria-expanded={all}
          onClick={() => setAll(!all)}
        >
          {all ? 'Thu gọn' : `Còn ${open.length - FIRST} câu`}
        </button>
      )}
      {quiet.length > 0 && (
        <details className="cv-fx-quiet">
          <summary>{quietWords(quiet)}</summary>
          {rows(quiet)}
        </details>
      )}
    </section>
  );
}
