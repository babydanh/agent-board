/** The tree itself: trunk, wires, a label per branch and a leaf per changed file. */

import { useMemo } from 'react';

import type {
  OrchestraGraph,
  OrchestraTreeBranch,
  OrchestraTreeFile,
} from '../../../../../core/src/orchestra.js';
import { normalizeCheckoutPath } from '../../ledger/ledgerSelection.js';
import { layoutFileTree, type TreeRow } from './treeLayout.js';

interface Props {
  graph: OrchestraGraph;
  width: number;
  /** Who works in each worktree, by its path. */
  sessions: Readonly<Record<string, readonly string[]>>;
  onBranch: (branch: OrchestraTreeBranch) => void;
  onFile: (branch: OrchestraTreeBranch, file: OrchestraTreeFile) => void;
}

const kind = (file: OrchestraTreeFile) =>
  file.removed === 0 ? 'add' : file.added === 0 ? 'del' : 'mod';

function facts({ branch, hidden }: TreeRow, who: readonly string[]): string {
  const files = branch.files.length + branch.more;
  return [
    branch.merged ? 'đã gộp' : `${files} file`,
    branch.ahead > 0 ? `↑${branch.ahead}` : '',
    branch.behind > 0 ? `↓${branch.behind}` : '',
    hidden > 0 ? `+${hidden} chưa vẽ` : '',
    branch.worktree ? '⌂' : '',
    ...who,
  ]
    .filter(Boolean)
    .join(' · ');
}

export function TreeDrawing({ graph, width, sessions, onBranch, onFile }: Props) {
  const tree = useMemo(() => layoutFileTree(graph, width), [graph, width]);
  // git and the ledger may spell one folder with other slashes or letter case.
  const who = useMemo(
    () =>
      new Map(
        Object.entries(sessions).map(([path, names]) => [normalizeCheckoutPath(path), names]),
      ),
    [sessions],
  );
  return (
    <>
      <div className="cv-tree" style={{ width, height: tree.height }}>
        <svg width={width} height={tree.height} aria-hidden="true">
          <line x1={tree.trunkX} y1={0} x2={tree.trunkX} y2={tree.height} className="trunk" />
          {tree.rows.map((row) => (
            <path key={row.branch.name} d={row.wire} />
          ))}
        </svg>
        {tree.rows.map((row) => (
          <div key={row.branch.name}>
            <button
              type="button"
              className={`branch ${row.side}`}
              style={{ left: row.label.x, top: row.label.y, width: row.label.width }}
              title={row.branch.worktree ?? row.branch.name}
              onClick={() => onBranch(row.branch)}
            >
              <b>{row.branch.name}</b>
              <small>
                {facts(row, who.get(normalizeCheckoutPath(row.branch.worktree ?? '')) ?? [])}
              </small>
            </button>
            {row.leaves.map(({ file, x, y }) => (
              <button
                key={file.path}
                type="button"
                className={`leaf ${kind(file)}${file.uncommitted ? ' open' : ''}`}
                style={{ left: x, top: y }}
                title={file.path}
                aria-label={`${file.path}, +${file.added} −${file.removed}${file.uncommitted ? ', chưa commit' : ''}`}
                onClick={() => onFile(row.branch, file)}
              />
            ))}
          </div>
        ))}
      </div>
      {graph.more > 0 && <p className="cv-tree-more">{graph.more} nhánh chưa vẽ</p>}
    </>
  );
}
