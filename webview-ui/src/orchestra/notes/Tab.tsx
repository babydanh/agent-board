/** A conductor's notebook: what it keeps between sessions, for the user to read and set right. */

import { type FormEvent, Fragment, useEffect, useState } from 'react';

import type { ConductorProps } from '../features.js';
import { useClient, useOrchestra } from '../hooks.js';

export default function Tab({ orchestra }: ConductorProps) {
  const client = useClient();
  const readOnly = useOrchestra((s) => s.readOnly);
  const [text, setText] = useState<string>();
  const [said, setSaid] = useState<{ words: string; error?: boolean }>();
  // Removing cannot be undone, so it is asked for twice.
  const [removing, setRemoving] = useState(false);
  const { id } = orchestra;
  useEffect(() => {
    let gone = false;
    void client.request('notes.read', { id }).then((result) => {
      if (gone) return;
      if (result.ok) setText(result.data.text);
      else setSaid({ words: result.message, error: true });
    });
    return () => {
      gone = true;
    };
  }, [client, id]);
  const write = async (next: string) => {
    const result = await client.request('notes.write', { id, text: next });
    setSaid(
      result.ok ? { words: next ? 'Đã lưu' : 'Đã xoá' } : { words: result.message, error: true },
    );
    if (result.ok) setText(next);
  };
  const save = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    void write(String(new FormData(event.currentTarget).get('notes') ?? ''));
  };
  if (text === undefined) return <p role="status">{said?.words ?? 'Đang đọc…'}</p>;
  return (
    <form className="pane" onSubmit={save}>
      <label>
        Sổ nhớ (gợi ý cho phiên sau, không phải lệnh)
        <textarea
          className="fi"
          name="notes"
          rows={10}
          defaultValue={text}
          key={text}
          readOnly={readOnly}
          placeholder="Chưa ghi gì"
          onChange={() => setSaid(undefined)}
        />
      </label>
      {!readOnly && (
        <div className="btns">
          {/* Keyed: a reused node would turn the pressed button into "Lưu" mid-click. */}
          {removing ? (
            <Fragment key="sure">
              <button
                type="button"
                className="b d"
                onClick={() => {
                  setRemoving(false);
                  void write('');
                }}
              >
                Xoá thật
              </button>
              <button type="button" className="b" autoFocus onClick={() => setRemoving(false)}>
                Thôi
              </button>
            </Fragment>
          ) : (
            <Fragment key="actions">
              <button type="submit" className="b p">
                Lưu
              </button>
              <button
                type="button"
                className="b d"
                disabled={!text}
                onClick={() => setRemoving(true)}
              >
                Xoá sổ
              </button>
            </Fragment>
          )}
        </div>
      )}
      {said && <p role={said.error ? 'alert' : 'status'}>{said.words}</p>}
    </form>
  );
}
