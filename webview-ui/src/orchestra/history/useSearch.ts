import { useEffect, useRef, useState } from 'react';

import type { OrchestraHit, OrchestraPastLine } from '../../../../core/src/orchestra.js';
import { useClient } from '../hooks.js';

const TYPING_MS = 250;
const MIN_CHARS = 2;

interface Found {
  /** What the hits answer. */
  query?: string;
  hits?: OrchestraHit[];
  next?: string;
  error: string;
}

/** What was typed and what the server found for the newest of it. */
export function useSearch() {
  const client = useClient();
  const [query, setQuery] = useState('');
  const [found, setFound] = useState<Found>({ error: '' });
  /** Only the answer to the newest question is shown. */
  const asked = useRef(0);

  const ask = async (text: string, after?: string, before: OrchestraHit[] = []) => {
    const mine = ++asked.current;
    const result = await client.request('history.search', { query: text, after });
    if (mine !== asked.current) return;
    if (!result.ok) {
      // A failed further page keeps what is shown.
      const kept = after ? { query: text, hits: before, next: after } : {};
      return setFound({ ...kept, error: result.message });
    }
    const { items, next } = result.data;
    setFound({ query: text, hits: [...before, ...items], next, error: '' });
  };

  useEffect(() => {
    const text = query.trim();
    if (text.length < MIN_CHARS) {
      asked.current += 1;
      return;
    }
    const timer = setTimeout(() => void ask(text), TYPING_MS);
    return () => clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- the typed text decides
  }, [query]);

  const short = query.trim().length < MIN_CHARS;
  const more = () => void ask(found.query!, found.next, found.hits);
  // Further pages belong to the query they answer, not to what is being typed.
  const next = found.query === query.trim() ? found.next : undefined;
  const shown: Found = short ? { error: '' } : { ...found, next };
  return { query, setQuery, more, ...shown };
}

export interface Reading {
  title: string;
  lines: OrchestraPastLine[];
  next?: string;
  error: string;
}

/** A conversation read page by page, newest first. */
export function useReading() {
  const client = useClient();
  const [reading, setReading] = useState<Reading & { hitId: string }>();
  const asked = useRef(0);
  const load = async (
    hitId: string,
    title: string,
    after?: string,
    have: OrchestraPastLine[] = [],
  ) => {
    const mine = ++asked.current;
    const result = await client.request('history.read', { hitId, after });
    if (mine !== asked.current) return;
    const base = { hitId, title };
    if (!result.ok) return setReading({ ...base, lines: have, next: after, error: result.message });
    const { items, next } = result.data;
    setReading({ ...base, lines: [...items, ...have], next, error: '' });
  };
  return {
    reading,
    read: (hit: OrchestraHit) => void load(hit.hitId!, hit.title),
    older: () => void load(reading!.hitId, reading!.title, reading!.next, reading!.lines),
    back: () => {
      asked.current += 1;
      setReading(undefined);
    },
  };
}
