/**
 * LedgerTreeTab: one git tree per repo, drawn as a column of cards. The trunk (origin/main)
 * is the first card; each branch is a card whose fork leaves the trunk line. Conflicts are
 * red dashed runs through the right gutter. The model (ledgerTreeModel.ts) decides what each
 * card says; the geometry comes from ledgerTreeLayout.ts; this file draws them and reports
 * which element was picked.
 */

import {
  type RefObject,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react';

import { AGENT_ENGINES } from '../../../../core/src/agentEngines.js';
import type { LedgerView } from '../../../../core/src/messages.js';
import { AgentFace } from '../components/AgentFace.js';
import { CompanyButton } from '../components/CompanyButton.js';
import { Icon } from '../components/Icon.js';
import type { DotTone } from '../components/StatusDot.js';
import { Empty } from '../components/ui.js';
import type { IconName } from '../iconNames.js';
import { formatRelativeTime } from './ledgerFormat.js';
import type { NodeTone } from './ledgerHealth.js';
import { LedgerLegend } from './LedgerLegend.js';
import {
  filterManagerChips,
  type ManagerAction,
  type ManagerAgentKind,
  type ManagerChip,
  type ManagerDot,
  type PaneInput,
} from './ledgerManagers.js';
import type { BoardSessionIndex } from './ledgerMapping.js';
import {
  type ConflictRef,
  type LedgerSelection,
  normalizeCheckoutPath,
} from './ledgerSelection.js';
import {
  connectorGutter,
  layoutTree,
  planConflicts,
  sameBoxes,
  slotCountOf,
  type TreeBox,
  type TreeShape,
  TRUNK_GUTTER,
} from './ledgerTreeLayout.js';
import { buildRepoTree, type RepoTree, type TreeNode } from './ledgerTreeModel.js';
import { TONE_FILL, TONE_STROKE, TONE_TEXT } from './ledgerTreeStyle.js';

const ALL_CLEAR = '✓';
const DOT_TONE: Readonly<Record<ManagerDot, DotTone>> = {
  waiting: 'needs',
  active: 'working',
  idle: 'idle',
  ended: 'parked',
};

export interface LedgerTreeTabProps {
  view: LedgerView;
  selection: LedgerSelection | null;
  onSelect: (selection: LedgerSelection) => void;
  boardSessions: BoardSessionIndex;
  panes: readonly PaneInput[];
  onOpenBoardSession: (boardKey: string) => void;
  onOpenHerdr: (paneId: string) => void;
  onOpenSleeping: (paneId: string) => void;
  /** Phone layout: drops the conflict labels, which would not fit beside the cards. */
  phone: boolean;
}

const REASON_ICON: Readonly<Record<string, IconName>> = {
  conflict: 'alert-triangle',
  behind: 'refresh',
  unpushed: 'arrow-up',
  dirty: 'pencil',
};

function isBranchSelected(
  selection: LedgerSelection | null,
  repo: string,
  node: TreeNode,
): boolean {
  if (selection?.kind !== 'branch' || node.worktree === null) return false;
  return (
    selection.repo === repo &&
    normalizeCheckoutPath(selection.path) === normalizeCheckoutPath(node.worktree.path)
  );
}

function isConflictSelected(
  selection: LedgerSelection | null,
  repo: string,
  ref: ConflictRef,
): boolean {
  if (selection?.kind !== 'conflict' || selection.repo !== repo) return false;
  if (ref.kind === 'pair') {
    return selection.ref.kind === 'pair' && selection.ref.a === ref.a && selection.ref.b === ref.b;
  }
  return selection.ref.kind === 'main' && selection.ref.lane === ref.lane;
}

export function LedgerTreeTab(props: LedgerTreeTabProps) {
  const { view, boardSessions, panes, selection, onSelect } = props;
  const [agentKind, setAgentKind] = useState<ManagerAgentKind | 'all'>('all');
  const [expandedRepos, setExpandedRepos] = useState<ReadonlySet<string>>(() => new Set());
  const trees = useMemo(
    () =>
      view.repos.map((repo) =>
        buildRepoTree(
          repo,
          view.overlaps.find((scan) => scan.repo === repo.repo) ?? null,
          {
            sessions: view.sessions,
            pending: view.pending,
            panes,
            boardSessions,
            generatedAt: view.generatedAt,
          },
          expandedRepos.has(repo.repo),
        ),
      ),
    [view, panes, boardSessions, expandedRepos],
  );

  if (view.repos.length === 0) {
    return <Empty title="Chưa có repo nào được quét." />;
  }

  const toggleFolded = (repo: string) => {
    setExpandedRepos((current) => {
      const next = new Set(current);
      if (next.has(repo)) next.delete(repo);
      else next.add(repo);
      return next;
    });
  };

  const openManager = (action: ManagerAction) => {
    switch (action.kind) {
      case 'board':
        props.onOpenBoardSession(action.boardKey);
        return;
      case 'session':
        onSelect({ kind: 'session', sessionId: action.sessionId });
        return;
      case 'herdr':
        props.onOpenHerdr(action.paneId);
        return;
      case 'sleeping':
        props.onOpenSleeping(action.paneId);
    }
  };

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-start gap-2">
        <label className="flex items-center gap-2 text-xs text-text-muted">
          Công cụ
          <select
            aria-label="Lọc theo công cụ"
            value={agentKind}
            onChange={(event) => setAgentKind(event.target.value as ManagerAgentKind | 'all')}
            className="ui-input !w-auto"
          >
            <option value="all">Tất cả</option>
            {AGENT_ENGINES.map((engine) => (
              <option key={engine.id} value={engine.id}>
                {engine.label}
              </option>
            ))}
            <option value="sub">sub</option>
            <option value="herdr">herdr</option>
            <option value="board">board</option>
          </select>
        </label>
        <LedgerLegend />
      </div>
      {trees.map((tree) => (
        <RepoTreeSection
          key={tree.repo}
          tree={tree}
          generatedAt={view.generatedAt}
          selection={selection}
          phone={props.phone}
          expanded={expandedRepos.has(tree.repo)}
          onToggleFolded={() => toggleFolded(tree.repo)}
          onSelect={onSelect}
          agentKind={agentKind}
          onOpenManager={openManager}
        />
      ))}
    </div>
  );
}

interface RepoTreeSectionProps {
  tree: RepoTree;
  generatedAt: string;
  selection: LedgerSelection | null;
  phone: boolean;
  expanded: boolean;
  onToggleFolded: () => void;
  onSelect: (selection: LedgerSelection) => void;
  agentKind: ManagerAgentKind | 'all';
  onOpenManager: (action: ManagerAction) => void;
}

function RepoTreeSection({
  tree,
  generatedAt,
  selection,
  phone,
  expanded,
  onToggleFolded,
  onSelect,
  agentKind,
  onOpenManager,
}: RepoTreeSectionProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const boxes = useTreeBoxes(containerRef);
  const planned = useMemo(
    () =>
      planConflicts(
        tree.nodes.map((node) => node.id),
        tree.conflicts,
      ),
    [tree],
  );
  const withLabels = !phone;
  const gutter = connectorGutter(slotCountOf(planned), withLabels);
  const trunkId = tree.nodes[0]?.id ?? null;
  const shape = useMemo(() => layoutTree(boxes, planned, trunkId), [boxes, planned, trunkId]);
  const toneById = new Map(tree.nodes.map((node) => [node.id, node.health.tone] as const));

  return (
    <section aria-label={`Cây của ${tree.name}`} className="ui-group">
      <header className="ui-group-head flex-wrap">
        <h3 className="ui-group-title">{tree.name}</h3>
        <p className="text-xs text-text-muted">{tree.summary}</p>
      </header>
      <div
        ref={containerRef}
        className="relative flex flex-col gap-1.5"
        style={{ paddingLeft: TRUNK_GUTTER, paddingRight: gutter }}
      >
        <TreeLines shape={shape} toneById={toneById} />
        {tree.nodes.map((node) => (
          <TreeCard
            key={node.id}
            node={node}
            repo={tree.repo}
            generatedAt={generatedAt}
            selected={isBranchSelected(selection, tree.repo, node)}
            onSelect={onSelect}
            agentKind={agentKind}
            onOpenManager={onOpenManager}
          />
        ))}
        {withLabels &&
          shape.runs.map((run) => {
            const selected = isConflictSelected(selection, tree.repo, run.edge.ref);
            return (
              <button
                key={run.edge.id}
                type="button"
                aria-pressed={selected}
                onClick={() => onSelect({ kind: 'conflict', repo: tree.repo, ref: run.edge.ref })}
                className={`absolute -translate-y-1/2 cursor-pointer rounded-lg px-1.5 py-0.5 text-xs whitespace-nowrap text-danger hover:bg-danger/25 ${selected ? 'bg-danger/25' : 'bg-danger/15'}`}
                style={{ left: run.labelAt.x, top: run.labelAt.y }}
              >
                {`${run.edge.files} tệp xung đột`}
              </button>
            );
          })}
      </div>
      {tree.foldedCount > 0 && (
        <CompanyButton
          type="button"
          size="sm"
          aria-expanded={expanded}
          onClick={onToggleFolded}
          className="self-start"
        >
          {expanded
            ? `Ẩn ${tree.foldedCount} nhánh đã gộp`
            : `Hiện ${tree.foldedCount} nhánh đã gộp`}
        </CompanyButton>
      )}
    </section>
  );
}

/** The trunk line, the forks that leave it, and the conflict runs, drawn behind the cards. */
function TreeLines({
  shape,
  toneById,
}: {
  shape: TreeShape;
  toneById: ReadonlyMap<string, NodeTone>;
}) {
  return (
    <svg
      aria-hidden="true"
      focusable="false"
      className="pointer-events-none absolute inset-0 size-full overflow-visible"
    >
      {shape.trunkPath !== null && (
        <path d={shape.trunkPath} fill="none" stroke="var(--color-text-muted)" strokeWidth={2} />
      )}
      {shape.forks.map((fork) => {
        const tone = toneById.get(fork.id) ?? 'ok';
        return (
          <g key={fork.id}>
            <path d={fork.path} fill="none" strokeWidth={1.5} className={TONE_STROKE[tone]} />
            <circle cx={fork.dot.x} cy={fork.dot.y} r={3.5} className={TONE_FILL[tone]} />
          </g>
        );
      })}
      {shape.trunkDot !== null && (
        <circle
          cx={shape.trunkDot.x}
          cy={shape.trunkDot.y}
          r={5}
          fill="var(--color-raised)"
          stroke="var(--color-text-muted)"
          strokeWidth={2}
        />
      )}
      {shape.runs.map((run) => (
        <path
          key={run.edge.id}
          d={run.path}
          fill="none"
          strokeWidth={1.5}
          strokeDasharray="5 4"
          className="stroke-danger"
        />
      ))}
    </svg>
  );
}

interface TreeCardProps {
  node: TreeNode;
  repo: string;
  generatedAt: string;
  selected: boolean;
  onSelect: (selection: LedgerSelection) => void;
  agentKind: ManagerAgentKind | 'all';
  onOpenManager: (action: ManagerAction) => void;
}

function TreeCard({
  node,
  repo,
  generatedAt,
  selected,
  agentKind,
  onSelect,
  onOpenManager,
}: TreeCardProps) {
  const { worktree, health, managers } = node;
  const visibleManagers = filterManagerChips(managers, agentKind);
  const title = worktree === null ? 'origin/main' : (worktree.branch ?? `HEAD ${worktree.head}`);
  const subtitle =
    worktree === null
      ? 'Máy này chưa có checkout chính của repo'
      : worktree.lastCommitSubject === ''
        ? 'Chưa có commit'
        : worktree.lastCommitSubject;
  const conflictCount = health.reasons.filter((reason) => reason.key === 'conflict').length;
  const firstConflict = health.reasons.findIndex((reason) => reason.key === 'conflict');

  return (
    <article data-tree-node={node.id} data-selected={selected} className="ledger-card">
      {worktree !== null && (
        <button
          type="button"
          aria-pressed={selected}
          aria-label={`Chi tiết nhánh ${title}`}
          onClick={() => onSelect({ kind: 'branch', repo, path: worktree.path })}
          className="ledger-card-press"
        />
      )}
      <div className="pointer-events-none relative flex flex-wrap items-center gap-x-3 gap-y-1">
        <div className="flex min-w-0 flex-[1_1_16rem] items-center gap-2">
          <Icon name="git-branch" className={TONE_TEXT[health.tone]} />
          <h4 className="ui-name max-w-[60%] shrink-0 font-mono" title={title}>
            {title}
          </h4>
          <p className="ui-meta min-w-0 flex-1" title={subtitle}>
            {subtitle}
          </p>
          {worktree !== null && worktree.lastCommitAt !== null && (
            <span className="ui-count shrink-0">
              {formatRelativeTime(worktree.lastCommitAt, generatedAt)}
            </span>
          )}
        </div>
        <div className="flex min-w-0 flex-wrap items-center gap-1">
          {worktree === null ? (
            <span className="text-xs text-text-muted">Không có việc để làm trên máy này.</span>
          ) : health.reasons.length === 0 ? (
            <span
              className={`flex items-center gap-1 text-xs ${TONE_TEXT.ok}`}
              title="Không có việc cần làm"
            >
              {ALL_CLEAR}
            </span>
          ) : (
            health.reasons.map((item, index) => {
              const label =
                item.key === 'conflict'
                  ? conflictCount
                  : item.key === 'behind'
                    ? worktree.behind
                    : item.key === 'unpushed'
                      ? (worktree.unpushed ?? worktree.ahead)
                      : item.key === 'dirty'
                        ? worktree.dirtyCount
                        : item.key === 'merged'
                          ? ''
                          : null;
              if (label === null || (item.key === 'conflict' && index !== firstConflict))
                return null;
              return (
                <span
                  key={`${item.key}-${index}`}
                  title={
                    item.key === 'conflict'
                      ? health.reasons
                          .filter((reason) => reason.key === 'conflict')
                          .map((reason) => reason.text)
                          .join('\n')
                      : item.text
                  }
                  aria-label={
                    item.key === 'conflict'
                      ? health.reasons
                          .filter((reason) => reason.key === 'conflict')
                          .map((reason) => reason.text)
                          .join('\n')
                      : item.text
                  }
                  className={`ui-chip !bg-panel tabular-nums ${TONE_TEXT[item.tone]}`}
                >
                  <Icon name={REASON_ICON[item.key] ?? 'check'} />
                  {label}
                </span>
              );
            })
          )}
          {visibleManagers.map((chip) => (
            <ManagerChipButton key={chip.key} chip={chip} onOpen={onOpenManager} />
          ))}
        </div>
      </div>
    </article>
  );
}

function ManagerChipButton({
  chip,
  onOpen,
}: {
  chip: ManagerChip;
  onOpen: (action: ManagerAction) => void;
}) {
  const { action } = chip;
  const faceId =
    action.kind === 'board'
      ? action.boardKey
      : action.kind === 'session'
        ? action.sessionId
        : action.paneId;
  return (
    <button
      type="button"
      aria-label={`${chip.label}: ${chip.state}`}
      title={`${chip.label}: ${chip.state}`}
      onClick={() => onOpen(chip.action)}
      className="ui-chip pointer-events-auto !bg-panel text-left"
    >
      <AgentFace id={faceId} tone={DOT_TONE[chip.dot]} size="sm" />
      <span className="max-w-36 truncate text-text">{chip.label}</span>
      <span className="text-text-muted">{chip.agentKind}</span>
      <span className="text-text-muted">{chip.age ?? chip.state}</span>
    </button>
  );
}

/**
 * The cards' boxes in the container's own coordinates. Re-measured after every render (a
 * no-op when nothing moved) and whenever the container resizes.
 */
function useTreeBoxes(containerRef: RefObject<HTMLDivElement | null>): readonly TreeBox[] {
  const [boxes, setBoxes] = useState<readonly TreeBox[]>([]);
  const measure = useCallback(() => {
    const container = containerRef.current;
    if (container === null) return;
    const origin = container.getBoundingClientRect();
    const next = Array.from(
      container.querySelectorAll<HTMLElement>('[data-tree-node]'),
      (card): TreeBox => {
        const rect = card.getBoundingClientRect();
        return {
          id: card.dataset.treeNode ?? '',
          top: rect.top - origin.top,
          height: rect.height,
          left: rect.left - origin.left,
          width: rect.width,
        };
      },
    );
    setBoxes((previous) => (sameBoxes(previous, next) ? previous : next));
  }, [containerRef]);

  useLayoutEffect(() => {
    measure();
  });

  useEffect(() => {
    const container = containerRef.current;
    if (container === null) return undefined;
    const observer = new ResizeObserver(() => measure());
    observer.observe(container);
    return () => observer.disconnect();
  }, [containerRef, measure]);

  return boxes;
}
