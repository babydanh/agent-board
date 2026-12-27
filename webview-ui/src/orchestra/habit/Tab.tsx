/** The user says once how the conductor should work; it turns that into a habit of the project. */

import { type FormEvent, useState } from 'react';

import type { ConductorProps } from '../features.js';
import { useClient } from '../hooks.js';
import { HabitCard } from './HabitCard.js';

export default function Tab({ orchestra }: ConductorProps) {
  const client = useClient();
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<{ words: string; error?: boolean }>();
  const { id, habit } = orchestra;
  const ask = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const form = event.currentTarget;
    const words = String(new FormData(form).get('words') ?? '').trim();
    if (!words) return;
    setBusy(true);
    const result = await client.request('habit.ask', { id, words });
    setBusy(false);
    setSaid(result.ok ? { words: 'Đang viết thành nếp…' } : { words: result.message, error: true });
    if (result.ok) form.reset();
  };
  return (
    <div className="pane">
      {habit && <HabitCard key={habit.name + habit.text} id={id} habit={habit} />}
      <form onSubmit={(event) => void ask(event)}>
        <label>
          Lần sau làm khác đi thế nào?
          <textarea
            className="fi"
            name="words"
            rows={3}
            maxLength={4000}
            placeholder="Ví dụ: chạy test trước khi báo xong"
          />
        </label>
        <button type="submit" className="b p" disabled={busy}>
          Sửa nếp
        </button>
      </form>
      {said && !habit && <p role={said.error ? 'alert' : 'status'}>{said.words}</p>}
    </div>
  );
}
