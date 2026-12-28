/** TraceOutput: the whole output of a command, asked for when it is opened and let go when closed. */

import './trace.css';

import { useEffect, useState } from 'react';

import type { OrchestraRequests } from '../../../../core/src/orchestra.js';
import { useClient } from '../../orchestra/hooks.js';
import { sizeText } from './tidyList.js';

/** Nothing in it while it is being read. */
export interface OutputRead {
  data?: OrchestraRequests['trace.read']['reply'];
  trouble?: string;
}

export function OutputView({ read, onAgain }: { read: OutputRead; onAgain: () => void }) {
  const { data, trouble } = read;
  if (trouble !== undefined)
    return (
      <p className="cv-out-note" role="alert">
        Chưa đọc được: {trouble}{' '}
        <button type="button" onClick={onAgain}>
          Thử lại
        </button>
      </p>
    );
  if (data === undefined)
    return (
      <p className="cv-out-note" role="status">
        Đang đọc…
      </p>
    );
  if (data.output === '') return <p className="cv-out-note">Không in ra gì</p>;
  return (
    <>
      {/* `cmd`: the canvas leaves the wheel over it alone. */}
      <pre
        className="cmd cv-out"
        tabIndex={0}
        role="region"
        aria-label="Toàn bộ kết quả"
        // Marking its text drags neither the tile nor the canvas.
        onPointerDown={(event) => event.stopPropagation()}
      >
        {data.output}
      </pre>
      {data.cut ? <p className="cv-out-note">Quá dài: đã bỏ {sizeText(data.cut)} ở giữa</p> : null}
    </>
  );
}

export function TraceOutput({ id }: { id: string }) {
  const client = useClient();
  const [read, setRead] = useState<OutputRead>({});
  const [round, setRound] = useState(0);
  useEffect(() => {
    let gone = false;
    void client.request('trace.read', { id }).then((result) => {
      if (!gone) setRead(result.ok ? { data: result.data } : { trouble: result.message });
    });
    return () => {
      gone = true;
    };
  }, [client, id, round]);
  const again = () => {
    setRead({});
    setRound(round + 1);
  };
  return <OutputView read={read} onAgain={again} />;
}
