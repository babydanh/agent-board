import { useEffect, useState } from 'react';

import type { OrchestraEngine, OrchestraRequests } from '../../../../core/src/orchestra.js';
import { useClient } from '../hooks.js';

type Reply = OrchestraRequests['accounts.list']['reply'];

/** `undefined` until the server said. */
export function useAccounts(engine: OrchestraEngine) {
  const client = useClient();
  const [list, setList] = useState<{ engine: OrchestraEngine; data: Reply }>();
  useEffect(() => {
    void client.request('accounts.list', { engine }).then((result) => {
      if (result.ok) setList({ engine, data: result.data });
    });
  }, [client, engine]);
  // The list of the engine before would offer what this one does not have.
  return list?.engine === engine ? list.data : undefined;
}
