import { useEffect, useState } from 'react';

import type { OrchestraAccount, OrchestraEngine } from '../../../../core/src/orchestra.js';
import { useClient } from '../hooks.js';

/** `undefined` until the server said. */
export function useAccounts(engine: OrchestraEngine) {
  const client = useClient();
  const [list, setList] = useState<{ engine: OrchestraEngine; accounts: OrchestraAccount[] }>();
  useEffect(() => {
    void client.request('accounts.list', { engine }).then((result) => {
      if (result.ok) setList({ engine, accounts: result.data.accounts });
    });
  }, [client, engine]);
  // The list of the engine before would offer what this one does not have.
  return list?.engine === engine ? list.accounts : undefined;
}
