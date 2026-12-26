import { type FormEvent, useRef, useState } from 'react';

import type { OrchestraAsk } from '../../../core/src/orchestra.js';
import { answerKey } from './client.js';
import { useClient, useOrchestra } from './hooks.js';

interface Props {
  orchestraId: string;
  ask: OrchestraAsk;
  /** Where else the same question waits: the answer goes there too. */
  twins?: readonly { orchestraId: string; askId: string }[];
}

/** The pressed button is about to go: give the keyboard to a message box in sight, or to the job. */
function handOver(form: HTMLFormElement) {
  const stage = form.closest('.stage');
  const targets = [
    stage?.querySelector<HTMLElement>('.sheet .message input'),
    stage?.querySelector<HTMLElement>('.dock input'),
    form.parentElement?.querySelector<HTMLElement>(':scope > button'),
  ];
  targets
    .find((target) => target?.checkVisibility({ visibilityProperty: true }))
    ?.focus({ preventScroll: true });
}

/** A question or permission request, answered where it shows. */
export function Ask({ orchestraId, ask, twins }: Props) {
  const client = useClient();
  const answer = useOrchestra((s) => s.answers[answerKey(orchestraId, ask.id)]);
  const [own, setOwn] = useState(ask.options.length === 0);
  const readOnly = useOrchestra((s) => s.readOnly);
  const root = useRef<HTMLFormElement>(null);
  const busy = answer?.busy ?? false;
  const ownWords = ask.kind === 'question';

  const send = (values: string[]) => {
    if (values.length === 0) return;
    client.answer(orchestraId, ask.id, values);
    for (const twin of twins ?? []) client.answer(twin.orchestraId, twin.askId, values);
    if (root.current) handOver(root.current);
  };
  const submit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const data = new FormData(event.currentTarget);
    const text = String(data.get('own') ?? '').trim();
    send([...data.getAll('option').map(String), ...(text ? [text] : [])]);
  };

  // A shared link hides what would be run or touched (F11); the server does not send it.
  if (readOnly) {
    return (
      <div className="q">
        <p>{ask.text}</p>
      </div>
    );
  }
  return (
    <form className="q" ref={root} onSubmit={submit}>
      <p>{ask.text}</p>
      {ask.detail && <pre className="cmd">{ask.detail}</pre>}
      {ask.multi &&
        ask.options.map((option) => (
          <label className="pick" key={option.value}>
            <input type="checkbox" name="option" value={option.value} disabled={busy} />
            <span>
              {option.label}
              {option.hint && <small>{option.hint}</small>}
            </span>
          </label>
        ))}
      <div className="btns">
        {!ask.multi &&
          ask.options.map((option, i) => (
            <button
              key={option.value}
              type="button"
              className={i === 0 ? 'b p' : 'b'}
              title={option.hint}
              disabled={busy}
              onClick={() => send([option.value])}
            >
              {option.label}
            </button>
          ))}
        {ownWords && !own && (
          <button type="button" className="b" disabled={busy} onClick={() => setOwn(true)}>
            Khác
          </button>
        )}
        {own && (
          <input
            className="fi"
            name="own"
            aria-label="Trả lời khác"
            placeholder="Trả lời khác"
            autoComplete="off"
            autoFocus={ask.options.length > 0}
            disabled={busy}
          />
        )}
        {(own || ask.multi) && (
          <button type="submit" className={ask.multi ? 'b p' : 'b'} disabled={busy}>
            Gửi
          </button>
        )}
      </div>
      {answer?.error && (
        <p className="err" role="alert">
          {answer.error}
        </p>
      )}
    </form>
  );
}
