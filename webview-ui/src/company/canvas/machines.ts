/** machines: how many children each machine has, and which wait for it. Pure. */

import type { Orchestra, OrchestraMachineSlot } from '../../../../core/src/orchestra.js';

export const HOME_NAME = 'Máy nhà';

export interface MachineRow {
  slot: OrchestraMachineSlot;
  running: number;
  /** Children that can be moved: they wait for room, or their machine says nothing. */
  waiting: { id: string; jobId: string; title: string; unknown?: true }[];
}

/** How the server starts the reason of a part whose machine says nothing. */
const UNKNOWN_REASON = 'Chưa rõ';
/** What the server adds to a part that waits for the user on a machine that went silent. */
const SILENT = 'máy đang im lặng';

export function machineRows(
  slots: readonly OrchestraMachineSlot[],
  orchestras: readonly Orchestra[],
): MachineRow[] {
  // Work handed to a project runs as its workers' jobs: those are counted.
  const projects = new Set(orchestras.filter((o) => o.role !== 'worker').map((o) => o.id));
  return slots.map((slot) => {
    const here = orchestras.flatMap((one) =>
      one.jobs
        .filter((job) => (job.machine ?? '') === slot.machine && !projects.has(job.to ?? ''))
        .map((job) => ({ id: one.id, job })),
    );
    return {
      slot,
      // Elsewhere, parts that share a branch share one session: it takes one place.
      running: new Set(
        here
          .filter(({ job }) => job.state === 'run' || job.state === 'ask')
          .map(({ id, job }) => (slot.machine && job.branch) || `${id} ${job.id}`),
      ).size,
      waiting: here
        .filter(({ job }) => job.machine !== undefined && (job.state === 'wait' || lost(job)))
        .map(({ id, job }) => ({
          id,
          jobId: job.id,
          title: job.title,
          ...(lost(job) ? { unknown: true as const } : {}),
        })),
    };
  });
}

function lost(job: Orchestra['jobs'][number]): boolean {
  if (job.state === 'ask') return job.reason?.endsWith(SILENT) ?? false;
  return job.state === 'run' && (job.reason?.startsWith(UNKNOWN_REASON) ?? false);
}

/** "2/3" while on; a machine switched off finishes what it has. */
export function loadOf(on: boolean, running: number, limit: number): string {
  if (on) return `${running}/${limit}`;
  return running ? `nốt ${running} việc` : 'tắt';
}
