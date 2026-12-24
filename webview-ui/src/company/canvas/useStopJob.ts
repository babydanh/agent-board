import { useState } from 'react';

import type { OrchestraClient } from '../../orchestra/client.js';

/** Sends the stop of one child and keeps why it did not go. */
export function useStopJob(client: OrchestraClient, id: string, jobId: string) {
  const [state, setState] = useState({ busy: false, error: '' });
  const stop = async () => {
    setState({ busy: true, error: '' });
    const result = await client.send({ type: 'stopJob', id, jobId });
    setState({ busy: false, error: result.ok ? '' : result.message });
  };
  return { ...state, stop };
}
