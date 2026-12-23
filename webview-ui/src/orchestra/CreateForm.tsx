import { type FormEvent, useEffect, useRef, useState } from 'react';

import type { OrchestraEngine } from '../../../core/src/orchestra.js';
import { useClient, useCommand } from './hooks.js';
import { Slot } from './slots.js';

interface Props {
  /** Nobody exists yet: the form explains itself and cannot be closed. */
  first: boolean;
  /** The project it is most likely for. */
  folder?: string;
  /** Called with the ids known before, so the page can find the new one. */
  onCreated: (known: Set<string>) => void;
  onClose: () => void;
}

export function CreateForm({ first, folder: suggested, onCreated, onClose }: Props) {
  const client = useClient();
  const create = useCommand();
  const name = useRef<HTMLInputElement>(null);
  const folder = useRef<HTMLInputElement>(null);
  const [engine, setEngine] = useState<OrchestraEngine>('claude');
  useEffect(() => name.current?.focus(), []);

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const data = new FormData(event.currentTarget);
    const value = (field: string) => String(data.get(field) ?? '').trim();
    if (!value('name') || !value('folder')) return;
    const known = new Set(client.getState().orchestras.map((o) => o.id));
    // What the features' fields add; a field that is not there adds nothing.
    const command = {
      type: 'create',
      name: value('name'),
      folder: value('folder'),
      engine: (value('engine') || undefined) as OrchestraEngine | undefined,
      account: value('account') || undefined,
      machine: value('machine') || undefined,
    } as const;
    if (await create.run(command)) onCreated(known);
  };

  const slot = { engine, setFolder: (path: string) => (folder.current!.value = path) };
  return (
    <form
      className={first ? 'mk first' : 'mk'}
      onSubmit={(event) => void submit(event)}
      onChange={(event) => {
        const chosen = new FormData(event.currentTarget).get('engine');
        setEngine(chosen === 'omp' ? 'omp' : 'claude');
      }}
    >
      {first && <p>Đặt tên nhạc trưởng đầu tiên và chọn dự án cho nó.</p>}
      <label>
        Tên
        <input className="fi" name="name" ref={name} required maxLength={16} autoComplete="off" />
      </label>
      <div className="beside">
        <label>
          Thư mục dự án
          <input
            className="fi"
            name="folder"
            ref={folder}
            required
            autoComplete="off"
            spellCheck={false}
            defaultValue={suggested}
            placeholder="C:\du-an\ten"
          />
        </label>
        <Slot name="folder" props={slot} />
      </div>
      <Slot name="createForm" props={slot} />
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
