/** A correction the conductor wrote down; it holds from now on only after the user's yes. */

import { type FormEvent, useState } from 'react';

import type { OrchestraHabit } from '../../../../core/src/orchestra.js';
import type { CommandResult } from '../client.js';
import { useClient } from '../hooks.js';

/** The server's words when the project has a habit of this name. */
const THERE = 'Đã có nếp tên này';

export function HabitCard({ id, habit }: { id: string; habit: OrchestraHabit }) {
  const client = useClient();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const older = error.startsWith(THERE);
  const send = async (request: Promise<CommandResult>) => {
    setBusy(true);
    const result = await request;
    setBusy(false);
    setError(result.ok ? '' : result.message);
  };
  const keep = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const text = String(new FormData(event.currentTarget).get('text') ?? '');
    void send(client.request('habit.keep', { id, text, replace: older }));
  };
  return (
    <form className="q" aria-label={`Nếp mới: ${habit.name}`} onSubmit={keep}>
      <p>
        <b>Nếp mới: {habit.name}</b>
        <br />
        {habit.always ? 'Áp dụng cho mọi phiên' : `Dùng khi: ${habit.when}`}
      </p>
      <textarea
        className="fi"
        name="text"
        rows={5}
        aria-label="Nội dung nếp"
        defaultValue={habit.text}
      />
      <div className="btns">
        <button type="submit" className="b p" disabled={busy}>
          {older ? 'Thay bản cũ' : 'Giữ'}
        </button>
        <button
          type="button"
          className="b"
          disabled={busy}
          onClick={() => void send(client.request('habit.drop', { id }))}
        >
          Bỏ
        </button>
      </div>
      {error && (
        <p className="err" role="alert">
          {error}
        </p>
      )}
    </form>
  );
}
