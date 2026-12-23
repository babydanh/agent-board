/**
 * conductorCards: the conductors' jobs as cards of the Board's own lanes, so the kanban is one
 * board with one set of columns. Pure and DOM-free.
 */

import type { Orchestra, OrchestraAsk, OrchestraJob } from '../../../../core/src/orchestra.js';
import type { CompanyLaneId } from '../constants.js';

export interface ConductorCard {
  key: string;
  lane: CompanyLaneId;
  conductor: Orchestra;
  /** Absent when the conductor itself asks. */
  job?: OrchestraJob;
  ask?: OrchestraAsk;
}

const JOB_LANE: Readonly<Record<OrchestraJob['state'], CompanyLaneId>> = {
  wait: 'ready',
  run: 'running',
  ask: 'needs_input',
  done: 'done',
  failed: 'failed',
  stopped: 'failed',
};

export const conductorCards = (conductors: readonly Orchestra[]): ConductorCard[] =>
  conductors.flatMap((conductor): ConductorCard[] => [
    ...(conductor.ask === undefined
      ? []
      : [
          {
            key: `ask:${conductor.id}`,
            lane: 'needs_input' as const,
            conductor,
            ask: conductor.ask,
          },
        ]),
    ...conductor.jobs.map((job) => ({
      key: `job:${conductor.id}:${job.id}`,
      lane: JOB_LANE[job.state],
      conductor,
      job,
      ...(job.ask === undefined ? {} : { ask: job.ask }),
    })),
  ]);
