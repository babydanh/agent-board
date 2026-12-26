/** The repositories the tree can show. */

import { formatRelativeTime } from '../../ledger/ledgerFormat.js';
import { normalizeCheckoutPath } from '../../ledger/ledgerSelection.js';

export interface FileTreeRepo {
  path: string;
  name: string;
}

/** The head conductor runs in an empty folder of the app: it is no project. */
export function projectFolders(
  conductors: readonly { folder: string; role?: 'lead' | 'worker' }[],
): string[] {
  return conductors.filter((one) => one.role !== 'lead').map((one) => one.folder);
}

/** The scanned ones first, then folders of the Project and the conductors that no scan named. */
export function treeRepos(
  scanned: readonly FileTreeRepo[],
  folders: readonly string[],
): FileTreeRepo[] {
  const seen = new Set(scanned.map((repo) => normalizeCheckoutPath(repo.path)));
  const out = [...scanned];
  for (const path of folders) {
    const key = normalizeCheckoutPath(path);
    if (seen.has(key)) continue;
    seen.add(key);
    out.push({ path, name: path.split(/[\\/]/).filter(Boolean).at(-1) ?? path });
  }
  return out;
}

/** ", 23 giờ trước": when a conductor's children last started or ended; empty before the first. */
export function lastWorked(
  jobs: readonly { startedAt?: number; endedAt?: number }[],
  now: number,
): string {
  const last = Math.max(0, ...jobs.map((job) => job.endedAt ?? job.startedAt ?? 0));
  if (last === 0) return '';
  return `, ${formatRelativeTime(new Date(last).toISOString(), new Date(now).toISOString())}`;
}
