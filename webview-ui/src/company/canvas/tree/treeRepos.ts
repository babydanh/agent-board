/** The repositories the tree can show. */

import { normalizeCheckoutPath } from '../../ledger/ledgerSelection.js';

export interface FileTreeRepo {
  path: string;
  name: string;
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
