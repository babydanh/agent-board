import { type FormEvent, useEffect, useRef } from 'react';

import { useClient, useCommand } from './hooks.js';

interface Props {
  /** Nobody exists yet: the form explains itself and cannot be closed. */
  first: boolean;
  /** Called with the ids known before, so the page can find the new one. */
  onCreated: (known: Set<string>) => void;
  onClose: () => void;
}

export function CreateForm({ first, onCreated, onClose }: Props) {
  const client = useClient();
  const create = useCommand();
  const name = useRef<HTMLInputElement>(null);
  useEffect(() => name.current?.focus(), []);

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const data = new FormData(event.currentTarget);
    const value = (field: string) => String(data.get(field) ?? '').trim();
    if (!value('name') || !value('folder')) return;
    const known = new Set(client.getState().orchestras.map((o) => o.id));
    const command = { type: 'create', name: value('name'), folder: value('folder') } as const;
    if (await create.run(command)) onCreated(known);
  };

  return (
    <form className={first ? 'mk first' : 'mk'} onSubmit={(event) => void submit(event)}>
      {first && <p>Đặt tên nhạc trưởng đầu tiên và chọn dự án cho nó.</p>}
      <label>
        Tên
        <input className="fi" name="name" ref={name} required maxLength={16} autoComplete="off" />
      </label>
      <label>
        Thư mục dự án
        <input
          className="fi"
          name="folder"
          required
          autoComplete="off"
          spellCheck={false}
          placeholder="C:\du-an\ten"
        />
      </label>
      {create.error && (
        <p className="err" role="alert">
          {create.error}
        </p>
      )}
      <div className="btns">
        <button type="submit" className="b p" disabled={create.busy}>
          Tạo
        </button>
        {!first && (
          <button type="button" className="b" onClick={onClose}>
            Thôi
          </button>
        )}
      </div>
    </form>
  );
}
