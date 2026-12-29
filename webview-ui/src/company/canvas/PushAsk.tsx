/** A job that goes to another machine waits here until the user lets its branches be pushed. */

import { useState } from 'react';

import type { CommandResult } from '../../orchestra/client.js';
import { useClient } from '../../orchestra/hooks.js';
import type { DeskEntry } from './deskQueue.js';
import type { Need } from './needs.js';

export function PushAsk({ item, push }: { item: Need; push: NonNullable<DeskEntry['push']> }) {
  const client = useClient();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const send = async (command: Promise<CommandResult>) => {
    setBusy(true);
    const result = await command;
    setBusy(false);
    setError(result.ok ? '' : result.message);
  };
  const at = { id: item.orchestraId, jobId: push.jobId };
  return (
    <div className="q">
      <p>{item.ask.text}</p>
      <pre className="cmd">{push.branch}</pre>
      <div className="btns">
        <button
          type="button"
          className="b p"
          disabled={busy}
          onClick={() => void send(client.request('route.allow', { ...at, branch: push.branch }))}
        >
          Cho đẩy
        </button>
        <button
          type="button"
          className="b"
          disabled={busy}
          onClick={() => void send(client.send({ type: 'stop', ...at }))}
        >
          Dừng việc
        </button>
      </div>
      {error && (
        <p className="err" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
