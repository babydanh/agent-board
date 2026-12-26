/** What the user forbids here and below, typed once and given again at every start. */

import { type FormEvent, useState } from 'react';

import type { ConductorProps } from '../features.js';
import { useCommand } from '../hooks.js';

export default function Tab({ orchestra }: ConductorProps) {
  const { busy, error, run } = useCommand();
  const [saved, setSaved] = useState(false);
  const save = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const text = String(new FormData(event.currentTarget).get('rules') ?? '');
    setSaved(await run({ type: 'rules', id: orchestra.id, text }));
  };
  return (
    <form className="rules" onSubmit={(event) => void save(event)}>
      <label>
        Điều cấm (áp dụng cho cả các con bên dưới)
        <textarea
          className="fi"
          name="rules"
          rows={6}
          maxLength={4000}
          defaultValue={orchestra.rules ?? ''}
          placeholder="Ví dụ: để yên thư mục X"
          onChange={() => setSaved(false)}
        />
      </label>
      <button type="submit" className="b p" disabled={busy}>
        Lưu
      </button>
      {saved && <p role="status">Đã lưu</p>}
      {error && (
        <p className="err" role="alert">
          {error}
        </p>
      )}
    </form>
  );
}
