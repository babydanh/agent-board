import { type FormEvent, useEffect, useRef, useState } from 'react';

import type { OrchestraSession } from '../../../../core/src/orchestra.js';
import { useClient, useGo } from '../hooks.js';
import { nameFor } from './words.js';

interface Props {
  session: OrchestraSession;
  onCancel: () => void;
}

/** Asks only for the name; the folder and the conversation are the session's. */
export function TakeForm({ session, onCancel }: Props) {
  const client = useClient();
  const go = useGo();
  const [state, setState] = useState({ busy: false, error: '' });
  const here = useRef(true);
  useEffect(() => {
    here.current = true;
    return () => {
      here.current = false;
    };
  }, []);
  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const name = String(new FormData(event.currentTarget).get('name') ?? '').trim();
    if (!name || state.busy) return;
    setState({ busy: true, error: '' });
    const { sessionId } = session;
    const result = await client.request('sessions.take', { sessionId, name });
    // "Thôi" was pressed meanwhile: the page stays where it is.
    if (!here.current) return;
    if (result.ok) return go({ id: result.data.id });
    setState({ busy: false, error: result.message });
  };
  return (
    <form onSubmit={(event) => void submit(event)}>
      <p>Nhạc trưởng mới sẽ tiếp tục: {session.title}</p>
      <label>
        Tên
        <input
          className="fi"
          name="name"
          defaultValue={nameFor(session.folder)}
          maxLength={16}
          autoComplete="off"
          autoFocus
        />
      </label>
      {state.error && (
        <p className="err" role="alert">
          {state.error}
        </p>
      )}
      <div className="btns">
        <button type="submit" className="b p" disabled={state.busy}>
          Tiếp tục
        </button>
        <button type="button" className="b" onClick={onCancel}>
          Thôi
        </button>
      </div>
    </form>
  );
}
