/** machines: how many children each machine has, and which wait for it. Pure. */

import type { Orchestra, OrchestraMachineSlot } from '../../../../core/src/orchestra.js';

export const HOME_NAME = 'Máy nhà';

export interface MachineRow {
  slot: OrchestraMachineSlot;
  running: number;
  /** Children that wait for a machine elsewhere to have room. */
  waiting: { id: string; jobId: string; title: string }[];
}

export function machineRows(
  slots: readonly OrchestraMachineSlot[],
  orchestras: readonly Orchestra[],
): MachineRow[] {
  return slots.map((slot) => {
    const here = orchestras.flatMap((one) =>
      one.jobs
        .filter((job) => (job.machine ?? '') === slot.machine)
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
        .filter(({ job }) => job.state === 'wait' && job.machine !== undefined)
        .map(({ id, job }) => ({ id, jobId: job.id, title: job.title })),
    };
  });
}

/** "2/3" while on; a machine switched off finishes what it has. */
export function loadOf(on: boolean, running: number, limit: number): string {
  if (on) return `${running}/${limit}`;
  return running ? `nốt ${running} việc` : 'tắt';
}
