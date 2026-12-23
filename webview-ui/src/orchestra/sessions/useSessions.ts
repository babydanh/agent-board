import { useEffect, useRef, useState } from 'react';

import type { OrchestraPastLine, OrchestraSession } from '../../../../core/src/orchestra.js';
import { useClient } from '../hooks.js';

export interface Listed {
  sessions?: OrchestraSession[];
  next?: string;
  error: string;
}

export interface Reading {
  session: OrchestraSession;
  lines: OrchestraPastLine[];
  next?: string;
  error: string;
}

/** The list, read when the window opens, and the conversation that is being read. */
export function useSessions() {
  const client = useClient();
  const [listed, setListed] = useState<Listed>({ error: '' });
  const [reading, setReading] = useState<Reading>();
  /** Only the answer to the newest question of each kind is shown. */
  const listAsked = useRef(0);
  const readAsked = useRef(0);

  const list = async (after?: string, have: OrchestraSession[] = []) => {
    const mine = ++listAsked.current;
    const result = await client.request('sessions.list', { after });
    if (mine !== listAsked.current) return;
    if (!result.ok) return setListed({ sessions: have, next: after, error: result.message });
    const { items, next } = result.data;
    setListed({ sessions: [...have, ...items], next, error: '' });
  };
  const read = async (
    session: OrchestraSession,
    after?: string,
    have: OrchestraPastLine[] = [],
  ) => {
    const { sessionId } = session;
    const mine = ++readAsked.current;
    const result = await client.request('sessions.read', { sessionId, after });
    if (mine !== readAsked.current) return;
    if (!result.ok) {
      return setReading({ session, lines: have, next: after, error: result.message });
    }
    const { items, next } = result.data;
    setReading({ session, lines: [...items, ...have], next, error: '' });
  };

  useEffect(() => {
    void list();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- once, when the window opens
  }, []);

  return {
    listed,
    reading,
    more: () => void list(listed.next, listed.sessions),
    read: (session: OrchestraSession) => void read(session),
    older: () => void read(reading!.session, reading!.next, reading!.lines),
    back: () => {
      readAsked.current += 1;
      setReading(undefined);
    },
  };
}
