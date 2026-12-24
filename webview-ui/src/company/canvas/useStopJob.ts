import { useState } from 'react';

import type { OrchestraJob } from '../../../../core/src/orchestra.js';
import type { OrchestraClient } from '../../orchestra/client.js';

/** Sends the stop of one child and keeps why it did not go, until the child's state changes. */
export function useStopJob(client: OrchestraClient, id: string, job: OrchestraJob) {
  const [state, setState] = useState({ busy: false, error: '', at: job.state });
  const stop = async () => {
    setState({ busy: true, error: '', at: job.state });
    const result = await client.send({ type: 'stopJob', id, jobId: job.id });
    setState({ busy: false, error: result.ok ? '' : result.message, at: job.state });
  };
  return { busy: state.busy, error: state.at === job.state ? state.error : '', stop };
}
