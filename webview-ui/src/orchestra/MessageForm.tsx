import { type FormEvent, type ReactNode, useState } from 'react';

import type { Orchestra } from '../../../core/src/orchestra.js';
import { SIGN_IN } from './constants.js';
import { useClient } from './hooks.js';

interface Draft {
  text: string;
  busy: boolean;
  error: string;
}
const EMPTY: Draft = { text: '', busy: false, error: '' };

interface Props {
  orchestra: Orchestra;
  jobId?: string;
  placeholder: string;
  className?: string;
  /** Out of sight, with its drafts kept. */
  hidden?: boolean;
  /** The send button's face. */
  children: ReactNode;
  before?: ReactNode;
}

/** Keeps one draft per conductor and job; the text goes away only once the server has it. */
export function MessageForm({
  orchestra,
  jobId,
  placeholder,
  className = '',
  hidden,
  children,
  before,
}: Props) {
  const client = useClient();
  const [drafts, setDrafts] = useState<Record<string, Draft>>({});
  const key = `${orchestra.id}/${jobId ?? ''}`;
  const draft = drafts[key] ?? EMPTY;
  const save = (next: Draft) => setDrafts((all) => ({ ...all, [key]: next }));

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const text = draft.text.trim();
    if (!text || draft.busy) return;
    save({ text: draft.text, busy: true, error: '' });
    const result = await client.send({ type: 'send', id: orchestra.id, text, jobId });
    save(result.ok ? EMPTY : { text: draft.text, busy: false, error: result.message });
  };

  const trouble = orchestra.state === 'signed_out' ? SIGN_IN : orchestra.error;
  return (
    <div className={`message ${className}`} hidden={hidden}>
      {trouble && <p className="err">{trouble}</p>}
      {draft.error && (
        <p className="err" role="alert">
          {draft.error}
        </p>
      )}
      <form onSubmit={(event) => void submit(event)}>
        {before}
        <input
          value={draft.text}
          readOnly={draft.busy}
          placeholder={placeholder}
          aria-label={placeholder}
          autoComplete="off"
          onChange={(event) => save({ text: event.target.value, busy: false, error: '' })}
        />
        {children}
      </form>
    </div>
  );
}
