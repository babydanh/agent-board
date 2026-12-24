/** wallCards: which children the page of all children shows, in what order. Pure. */

import type { Orchestra, OrchestraJob } from '../../../../core/src/orchestra.js';
import { draftKey } from '../../orchestra/client.js';

export interface WallCard {
  key: string;
  conductor: Orchestra;
  job: OrchestraJob;
}

const RANK: Readonly<Record<OrchestraJob['state'], number>> = {
  run: 0,
  ask: 0,
  wait: 1,
  done: 2,
  failed: 2,
  stopped: 2,
};

export const isActive = (job: OrchestraJob) => RANK[job.state] < RANK.done;

/** `tab` is one conductor's id, or null for all of them. */
export function wallCards(
  orchestras: readonly Orchestra[],
  tab: string | null,
  runningOnly: boolean,
): WallCard[] {
  return orchestras
    .filter((conductor) => tab === null || conductor.id === tab)
    .flatMap((conductor) =>
      conductor.jobs.map((job) => ({ key: draftKey(conductor.id, job.id), conductor, job })),
    )
    .filter(({ job }) => !runningOnly || RANK[job.state] === 0)
    .sort(
      (a, b) =>
        RANK[a.job.state] - RANK[b.job.state] || (b.job.endedAt ?? 0) - (a.job.endedAt ?? 0),
    );
}
