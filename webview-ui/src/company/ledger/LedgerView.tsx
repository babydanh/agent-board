/**
 * LedgerView: the "Cây git" board for the company. It shows each repo's git tree and the
 * session timeline, with a detail panel for the current selection. Phone layouts show
 * the detail and the side panels as full-screen sheets instead of a side column.
 */

import './ledger.css';

import { type ReactNode, useEffect, useMemo, useState } from 'react';

import type { LedgerView as LedgerViewData } from '../../../../core/src/messages.js';
import type { OrchestraClient } from '../../orchestra/client.js';
import { FileTree } from '../canvas/tree/FileTree.js';
import { Chip, IconButton, Note, Tabs } from '../components/ui.js';
import type { FolderFocusInput } from '../folderView.js';
import { useLayoutMode } from '../useLayoutMode.js';
import { ledgerStore } from './ledgerClient.js';
import { LedgerCoordinationTab } from './LedgerCoordinationTab.js';
import { LedgerDetailPanel } from './LedgerDetailPanel.js';
import { LedgerFaces } from './LedgerFace.js';
import { databaseLabel, formatClock, parseLedgerTimestamp } from './ledgerFormat.js';
import { type PaneInput } from './ledgerManagers.js';
import { managersByCheckout } from './ledgerManagers.js';
import type { BoardSessionIndex } from './ledgerMapping.js';
import { LedgerOverviewTab } from './LedgerOverviewTab.js';
import { type LedgerFolder, scopeLedgerToFolders, scopeLedgerView } from './ledgerScope.js';
import { type LedgerSelection, resolveSelection } from './ledgerSelection.js';
import { normalizeCheckoutPath } from './ledgerSelection.js';
import { LedgerSidePanels } from './LedgerSidePanels.js';
import { type LedgerState, useLedgerState } from './ledgerStore.js';
import { LedgerTimelineTab } from './LedgerTimelineTab.js';
import { LedgerToolUsageTab } from './LedgerToolUsageTab.js';
import { LedgerTreeTab } from './LedgerTreeTab.js';

type LedgerTab = 'tree' | 'overview' | 'graph' | 'timeline' | 'coordination' | 'toolUsage';

const TABS: readonly LedgerTab[] = [
  'tree',
  'overview',
  'graph',
  'timeline',
  'coordination',
  'toolUsage',
];
const TAB_LABELS: Record<LedgerTab, string> = {
  tree: 'Cây',
  overview: 'Tổng quan',
  graph: 'Đồ thị nhánh',
  timeline: 'Dòng thời gian',
  coordination: 'Phối hợp',
  toolUsage: 'Thống kê tool',
};

/** Which folders the view shows: every Project folder, the whole machine, or one folder's path. */
type FolderScope = 'project' | 'all' | (string & {});
const SCOPE_KEY = 'company.ledger.scope.v1';

function readScope(): FolderScope {
  try {
    return window.localStorage.getItem(SCOPE_KEY) ?? 'project';
  } catch {
    return 'project';
  }
}

export interface LedgerViewProps {
  /** The board's sessions, to link a ledger session to its drawer, with their labels. */
  boardSessions: BoardSessionIndex;
  onOpenBoardSession: (sessionId: string) => void;
  /** Herdr panes, live and asleep, listed as managers of a checkout. */
  panes: readonly PaneInput[];
  onOpenHerdr: (paneId: string) => void;
  onOpenSleeping: (paneId: string) => void;
  onClose: () => void;
  onCompare: (repo: string, branch: string) => void;
  /** The folder rules' input: the Cây git view shows only the repos and folders in view. */
  focus: FolderFocusInput;
  /** The Project tree's folders: the chips above the tabs narrow the view to them. */
  folders: readonly LedgerFolder[];
  /** Reads the tree from git; only the conductors' server has it. */
  orchestra?: OrchestraClient;
}

export function LedgerView({
  boardSessions,
  focus,
  folders,
  onOpenBoardSession,
  panes,
  onOpenHerdr,
  onOpenSleeping,
  onClose,
  onCompare,
  orchestra,
}: LedgerViewProps) {
  const ledger = useLedgerState(ledgerStore);
  const phone = useLayoutMode() === 'phone';
  const [tab, setTab] = useState<LedgerTab>(orchestra ? 'tree' : 'overview');
  const [selection, setSelection] = useState<LedgerSelection | null>(null);
  const [infoOpen, setInfoOpen] = useState(false);
  const [scope, setScope] = useState<FolderScope>(readScope);
  // A remembered folder that left the Project falls back to every Project folder.
  const activeScope =
    scope === 'project' || scope === 'all' || folders.some((folder) => folder.path === scope)
      ? scope
      : 'project';
  const roots = useMemo(
    () =>
      activeScope === 'all' || folders.length === 0
        ? null
        : activeScope === 'project'
          ? folders.map((folder) => folder.path)
          : [activeScope],
    [activeScope, folders],
  );
  // "Cả máy" means every repo: the board's folder mode does not narrow it either.
  const view = useMemo(
    () =>
      ledger.view === null
        ? null
        : activeScope === 'all'
          ? ledger.view
          : scopeLedgerToFolders(scopeLedgerView(ledger.view, focus), roots),
    [ledger.view, focus, roots, activeScope],
  );
  function chooseScope(next: FolderScope): void {
    setScope(next);
    try {
      window.localStorage.setItem(SCOPE_KEY, next);
    } catch {
      // Storage is optional in embedded and restricted browser contexts.
    }
  }
  const resolved = view === null || selection === null ? null : resolveSelection(view, selection);
  const onTree = tab === 'tree' && orchestra !== undefined && view !== null;
  const sheetOpen = (phone || onTree) && (resolved !== null || infoOpen);
  const generatedMs = view === null ? null : parseLedgerTimestamp(view.generatedAt);

  // Asked again after each reconnect; the first request of a connection is also the probe.
  useEffect(() => {
    ledgerStore.requestView();
  }, [ledger.connection]);

  useEffect(() => {
    if (!sheetOpen) return undefined;
    function closeOnEscape(event: KeyboardEvent): void {
      if (event.key !== 'Escape') return;
      if (infoOpen) setInfoOpen(false);
      else setSelection(null);
    }
    window.addEventListener('keydown', closeOnEscape);
    return () => window.removeEventListener('keydown', closeOnEscape);
  }, [sheetOpen, infoOpen]);

  function choose(next: LedgerSelection): void {
    setSelection(next);
    setInfoOpen(false);
  }

  // The tree has the page to itself; everything else is behind its menu.
  const bad = view !== null && view.database.state !== 'ok';
  const scopes = folders.length > 0 && (
    <div
      role="group"
      aria-label="Thư mục"
      className="flex max-w-full gap-1 overflow-x-auto md:flex-wrap"
    >
      <ScopeChip
        label="Trong Project"
        title="Mọi thư mục trong cây Project"
        active={activeScope === 'project'}
        onClick={() => chooseScope('project')}
      />
      {folders.map((folder) => (
        <ScopeChip
          key={folder.path}
          label={folder.name}
          title={folder.path}
          active={activeScope === folder.path}
          onClick={() => chooseScope(folder.path)}
        />
      ))}
      <ScopeChip
        label="Cả máy"
        title="Mọi repo trên máy, kể cả repo ngoài Project"
        active={activeScope === 'all'}
        onClick={() => chooseScope('all')}
      />
    </div>
  );
  const treeMenu = (
    <details className="cv-tree-menu">
      <summary aria-label="Thêm của cây git" data-bad={bad}>
        ⋯
      </summary>
      <div>
        {bad && <p role="alert">{databaseLabel(view.database)}</p>}
        {TABS.filter((item) => item !== 'tree').map((item) => (
          <button key={item} type="button" onClick={() => setTab(item)}>
            {TAB_LABELS[item]}
          </button>
        ))}
        <button type="button" onClick={() => setInfoOpen(true)}>
          Sổ việc
        </button>
        {scopes}
        <button type="button" onClick={() => ledgerStore.requestView()}>
          Làm mới
        </button>
        <button type="button" onClick={onClose}>
          Đóng cây git
        </button>
      </div>
    </details>
  );

  return (
    <LedgerFaces boardSessions={boardSessions}>
      <section aria-label="Cây git" className="ui-page overflow-hidden">
        <header className="ui-page-head !px-3 md:!px-4" hidden={onTree}>
          <h2 className="ui-title">Cây git</h2>
          {view !== null && view.database.state !== 'ok' && (
            <Chip tone="bad">{databaseLabel(view.database)}</Chip>
          )}
          {generatedMs !== null && view !== null && (
            <span className="ui-count" title={databaseLabel(view.database)}>
              Cập nhật lúc {formatClock(generatedMs)}
            </span>
          )}
          <div className="ui-page-actions">
            <IconButton icon="refresh" label="Làm mới" onClick={() => ledgerStore.requestView()} />
            {phone && view !== null && (
              <IconButton
                icon="info"
                label="Thông tin"
                aria-pressed={infoOpen}
                onClick={() => {
                  setSelection(null);
                  setInfoOpen((open) => !open);
                }}
              />
            )}
            <IconButton icon="close" label="Đóng cây git" onClick={onClose} />
          </div>
          {view !== null && view.database.state !== 'ok' && view.database.error !== undefined && (
            <p role="alert" className="w-full text-xs text-danger">
              {view.database.error}
            </p>
          )}
        </header>

        {view === null ? (
          <div className="px-3 md:px-4">
            <Note tone={ledger.viewError !== null ? 'bad' : 'plain'}>{bodyMessage(ledger)}</Note>
          </div>
        ) : (
          <div className="relative flex min-h-0 flex-1 overflow-hidden">
            <div className="flex min-h-0 min-w-0 flex-1 flex-col">
              {!onTree && (
                <div className="flex flex-col items-start gap-2 px-3 pb-2 md:px-4">
                  <Tabs
                    label="Chế độ xem"
                    items={TABS.filter((item) => item !== 'tree' || orchestra).map((item) => ({
                      id: item,
                      label: TAB_LABELS[item],
                    }))}
                    active={tab}
                    onPick={setTab}
                  />
                  {scopes}
                </div>
              )}
              <div
                role="tabpanel"
                className={
                  onTree
                    ? 'flex min-h-0 flex-1 flex-col'
                    : 'min-h-0 flex-1 overflow-auto px-3 pb-3 md:px-4'
                }
              >
                {tab === 'tree' && orchestra ? (
                  <FileTree
                    client={orchestra}
                    repos={view.repos.map((repo) => ({ path: repo.repo, name: repo.name }))}
                    folders={folders.map((folder) => folder.path)}
                    sessions={worktreeSessions(view, panes, boardSessions)}
                    onBranch={(repo, path) => choose({ kind: 'branch', repo, path })}
                    menu={treeMenu}
                  />
                ) : tab === 'overview' ? (
                  <LedgerOverviewTab
                    view={view}
                    ledger={ledger}
                    boardSessions={boardSessions}
                    onSelect={choose}
                    onCompare={onCompare}
                  />
                ) : tab === 'graph' ? (
                  <LedgerTreeTab
                    view={view}
                    selection={selection}
                    onSelect={choose}
                    boardSessions={boardSessions}
                    panes={panes}
                    onOpenBoardSession={onOpenBoardSession}
                    onOpenHerdr={onOpenHerdr}
                    onOpenSleeping={onOpenSleeping}
                    phone={phone}
                  />
                ) : tab === 'timeline' ? (
                  <LedgerTimelineTab ledger={ledger} selection={selection} onSelect={choose} />
                ) : tab === 'coordination' ? (
                  <LedgerCoordinationTab ledger={ledger} />
                ) : (
                  <LedgerToolUsageTab ledger={ledger} />
                )}
              </div>
            </div>
            {!phone && (!onTree || resolved !== null) && (
              <aside
                aria-label="Chi tiết và bối cảnh"
                className="flex w-80 shrink-0 flex-col gap-2 overflow-y-auto pr-3 pb-3"
              >
                {resolved !== null && (
                  <LedgerDetailPanel
                    ledger={ledger}
                    view={view}
                    resolved={resolved}
                    boardSessions={boardSessions}
                    onOpenBoardSession={onOpenBoardSession}
                    onClose={() => setSelection(null)}
                  />
                )}
                {!onTree && <LedgerSidePanels view={view} />}
              </aside>
            )}
          </div>
        )}

        {(phone || onTree) && view !== null && infoOpen && (
          <LedgerSheet label="Thông tin" onClose={() => setInfoOpen(false)}>
            <LedgerSidePanels view={view} />
          </LedgerSheet>
        )}
        {phone && view !== null && resolved !== null && (
          <LedgerSheet label="Chi tiết" onClose={() => setSelection(null)}>
            <LedgerDetailPanel
              ledger={ledger}
              view={view}
              resolved={resolved}
              boardSessions={boardSessions}
              onOpenBoardSession={onOpenBoardSession}
            />
          </LedgerSheet>
        )}
      </section>
    </LedgerFaces>
  );
}

/** The names of who manages each worktree, by its path. */
function worktreeSessions(
  view: LedgerViewData,
  panes: readonly PaneInput[],
  boardSessions: BoardSessionIndex,
): Record<string, string[]> {
  const paths = view.repos.flatMap((repo) => repo.worktrees.map((worktree) => worktree.path));
  const managers = managersByCheckout({
    checkouts: paths.map(normalizeCheckoutPath),
    sessions: view.sessions,
    panes,
    boardSessions,
    generatedAt: view.generatedAt,
  });
  return Object.fromEntries(
    paths.map((path) => [
      path,
      (managers.get(normalizeCheckoutPath(path)) ?? []).map((chip) => chip.label),
    ]),
  );
}

function bodyMessage(ledger: LedgerState): string {
  if (ledger.viewError !== null) return ledger.viewError;
  if (ledger.privileged === false) return 'Kết nối này chỉ xem được, nên không mở được cây git.';
  if (ledger.privileged === null) return 'Đang kiểm tra quyền truy cập…';
  return 'Đang tải cây git…';
}

/** A full-screen panel for phone layouts, closed by its button or Escape. */
function LedgerSheet({
  label,
  onClose,
  children,
}: {
  label: string;
  onClose: () => void;
  children: ReactNode;
}) {
  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={label}
      className="fixed inset-0 z-40 flex flex-col bg-bg"
    >
      <div className="flex justify-end px-3 pt-2">
        <IconButton icon="close" label="Đóng" onClick={onClose} />
      </div>
      <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto px-3 pb-3">{children}</div>
    </div>
  );
}

function ScopeChip({
  label,
  title,
  active,
  onClick,
}: {
  label: string;
  title: string;
  active: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      aria-pressed={active}
      title={title}
      onClick={onClick}
      className="ui-chip shrink-0"
    >
      <span>{label}</span>
    </button>
  );
}
