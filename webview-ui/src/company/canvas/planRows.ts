/** planPanel: what a press of the waiting plan sends and says. Pure. */

import type { Orchestra, OrchestraRoutePreview } from '../../../../core/src/orchestra.js';

/** Why each part of one waiting plan would go where it goes. */
export interface PlanReasons {
  planId: string;
  of: Record<string, string>;
}

export const reasonsOf = (preview: OrchestraRoutePreview): PlanReasons => ({
  planId: preview.planId,
  of: Object.fromEntries(
    preview.groups.flatMap((group) => group.jobIds.map((id) => [id, group.reason])),
  ),
});

/** The waiting plan's cards say where each part would go, before the press. */
export function withReasons(
  orchestras: readonly Orchestra[],
  why: PlanReasons | null,
): readonly Orchestra[] {
  if (why === null) return orchestras;
  return orchestras.map((one) => {
    if (one.plan?.planId !== why.planId) return one;
    const jobs = one.jobs.map((job) => ({ ...job, reason: job.reason ?? why.of[job.id] }));
    return { ...one, jobs };
  });
}

/** Every part with the machine it was shown on; '' is this computer. */
export const pressedMachines = (preview: OrchestraRoutePreview): Record<string, string> =>
  Object.fromEntries(
    preview.groups.flatMap((group) => group.jobIds.map((job) => [job, group.machine ?? ''])),
  );

export function pushLine({ groups }: OrchestraRoutePreview): string {
  const branches = groups.flatMap((group) =>
    [group.branch, group.back].filter((branch) => branch !== undefined),
  );
  return branches.length === 0
    ? 'Không đẩy gì ra ngoài máy này.'
    : `Chạy sẽ đẩy ${branches.length} nhánh: ${branches.join(', ')}. Không đụng main.`;
}
