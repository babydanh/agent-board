/** What the conductors wait on the user for. */

import type { Orchestra, OrchestraAsk } from '../../../../core/src/orchestra.js';

export interface Need {
  orchestraId: string;
  /** Its project, then who waits. */
  who: string;
  ask: OrchestraAsk;
}

export function needsYou(conductors: readonly Orchestra[]): Need[] {
  const byId = new Map(conductors.map((one) => [one.id, one]));
  return conductors.flatMap((one) => {
    const project = one.role === 'worker' ? byId.get(one.parent ?? '')?.name : undefined;
    const name = [project, one.name].filter(Boolean).join(' › ');
    const own = one.ask ? [{ orchestraId: one.id, who: name, ask: one.ask }] : [];
    const jobs = one.jobs.flatMap((job) =>
      job.ask ? [{ orchestraId: one.id, who: `${name} › ${job.title}`, ask: job.ask }] : [],
    );
    return [...own, ...jobs];
  });
}
