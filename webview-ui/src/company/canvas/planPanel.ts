/** planPanel: what a press of the waiting plan sends and says. Pure. */

import type { OrchestraRoutePreview } from '../../../../core/src/orchestra.js';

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
