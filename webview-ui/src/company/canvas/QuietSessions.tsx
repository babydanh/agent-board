/**
 * Sessions left quiet for long, in the clean-up window: nothing is ticked for the user, and the
 * server looks again before it closes one.
 */

import { useCallback, useEffect, useState } from 'react';

import type { OrchestraQuietSession } from '../../../../core/src/orchestra.js';
import type { OrchestraClient } from '../../orchestra/client.js';
import { whenOpen } from './signIn.js';
import { quietText, sizeText } from './tidyList.js';

interface ListProps {
  items: readonly OrchestraQuietSession[];
  ticked: ReadonlySet<string>;
  busy: boolean;
  onTick: (id: string) => void;
  onSleep: () => void;
}

export function QuietList({ items, ticked, busy, onTick, onSleep }: ListProps) {
  if (items.length === 0) return null;
  return (
    <section>
      <h3>Phiên để yên lâu</h3>
      <ul className="cv-left">
        {items.map((one) => (
          <li key={one.sessionId} title={one.folder} data-kept={one.reason !== undefined}>
            <input
              type="checkbox"
              aria-label={`Cho ngủ ${one.name}`}
              disabled={one.reason !== undefined}
              checked={ticked.has(one.sessionId)}
              onChange={() => onTick(one.sessionId)}
            />
            <span className="cv-left-title">
              <b>{one.name}</b>
              <small>{[quietText(one.quietMinutes), one.reason].filter(Boolean).join(' · ')}</small>
            </span>
            <span className="cv-left-size">
              {one.bytes === undefined ? '' : sizeText(one.bytes)}
            </span>
          </li>
        ))}
      </ul>
      <button type="button" disabled={busy || ticked.size === 0} onClick={onSleep}>
        Cho ngủ
      </button>
    </section>
  );
}

export function QuietSessions({ client }: { client: OrchestraClient }) {
  const [items, setItems] = useState<OrchestraQuietSession[]>([]);
  const [ticked, setTicked] = useState<ReadonlySet<string>>(new Set());
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState('');
  const load = useCallback(async () => {
    const result = await client.request('tidy.sessions', {});
    setItems(result.ok ? result.data.items : []);
    setTicked(new Set());
    if (!result.ok) setMessage(result.message);
  }, [client]);
  useEffect(
    () =>
      whenOpen(client, () => {
        setMessage('');
        void load();
      }),
    [client, load],
  );
  const tick = (id: string) =>
    setTicked((now) => {
      const next = new Set(now);
      if (!next.delete(id)) next.add(id);
      return next;
    });
  const sleep = async () => {
    setBusy(true);
    const result = await client.request('tidy.sleep', { sessionIds: [...ticked] });
    if (result.ok) {
      const { slept, kept } = result.data;
      const stayed = kept.length === 0 ? '' : ` Giữ lại ${kept.length}: ${kept[0].reason}.`;
      setMessage(`Đã cho ngủ ${slept.length}. Mở lại đúng cuộc trong Phiên bên ngoài.${stayed}`);
    } else {
      setMessage(result.message);
    }
    await load();
    setBusy(false);
  };
  return (
    <>
      <QuietList
        items={items}
        ticked={ticked}
        busy={busy}
        onTick={tick}
        onSleep={() => void sleep()}
      />
      <p role="status" className="cv-left-message">
        {message}
      </p>
    </>
  );
}
