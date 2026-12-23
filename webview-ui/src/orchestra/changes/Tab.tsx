import './changes.css';

import { useCallback, useEffect, useRef, useState } from 'react';

import type { OrchestraDiffHunk } from '../../../../core/src/orchestra.js';
import type { JobProps } from '../features.js';
import { useClient, useTopic } from '../hooks.js';
import { Icon } from '../Icon.js';
import { Diff, FileList } from './views.js';

interface Shown {
  hunks: OrchestraDiffHunk[];
  binary: boolean;
  cut?: boolean;
  next?: string;
  busy: boolean;
  error?: string;
}

const EMPTY: Shown = { hunks: [], binary: false, busy: true };

/** One file's diff, a page at a time. */
function FileDiff({ id, jobId, path }: { id: string; jobId: string; path: string }) {
  const client = useClient();
  const [shown, setShown] = useState<Shown>(EMPTY);
  const load = useCallback(
    async (after?: string) => {
      const params = { id, jobId, path, after };
      const result = await client.request('changes.diff', params);
      setShown((old) => {
        if (!result.ok) return { ...old, busy: false, error: result.message };
        const hunks = [...(after ? old.hunks : []), ...result.data.items];
        const binary = result.data.binary === true;
        const { next, truncated: cut } = result.data;
        return { hunks, binary, cut, next, busy: false };
      });
    },
    [client, id, jobId, path],
  );
  // Once: a strict-mode second run would only read the same page again.
  const asked = useRef(false);
  useEffect(() => {
    if (asked.current) return;
    asked.current = true;
    void load();
  }, [load]);
  const more = () => {
    setShown((old) => ({ ...old, busy: true }));
    void load(shown.next);
  };
  return (
    <>
      <Diff hunks={shown.hunks} binary={shown.binary} cut={shown.cut} />
      {shown.error && (
        <p className="err" role="alert">
          {shown.error}
        </p>
      )}
      {shown.busy && <p role="status">Đang đọc…</p>}
      {shown.next && !shown.busy && (
        <button type="button" className="b" onClick={more}>
          Thêm
        </button>
      )}
    </>
  );
}

export default function Tab({ orchestra, job }: JobProps) {
  const changes = useTopic('changes', { id: orchestra.id, jobId: job.id });
  const [path, setPath] = useState<string>();
  return (
    <div className="log changes">
      {changes.trouble && (
        <p className="err" role="alert">
          {changes.trouble}
        </p>
      )}
      {path === undefined ? (
        <FileList changes={changes.data} onPick={setPath} />
      ) : (
        <>
          <button
            type="button"
            className="b back"
            aria-label={`Lại, từ ${path}`}
            autoFocus
            onClick={() => setPath(undefined)}
          >
            <Icon name="back" />
            {path}
          </button>
          <FileDiff key={path} id={orchestra.id} jobId={job.id} path={path} />
        </>
      )}
    </div>
  );
}
