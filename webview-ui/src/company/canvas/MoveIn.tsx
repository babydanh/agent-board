/**
 * MoveIn: the Claude Code terminals open outside the app, and moving them in. The server ends the
 * program there and goes on with its talk here; one at work is waited for while this window is open.
 */

import { useEffect, useRef, useState } from 'react';

import type { OrchestraOpenSession } from '../../../../core/src/orchestra.js';
import type { OrchestraClient } from '../../orchestra/client.js';
import { Dialog } from './Dialog.js';
import { firstTicked, lastPart, nextStep, places, stateText } from './moveInList.js';
import { whenOpen } from './signIn.js';

/** The server reads the whole process table at each look. */
const LOOK_AGAIN_MS = 5000;

interface ListProps {
  items: readonly OrchestraOpenSession[];
  ticked: ReadonlySet<string>;
  waiting: ReadonlySet<string>;
  onTick: (id: string) => void;
}

export function MoveList({ items, ticked, waiting, onTick }: ListProps) {
  const where = places(items);
  return (
    <ul className="cv-left">
      {items.map((one, at) => (
        <li key={one.sessionId} title={one.folder}>
          <input
            type="checkbox"
            aria-label={`Đưa vào ${one.title}`}
            disabled={waiting.has(one.sessionId)}
            checked={ticked.has(one.sessionId)}
            onChange={() => onTick(one.sessionId)}
          />
          <span className="cv-left-title">
            <b>
              {lastPart(one.folder)}: {one.title}
            </b>
            <small>
              {stateText(one, waiting.has(one.sessionId))} · {where[at]}
            </small>
          </span>
        </li>
      ))}
    </ul>
  );
}

function useMoveIn(client: OrchestraClient, projects: readonly string[]) {
  const [items, setItems] = useState<OrchestraOpenSession[]>();
  const [ticked, setTicked] = useState<ReadonlySet<string>>(new Set());
  /** By session, whether a command it runs may be stopped. */
  const [waiting, setWaiting] = useState<ReadonlyMap<string, boolean>>(new Map());
  const [message, setMessage] = useState('');
  const here = useRef(true);
  const first = useRef(projects);
  const pressed = useRef(false);
  useEffect(() => {
    here.current = true;
    return () => {
      here.current = false;
    };
  }, []);
  useEffect(
    () =>
      whenOpen(client, () => {
        void client.request('sessions.open', {}).then((result) => {
          if (!here.current) return;
          if (!result.ok) return setMessage(result.message);
          setItems(result.data.items);
          setTicked(firstTicked(result.data.items, first.current));
        });
      }),
    [client],
  );
  useEffect(() => {
    if (waiting.size === 0) return;
    const look = async () => {
      const seen = await client.request('sessions.open', {});
      if (!here.current) return;
      const left = new Map(waiting);
      const done = new Set<string>();
      const troubles: string[] = seen.ok ? [] : [seen.message];
      const found = seen.ok ? seen.data.items : [];
      // One after another: each may take the blank tile of its folder.
      for (const [sessionId, stopCommand] of seen.ok ? waiting : []) {
        const one = found.find((item) => item.sessionId === sessionId);
        const step = nextStep(one, stopCommand);
        if (step === 'wait') continue;
        if (step === 'move') {
          const moved = await client.request('sessions.move', { sessionId, stopCommand });
          if (moved.ok) done.add(sessionId);
          else troubles.push(moved.message);
          // Closed meanwhile: nothing more is moved.
          if (!here.current) return;
        }
        left.delete(sessionId);
      }
      setItems(found.filter((item) => !done.has(item.sessionId)));
      setTicked((now) => new Set([...now].filter((id) => left.has(id) || !waiting.has(id))));
      setMessage(
        [done.size > 0 && `Đã đưa vào ${done.size}.`, ...troubles].filter(Boolean).join(' '),
      );
      setWaiting(left);
    };
    const timer = setTimeout(() => void look(), pressed.current ? 0 : LOOK_AGAIN_MS);
    pressed.current = false;
    return () => clearTimeout(timer);
  }, [client, waiting]);
  const tick = (id: string) =>
    setTicked((now) => {
      const next = new Set(now);
      if (!next.delete(id)) next.add(id);
      return next;
    });
  const start = () => {
    const chosen = (items ?? []).filter((one) => ticked.has(one.sessionId));
    pressed.current = true;
    setMessage('');
    setWaiting(new Map(chosen.map((one) => [one.sessionId, one.state === 'command'])));
  };
  return { items, ticked, waiting: new Set(waiting.keys()), message, tick, start };
}

interface Props {
  client: OrchestraClient;
  /** The folders of the projects on the board. */
  projects: readonly string[];
  onClose: () => void;
}

export function MoveIn({ client, projects, onClose }: Props) {
  const { items, ticked, waiting, message, tick, start } = useMoveIn(client, projects);
  const chosen = [...ticked].filter((id) => !waiting.has(id)).length;
  return (
    <Dialog client={client} title="Đưa cmd vào" onClose={onClose}>
      {items === undefined && message === '' && <p role="status">Đang xem…</p>}
      {items?.length === 0 && message === '' && <p>Không có cmd Claude nào đang mở bên ngoài.</p>}
      {items && <MoveList items={items} ticked={ticked} waiting={waiting} onTick={tick} />}
      <p className="cv-left-note">
        Cmd cũ đóng lại, hội thoại tiếp tục trong ô.
        {waiting.size > 0 && ' Để cửa sổ này mở, cmd nào xong lượt thì tự vào.'}
      </p>
      <p role="status" className="cv-left-message">
        {message}
      </p>
      <div className="cv-dialog-actions">
        <button
          type="button"
          className="primary"
          disabled={chosen === 0 || waiting.size > 0}
          onClick={start}
        >
          {waiting.size > 0 ? `Còn chờ ${waiting.size}` : `Đưa vào ${chosen}`}
        </button>
      </div>
    </Dialog>
  );
}
