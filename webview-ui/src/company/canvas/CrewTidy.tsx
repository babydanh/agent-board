/**
 * "Dọn thợ đã xong", in the clean-up window: who is done, merged and clean, and why the others
 * stay. The server looks at each again before it goes; files and branches are not touched.
 */

import { useCallback, useEffect, useState } from 'react';

import type { OrchestraRequests } from '../../../../core/src/orchestra.js';
import type { OrchestraClient } from '../../orchestra/client.js';
import { whenOpen } from './signIn.js';

type Crew = OrchestraRequests['tidy.crew']['reply'];

interface ListProps {
  crew: Crew;
  busy: boolean;
  onGo: () => void;
}

export function CrewList({ crew: { gone, kept }, busy, onGo }: ListProps) {
  if (gone.length + kept.length === 0) return null;
  const rows = [...gone.map((one) => ({ ...one, reason: 'Xong, đã gộp, sạch' })), ...kept];
  return (
    <section>
      <h3>Thợ</h3>
      <ul className="cv-left">
        {rows.map(({ id, name, reason }, at) => (
          <li key={id} data-kept={at >= gone.length}>
            <span className="cv-left-title">
              <b>{name}</b>
              <small>{at < gone.length ? reason : `Giữ: ${reason}`}</small>
            </span>
          </li>
        ))}
      </ul>
      <button type="button" disabled={busy || gone.length === 0} onClick={onGo}>
        Dọn thợ đã xong ({gone.length})
      </button>
    </section>
  );
}

/** `onDone`: some went, and their folders are leftovers now. */
export function CrewTidy({ client, onDone }: { client: OrchestraClient; onDone: () => void }) {
  const [crew, setCrew] = useState<Crew>({ gone: [], kept: [] });
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState('');
  const load = useCallback(async () => {
    const result = await client.request('tidy.crew', { go: false });
    if (result.ok) setCrew(result.data);
    else setMessage(result.message);
  }, [client]);
  useEffect(
    () =>
      whenOpen(client, () => {
        setMessage('');
        void load();
      }),
    [client, load],
  );
  const go = async () => {
    setBusy(true);
    const result = await client.request('tidy.crew', { go: true });
    if (result.ok) {
      setCrew({ gone: [], kept: result.data.kept });
      setMessage(`Đã dọn ${result.data.gone.length} thợ. Tệp và nhánh của họ vẫn còn.`);
      onDone();
    } else {
      setMessage(result.message);
    }
    setBusy(false);
  };
  return (
    <>
      <CrewList crew={crew} busy={busy} onGo={() => void go()} />
      <p role="status" className="cv-left-message">
        {message}
      </p>
    </>
  );
}
