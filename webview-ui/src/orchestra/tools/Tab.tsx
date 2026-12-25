import { useEffect, useState } from 'react';

import type { Orchestra } from '../../../../core/src/orchestra.js';
import type { ConductorProps } from '../features.js';
import { useClient } from '../hooks.js';
import { ToolSet } from './views.js';

export default function Tab({ orchestra }: ConductorProps) {
  const client = useClient();
  const [servers, setServers] = useState<string[]>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const { id, engine } = orchestra;
  useEffect(() => {
    let gone = false;
    void client.request('tools.list', { id }).then((result) => {
      if (gone) return;
      if (result.ok) setServers(result.data.servers);
      else setError(result.message);
    });
    return () => {
      gone = true;
    };
  }, [client, id]);
  const choose = async (tools: Orchestra['tools']) => {
    setBusy(true);
    const result = await client.request('tools.choose', { id, ...(tools ? { tools } : {}) });
    setError(result.ok ? undefined : result.message);
    setBusy(false);
  };
  if (engine === 'omp') return <p className="pane">omp dùng công cụ riêng của nó.</p>;
  return (
    <div className="pane">
      <ToolSet
        tools={orchestra.tools}
        {...(servers ? { servers } : {})}
        busy={busy}
        onChoose={(tools) => void choose(tools)}
      />
      {error && (
        <p className="err" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
