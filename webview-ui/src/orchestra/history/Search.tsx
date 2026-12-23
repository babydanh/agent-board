import './history.css';

import { useEffect, useState } from 'react';

import type { SearchProps } from '../features.js';
import { Icon } from '../Icon.js';
import { PastLines } from './PastLines.js';
import { SearchView } from './SearchView.js';
import { useReading, useSearch } from './useSearch.js';

/** Ctrl K: a window over the page. */
export default function Search({ onClose, onOpen }: SearchProps) {
  const search = useSearch();
  const { reading, read, older, back } = useReading();
  // The keyboard goes back to where it was.
  // Read before the window renders: its own field takes the focus before any effect runs.
  const [from] = useState(() => document.activeElement);
  useEffect(() => {
    return () => {
      if (from instanceof HTMLElement && from.isConnected) from.focus({ preventScroll: true });
    };
  }, [from]);

  return (
    <div className="pop find" role="dialog" aria-label="Tìm">
      {reading ? (
        <>
          <header>
            <button type="button" className="x" aria-label="Lại" autoFocus onClick={back}>
              <Icon name="back" />
            </button>
            <h2>{reading.title}</h2>
            <button type="button" className="x" aria-label="Đóng" onClick={onClose}>
              <Icon name="close" />
            </button>
          </header>
          {reading.error && (
            <p className="err" role="alert">
              {reading.error}
            </p>
          )}
          <PastLines lines={reading.lines} older={!!reading.next} onOlder={older} />
        </>
      ) : (
        <SearchView
          query={search.query}
          hits={search.hits}
          next={search.next}
          error={search.error}
          onQuery={search.setQuery}
          onMore={search.more}
          onOpen={(hit) => onOpen({ id: hit.id!, jobId: hit.jobId })}
          onRead={read}
          onClose={onClose}
        />
      )}
    </div>
  );
}
