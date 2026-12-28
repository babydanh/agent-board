/** DeskItem: one thing that waits, large, with everything needed to decide. */

import { type FormEvent, type ReactNode, useId, useLayoutEffect, useRef } from 'react';
import { flushSync } from 'react-dom';

import { DeskFrame } from './DeskFrame.js';
import {
  type Desk,
  type DeskEntry,
  type Draft,
  isTypedIn,
  metaOf,
  takesWords,
  valuesOf,
  whoOf,
} from './deskQueue.js';

/** The choices that have a key of their own. */
const KEYS = 9;

/**
 * When a part goes with the keyboard in it, the desk takes it, so the next key still counts.
 * `typedAt`: typed in, the rest of the words were meant for what is gone, and that desk holds.
 */
function useKeysBack<T extends HTMLElement>(typedAt?: Desk) {
  const ref = useRef<T>(null);
  useLayoutEffect(() => {
    const node = ref.current;
    return () => {
      const active = document.activeElement;
      if (!active || !node?.contains(active)) return;
      const typed = isTypedIn(active);
      const desk = node.closest<HTMLElement>('.cv-desk');
      // Only once it is really gone: StrictMode runs this with the part still there.
      queueMicrotask(() => {
        if (node.isConnected) return;
        desk?.focus({ preventScroll: true });
        if (typed) typedAt?.hold();
      });
    };
  }, [typedAt]);
  return ref;
}

interface Props {
  desk: Desk;
  entry: DeskEntry;
  draft: Draft;
  now: number;
  /** A plan's parts, with the buttons that answer it. */
  plan?: ReactNode;
}

interface AskingBack {
  busy: boolean;
  text: string;
}

function Choices({ desk, entry, draft }: Pick<Props, 'desk' | 'entry' | 'draft'>) {
  const name = useId();
  const type = entry.multi ? 'checkbox' : 'radio';
  const words = takesWords(entry);
  return (
    <fieldset>
      <legend className="sr-only">{entry.text}</legend>
      {entry.options.map(({ value, label, hint }, at) => (
        <label key={value} className="cv-desk-pick">
          <input
            type={type}
            name={name}
            checked={draft.chosen.includes(value) && (entry.multi || !draft.other)}
            onChange={() => desk.choose(value)}
          />
          <span>
            {label}
            {hint && <small>{hint}</small>}
          </span>
          {at < KEYS && <kbd aria-hidden="true">{at + 1}</kbd>}
        </label>
      ))}
      {words && (
        <div className="cv-desk-pick">
          {entry.options.length > 0 && (
            <input
              type={type}
              name={name}
              aria-label="Khác"
              checked={draft.other}
              onChange={() => desk.edit({ other: !entry.multi || !draft.other })}
            />
          )}
          <input
            type="text"
            name="own"
            aria-label="Trả lời khác"
            placeholder={entry.options.length > 0 ? 'Khác…' : 'Trả lời…'}
            autoComplete="off"
            readOnly={draft.busy}
            value={draft.own}
            // Words count as soon as there are some.
            onChange={({ target: { value } }) => desk.edit({ own: value, other: value !== '' })}
          />
        </div>
      )}
    </fieldset>
  );
}

/** The field to ask the asker something about it first. */
function Back({ desk, entry, busy, text }: Pick<Props, 'desk' | 'entry'> & AskingBack) {
  const label = `Hỏi lại ${whoOf(entry)}`;
  const submit = (event: FormEvent) => {
    event.preventDefault();
    void desk.askBack();
  };
  return (
    <form ref={useKeysBack<HTMLFormElement>()} className="cv-desk-back" onSubmit={submit}>
      <input
        type="text"
        name="back"
        aria-label={label}
        placeholder={`${label}…`}
        autoComplete="off"
        readOnly={busy}
        value={text}
        onChange={(event) => desk.edit({ back: event.target.value })}
      />
      <button type="submit" className="cv-desk-b">
        Gửi câu hỏi
      </button>
    </form>
  );
}

export function DeskItem({ desk, entry, draft, now, plan }: Props) {
  const root = useKeysBack<HTMLElement>(desk);
  const { busy, back, error } = draft;
  const submit = (event: FormEvent) => {
    event.preventDefault();
    void desk.send();
  };
  // Only the press takes the keyboard there, not the field coming back with its item.
  const toggleBack = () => {
    flushSync(() => desk.edit({ back: back === undefined ? '' : undefined }));
    root.current?.querySelector<HTMLElement>('.cv-desk-back input')?.focus();
  };
  const Body = entry.kind === 'permission' ? 'pre' : 'p';
  const more = !entry.push && (
    <>
      <button
        type="button"
        className="cv-desk-b"
        aria-expanded={back !== undefined}
        onClick={toggleBack}
      >
        Hỏi lại
      </button>
      <button
        type="button"
        className="cv-desk-b"
        disabled={busy}
        onClick={() => void desk.putOff(!entry.later)}
      >
        {entry.later ? 'Thôi để sau' : 'Để sau'}
      </button>
    </>
  );
  return (
    <article ref={root} className="cv-desk-item" aria-busy={busy}>
      <header>
        <b>{[...new Set([entry.project, whoOf(entry)])].join(' › ')}</b>
        <small>{metaOf(entry, now)}</small>
      </header>
      <h2>{entry.text}</h2>
      {entry.detail && <Body className="cv-desk-detail">{entry.detail}</Body>}
      {entry.askedBack && (
        <p className="cv-desk-asked" role="status">
          Đang trả lời bạn: {entry.askedBack.text}
        </p>
      )}
      {entry.page && <DeskFrame page={entry.page} />}
      {entry.kind === 'plan' ? (
        <>
          {plan}
          <div className="cv-desk-actions">{more}</div>
        </>
      ) : (
        <form onSubmit={submit}>
          <Choices desk={desk} entry={entry} draft={draft} />
          <div className="cv-desk-actions">
            <button
              type="submit"
              className="cv-desk-b"
              data-first="true"
              // Not `disabled` while it is on its way: that would take the keyboard from it.
              disabled={!busy && valuesOf(entry, draft).length === 0}
              title="Enter"
            >
              {busy ? 'Đang gửi…' : 'Gửi'}
            </button>
            {more}
          </div>
        </form>
      )}
      {back !== undefined && <Back desk={desk} entry={entry} busy={busy} text={back} />}
      {error && (
        <p className="cv-error" role="alert">
          {error}
        </p>
      )}
    </article>
  );
}
