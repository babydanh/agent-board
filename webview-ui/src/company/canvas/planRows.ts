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

/** What the user chose for the parts of a plan, by job; what is left out is up to the app. */
export interface PlanChoices {
  machines: Record<string, string>;
  models: Record<string, string>;
}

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

/** What a preview was asked about; a new key asks again. The line's state is part of it: an ask
 *  lost with the line is made again when the line is back. */
export function previewKey(
  plan: { planId: string; parts: readonly { jobId: string }[] },
  where: string,
  connection: string,
): string {
  return `${plan.planId} ${plan.parts.map((part) => part.jobId).join()} ${where} ${connection}`;
}

/** Whether a preview is of the plan on screen, part for part: only then may a press cover it. */
export function covers(
  preview: { planId: string; groups: readonly { jobIds: readonly string[] }[] },
  plan: { planId: string; parts: readonly { jobId: string }[] },
): boolean {
  const listed = preview.groups.flatMap((group) => group.jobIds);
  return (
    preview.planId === plan.planId &&
    listed.length === plan.parts.length &&
    plan.parts.every((part) => listed.includes(part.jobId))
  );
}
