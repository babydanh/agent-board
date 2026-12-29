/** What a press on a child's card asks of the server. */

import type { OrchestraJob } from '../../../../core/src/orchestra.js';
import type { OrchestraClient } from '../../orchestra/client.js';
import type { ChildAction } from './ChildCard.js';

type Sender = Pick<OrchestraClient, 'send' | 'request'>;

export function childRequest(
  client: Sender,
  id: string,
  job: OrchestraJob,
  action: ChildAction,
): Promise<{ ok: boolean; message?: string }> {
  const jobId = job.id;
  switch (action) {
    case 'stop':
      return client.send({ type: 'stopJob', id, jobId });
    case 'forget':
      return client.send({ type: 'forgetJob', id, jobId });
    case 'continue':
    case 'home':
      return client.send({
        type: 'continueJob',
        id,
        jobId,
        ...(action === 'home' ? { home: true } : {}),
      });
    case 'allow':
    case 'deny':
      // The question may be gone by now: then there is nothing left to answer.
      return job.ask === undefined
        ? Promise.resolve({ ok: true })
        : client.send({ type: 'answer', id, askId: job.ask.id, values: [action] });
    case 'push':
      return job.consent === undefined
        ? Promise.resolve({ ok: true })
        : client.request('route.allow', { id, jobId, branch: job.consent });
  }
}
