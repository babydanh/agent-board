import { useEffect, useState } from 'react';

import type { OrchestraDesktop } from '../../../../core/src/orchestra.js';
import { useClient } from '../hooks.js';

/** What this computer offers; nothing until the server has said it. */
export function useDesktop() {
  const client = useClient();
  const [desktop, setDesktop] = useState<OrchestraDesktop>();
  useEffect(() => {
    let gone = false;
    void client.request('desktop.state', {}).then((result) => {
      if (!gone && result.ok) setDesktop(result.data);
    });
    return () => {
      gone = true;
    };
  }, [client]);
  return [desktop, setDesktop] as const;
}
