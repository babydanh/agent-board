import './library.css';

import { useEffect, useRef, useState } from 'react';

import type { OrchestraLibraryItem } from '../../../../core/src/orchestra.js';
import type { MessageBoxProps } from '../features.js';
import { useClient } from '../hooks.js';
import { CommandList } from './CommandList.js';
import { wanted } from './wanted.js';

const TYPING_MS = 150;

interface Found {
  /** The conductor whose folder was asked. */
  id: string;
  query: string;
  items: OrchestraLibraryItem[];
  error: string;
}

/** The commands that match what is typed after "/". */
function useCommands(id: string, query: string | null) {
  const client = useClient();
  const [found, setFound] = useState<Found>();
  useEffect(() => {
    if (query === null) return;
    let stale = false;
    const ask = async () => {
      const result = await client.request('library.list', { id, query });
      if (stale) return;
      setFound(
        result.ok
          ? { id, query, items: result.data.items, error: '' }
          : { id, query, items: [], error: result.message },
      );
    };
    const timer = setTimeout(() => void ask(), TYPING_MS);
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  }, [client, id, query]);
  return query === null || found?.id !== id ? undefined : found;
}

/** A list above the message box while a command is being typed. */
export default function Commands({ orchestra, text, setText }: MessageBoxProps) {
  const query = wanted(text);
  /** The text whose list was closed with Escape. */
  const [closed, setClosed] = useState<string>();
  const found = useCommands(orchestra.id, closed === text ? null : query);
  const box = useRef<HTMLDivElement>(null);
  const shown = found !== undefined;

  // Escape closes the list, not the panel behind it.
  useEffect(() => {
    if (!shown) return;
    const escape = (event: KeyboardEvent) => {
      const here = box.current?.closest('form')?.contains(event.target as Node);
      if (event.key !== 'Escape' || event.isComposing || !here) return;
      event.stopPropagation();
      setClosed(text);
    };
    window.addEventListener('keydown', escape, true);
    return () => window.removeEventListener('keydown', escape, true);
  }, [shown, text]);

  const pick = (name: string) => {
    box.current?.closest('form')?.querySelector('input')?.focus();
    setText(`/${name} `);
  };

  if (!found) return null;
  return (
    <div className="commands" ref={box} role="group" aria-label="Lệnh">
      <CommandList items={found.items} error={found.error} onPick={pick} />
    </div>
  );
}
