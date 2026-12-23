import { useEffect, useMemo, useRef, useState } from 'react';

import type { LedgerView } from '../../../../core/src/messages.js';
import { CompanyButton } from '../components/CompanyButton.js';
import { Icon } from '../components/Icon.js';
import { Chip, Empty, IconButton, Note, RowWords, SearchBox, Section } from '../components/ui.js';
import type { IconName } from '../iconNames.js';
import { ledgerStore } from './ledgerClient.js';
import { LedgerCollisionPanel } from './LedgerCollisionPanel.js';
import { LedgerFace } from './LedgerFace.js';
import { parseLedgerTimestamp } from './ledgerFormat.js';
import {
  type ActionKind,
  actionPlan,
  type BranchRow,
  buildInsights,
  type RepoInsight,
  type TodoItem,
} from './ledgerInsights.js';
import type { BoardSessionIndex } from './ledgerMapping.js';
import { boardSessionFor } from './ledgerMapping.js';
import type { LedgerSelection } from './ledgerSelection.js';
import type { LedgerState } from './ledgerStore.js';

const STATUS_GROUPS = [
  { status: 'trunk', label: 'Chính' },
  { status: 'collide', label: 'Xung đột' },
  { status: 'rebase', label: 'Cần rebase' },
  { status: 'working', label: 'Đang làm' },
  { status: 'ready', label: 'Gộp được' },
  { status: 'merged', label: 'Đã gộp' },
] as const;

const STATUS_DOT: Readonly<Record<BranchRow['status'], string>> = {
  collide: 'bg-status-error',
  rebase: 'bg-status-permission',
  working: 'bg-status-active',
  ready: 'bg-status-success',
  merged: 'bg-text-muted',
  trunk: 'bg-status-success',
};
const ACTION_ICON: Readonly<Record<ActionKind, IconName>> = {
  resolve: 'alert-triangle',
  rebase: 'refresh',
  push: 'arrow-up',
  merge: 'git-branch',
  train: 'git-branch',
  clean: 'trash',
  notify: 'flag',
};

export interface LedgerOverviewTabProps {
  view: LedgerView;
  ledger: LedgerState;
  boardSessions: BoardSessionIndex;
  onSelect: (selection: LedgerSelection) => void;
  onCompare: (repo: string, branch: string) => void;
}

export function LedgerOverviewTab({
  view,
  ledger,
  boardSessions,
  onSelect,
  onCompare,
}: LedgerOverviewTabProps) {
  // Measured from the snapshot's own time, so a render stays pure and ages move with each poll.
  const insights = useMemo(
    () => buildInsights(view, parseLedgerTimestamp(view.generatedAt) ?? 0),
    [view],
  );
  const [query, setQuery] = useState('');
  const [tool, setTool] = useState('all');
  const [filters, setFilters] = useState<ReadonlyMap<string, string>>(() => new Map());
  const [expandedTodos, setExpandedTodos] = useState<ReadonlySet<string>>(() => new Set());
  const [collapsedMerged, setCollapsedMerged] = useState<ReadonlySet<string>>(() => new Set());
  const rootRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    function move(event: KeyboardEvent): void {
      if (event.key !== 'j' && event.key !== 'k' && event.key !== 'Enter') return;
      const target = event.target;
      if (
        target instanceof HTMLInputElement ||
        target instanceof HTMLSelectElement ||
        target instanceof HTMLTextAreaElement
      )
        return;
      const rows = Array.from(
        rootRef.current?.querySelectorAll<HTMLButtonElement>('[data-ledger-branch-row="true"]') ??
          [],
      );
      const current = rows.findIndex((row) => row === document.activeElement);
      if (event.key === 'Enter') {
        const row = rows[current];
        row?.click();
        if (row !== undefined) event.preventDefault();
        return;
      }
      if (rows.length === 0) return;
      const next =
        current < 0
          ? 0
          : Math.max(0, Math.min(rows.length - 1, current + (event.key === 'j' ? 1 : -1)));
      rows[next]?.focus();
      event.preventDefault();
    }
    window.addEventListener('keydown', move);
    return () => window.removeEventListener('keydown', move);
  }, []);

  function toggleFilter(repo: string, kind: string): void {
    setFilters((current) => {
      const next = new Map(current);
      if (next.get(repo) === kind) next.delete(repo);
      else next.set(repo, kind);
      return next;
    });
  }

  if (insights.length === 0) return <Empty title="Chưa có repo nào được quét." />;

  return (
    <div ref={rootRef} className="flex flex-col gap-3">
      <div className="flex items-center gap-2">
        <SearchBox
          label="Tìm nhánh hoặc file"
          title="j/k rồi Enter để mở nhánh"
          placeholder="Nhánh, file…"
          value={query}
          onValue={setQuery}
        />
        <select
          aria-label="Lọc theo công cụ"
          value={tool}
          onChange={(event) => setTool(event.target.value)}
          className="ui-input !w-auto shrink-0"
        >
          <option value="all">Mọi tool</option>
          <option value="omp">omp</option>
          <option value="claude">claude</option>
          <option value="agy">agy</option>
        </select>
      </div>
      {insights.map((insight) => (
        <RepoOverview
          key={insight.repo}
          insight={insight}
          view={view}
          ledger={ledger}
          boardSessions={boardSessions}
          onSelect={onSelect}
          onCompare={onCompare}
          query={query}
          tool={tool}
          filter={filters.get(insight.repo) ?? null}
          onFilter={(kind) => toggleFilter(insight.repo, kind)}
          expandedTodos={expandedTodos}
          onToggleTodo={(id) => setExpandedTodos((current) => toggleSet(current, id))}
          mergedCollapsed={collapsedMerged.has(insight.repo)}
          onToggleMerged={() => setCollapsedMerged((current) => toggleSet(current, insight.repo))}
        />
      ))}
    </div>
  );
}

function RepoOverview({
  insight,
  view,
  ledger,
  boardSessions,
  onSelect,
  onCompare,
  query,
  tool,
  filter,
  onFilter,
  expandedTodos,
  onToggleTodo,
  mergedCollapsed,
  onToggleMerged,
}: {
  insight: RepoInsight;
  view: LedgerView;
  ledger: LedgerState;
  boardSessions: BoardSessionIndex;
  onSelect: (selection: LedgerSelection) => void;
  onCompare: (repo: string, branch: string) => void;
  query: string;
  tool: string;
  filter: string | null;
  onFilter: (kind: string) => void;
  expandedTodos: ReadonlySet<string>;
  onToggleTodo: (id: string) => void;
  mergedCollapsed: boolean;
  onToggleMerged: () => void;
}) {
  const searchable = query.trim().toLocaleLowerCase();
  const rows = insight.rows.filter((row) => {
    const sessions = row.sessionIds
      .map((id) => view.sessions.find((session) => session.sessionId === id))
      .filter((session) => session !== undefined);
    const matchesTool =
      tool === 'all' || sessions.some((session) => session.agentKind.toLowerCase() === tool);
    const matchesQuery =
      searchable === '' ||
      `${row.name} ${row.branch ?? ''} ${row.path}`.toLocaleLowerCase().includes(searchable) ||
      insight.matrix.rows.some(
        (item) =>
          item.file.toLocaleLowerCase().includes(searchable) && item.cells[row.path] !== undefined,
      );
    const matchesFilter =
      filter === null ||
      (filter === 'collide'
        ? row.collideFiles > 0
        : filter === 'rebase'
          ? row.behind > 0
          : filter === 'unpushed'
            ? row.unpushed > 0
            : filter === 'dirty'
              ? row.dirty > 0
              : row.cleanable);
    return matchesTool && matchesQuery && matchesFilter;
  });
  const todos = insight.todos.filter(
    (todo) =>
      searchable === '' ||
      `${todo.title} ${todo.detail} ${todo.branches.join(' ')} ${todo.files.join(' ')}`
        .toLocaleLowerCase()
        .includes(searchable),
  );
  const sc = insight.chips;
  const chips = [
    { kind: 'collide', icon: 'alert-triangle', count: sc.collide, title: 'File sẽ đụng' },
    { kind: 'rebase', icon: 'refresh', count: sc.rebase, title: 'Cần rebase' },
    { kind: 'unpushed', icon: 'arrow-up', count: sc.unpushed, title: 'Chưa đẩy' },
    { kind: 'dirty', icon: 'pencil', count: sc.dirty, title: 'Sửa chưa commit' },
    { kind: 'cleanable', icon: 'trash', count: sc.cleanable, title: 'Dọn được' },
  ] as const;
  return (
    <section aria-label={`Tổng quan ${insight.name}`} className="ui-group">
      <header className="ui-group-head flex-wrap">
        <h2 className="ui-group-title">
          <span className="min-w-0 truncate">{insight.name}</span>
        </h2>
        <div className="flex flex-wrap gap-1">
          {chips.map((chip) => (
            <button
              key={chip.kind}
              type="button"
              aria-pressed={filter === chip.kind}
              title={chip.title}
              onClick={() => onFilter(chip.kind)}
              className={`ui-chip tabular-nums ${
                chip.count === 0
                  ? '!text-text-muted'
                  : chip.kind === 'collide'
                    ? '!text-danger'
                    : ''
              }`}
            >
              <Icon name={chip.icon} />
              {chip.count}
            </button>
          ))}
        </div>
      </header>
      {!insight.scanComplete && <Note tone="warn">Chưa quét xong: chưa biết có đụng không.</Note>}
      {todos.length > 0 && (
        <Section title="Việc nên làm">
          <div className="ui-list">
            {todos.map((todo) => (
              <TodoRow
                key={todo.id}
                todo={todo}
                insight={insight}
                ledger={ledger}
                view={view}
                expanded={expandedTodos.has(todo.id)}
                onToggle={() => onToggleTodo(todo.id)}
              />
            ))}
          </div>
        </Section>
      )}
      <Section title="Nhánh">
        <div className="ui-list">
          {STATUS_GROUPS.map((group) => {
            const grouped = rows.filter((row) => row.status === group.status);
            if (grouped.length === 0) return null;
            const folded = group.status === 'merged' && mergedCollapsed;
            return (
              <div key={group.status} className="ui-list">
                {group.status === 'merged' ? (
                  <button
                    type="button"
                    aria-expanded={!folded}
                    onClick={onToggleMerged}
                    className="ledger-summary flex items-center gap-1.5 px-2 text-left"
                  >
                    {group.label}
                    <span className="ui-count">{grouped.length}</span>
                    <Icon name={folded ? 'chevron-right' : 'chevron-down'} />
                  </button>
                ) : (
                  <p className="flex items-center gap-1.5 px-2 pt-1 text-xs text-text-secondary">
                    {group.label}
                    <span className="ui-count">{grouped.length}</span>
                  </p>
                )}
                {!folded &&
                  grouped.map((row) => (
                    <BranchLine
                      key={row.path}
                      row={row}
                      view={view}
                      boardSessions={boardSessions}
                      onSelect={onSelect}
                      onCompare={onCompare}
                    />
                  ))}
              </div>
            );
          })}
          {rows.length === 0 && (
            <p className="text-xs text-text-muted">Không có nhánh khớp bộ lọc.</p>
          )}
        </div>
      </Section>
      {insight.mergeBlocks.length > 0 && (
        <section aria-label="Merge-lane bị chặn" className="ui-section rounded-xl bg-danger/10 p-3">
          <h3 className="ui-section-title !text-danger">Merge-lane bị chặn</h3>
          {insight.mergeBlocks.map((block) => (
            <p key={`${block.branch}-${block.at}`} className="text-xs break-words">
              <span className="font-mono text-text">{block.branch}</span>{' '}
              <span className="text-text-secondary">{block.files.join(', ')}</span>{' '}
              <span className="font-mono text-text-muted">{block.briefPath}</span>
            </p>
          ))}
        </section>
      )}
      {/* Merge order, files edited in two places and the collision grid: there when asked for. */}
      <details>
        <summary className="ledger-summary">
          Chi tiết
          {insight.matrix.rows.length > 0 && (
            <span className="ui-chip">{insight.matrix.rows.length} file chạm nhau</span>
          )}
        </summary>
        <div className="mt-2 flex flex-col gap-3">
          {insight.mergeOrder.length > 0 && (
            <section aria-label="Gợi ý thứ tự gộp" className="ui-section">
              <h3 className="ui-section-title">Thứ tự gộp</h3>
              <ol className="list-inside list-decimal text-xs text-text-muted">
                {insight.mergeOrder.map((step) => (
                  <li key={step.path}>
                    <span className="font-mono text-text">{step.label}</span> {step.reason}
                  </li>
                ))}
              </ol>
            </section>
          )}
          {insight.liveEdits.length > 0 && (
            <section aria-label="Đang sửa cùng file" className="ui-section">
              <h3 className="ui-section-title">Đang sửa cùng file</h3>
              <ul className="ui-list text-xs">
                {insight.liveEdits.map((item) => (
                  <li key={item.file} className="flex flex-wrap items-center gap-1.5">
                    <span className="font-mono break-all text-text">{item.file}</span>
                    {item.checkouts.map((checkout) => (
                      <Chip key={checkout.label}>{checkout.label}</Chip>
                    ))}
                  </li>
                ))}
              </ul>
            </section>
          )}
          <LedgerCollisionPanel insight={insight} view={view} ledger={ledger} />
        </div>
      </details>
    </section>
  );
}

function TodoRow({
  todo,
  insight,
  ledger,
  view,
  expanded,
  onToggle,
}: {
  todo: TodoItem;
  insight: RepoInsight;
  ledger: LedgerState;
  view: LedgerView;
  expanded: boolean;
  onToggle: () => void;
}) {
  const [requestIds, setRequestIds] = useState<readonly string[]>([]);
  const [copied, setCopied] = useState<number | null>(null);
  const plan = actionPlan(todo, insight);
  const liveIds = (branch: string): string[] =>
    // A todo names its branches as the rows label them: the branch, or the checkout's name when detached.
    (insight.rows.find((row) => (row.branch ?? row.name) === branch)?.sessionIds ?? []).filter(
      (id) => view.sessions.some((session) => session.sessionId === id && session.live),
    );
  // Rebase, push and clean are per branch: each branch's own agent gets its own line.
  const perBranch = todo.kind === 'rebase' || todo.kind === 'push' || todo.kind === 'clean';
  const targetIds = [...new Set(todo.branches.flatMap(liveIds))];
  const sendRecords = ledger.sends.filter((send) => requestIds.includes(send.requestId));
  const active = targetIds.length > 0;
  async function act(): Promise<void> {
    if (!active) {
      await navigator.clipboard.writeText(plan.command);
      setCopied(todo.branches.length);
      return;
    }
    if (!perBranch) {
      setRequestIds(targetIds.map((id) => ledgerStore.sendMessage(id, plan.message)));
      return;
    }
    const sent: string[] = [];
    const unattended: string[] = [];
    for (const branch of todo.branches) {
      const ids = liveIds(branch);
      const own = actionPlan({ ...todo, branches: [branch] }, insight);
      if (ids.length === 0) unattended.push(own.command);
      for (const id of ids) sent.push(ledgerStore.sendMessage(id, own.message));
    }
    setRequestIds(sent);
    if (unattended.length > 0) {
      await navigator.clipboard.writeText(unattended.join('\n'));
      setCopied(unattended.length);
    }
  }
  const sendStatus = sendRecords.some((item) => item.status === 'sending')
    ? 'Đang gửi…'
    : sendRecords.some((item) => item.status === 'refused')
      ? 'Bị từ chối'
      : sendRecords.some((item) => item.status === 'delivered')
        ? 'Đã giao'
        : null;
  const copyStatus = copied === null ? null : `Đã chép lệnh cho ${copied} nhánh không có agent`;
  const status = [sendStatus, copyStatus].filter((part) => part !== null).join(', ') || null;
  return (
    <article className="flex flex-col">
      <div className="ui-row flex-wrap">
        <span aria-hidden="true" className="ui-lead">
          <Icon name={ACTION_ICON[todo.kind]} />
        </span>
        <span className="flex min-w-40 flex-1 flex-col" title={`${todo.title}\n${todo.detail}`}>
          <RowWords name={todo.title} meta={todo.detail} />
        </span>
        <span className="ui-trail ml-auto">
          <IconButton
            icon={expanded ? 'chevron-up' : 'chevron-down'}
            label="Chi tiết"
            aria-expanded={expanded}
            onClick={onToggle}
          />
          <CompanyButton size="sm" onClick={() => void act()}>
            {active ? 'Giao agent' : 'Chép lệnh'}
          </CompanyButton>
        </span>
      </div>
      {status !== null && (
        <p role="status" className="pl-11 text-xs text-text-muted">
          {status}
        </p>
      )}
      {expanded && (
        <div className="pr-2 pb-1 pl-11 text-xs break-words text-text-muted">
          <p className="text-text-secondary">{todo.detail}</p>
          <p className="font-mono">{todo.branches.join(', ')}</p>
          {todo.files.length > 0 && <p className="font-mono">{todo.files.join(', ')}</p>}
        </div>
      )}
    </article>
  );
}

function BranchLine({
  row,
  view,
  boardSessions,
  onSelect,
  onCompare,
}: {
  row: BranchRow;
  view: LedgerView;
  boardSessions: BoardSessionIndex;
  onSelect: (selection: LedgerSelection) => void;
  onCompare: (repo: string, branch: string) => void;
}) {
  const sessions = row.sessionIds
    .map((id) => view.sessions.find((item) => item.sessionId === id && item.live))
    .filter((item) => item !== undefined);
  const max = Math.max(1, row.behind, row.ahead);
  const behindWidth = `${Math.min(50, (row.behind / max) * 50)}%`;
  const aheadWidth = `${Math.min(50, (row.ahead / max) * 50)}%`;
  return (
    <div className="ui-row !py-0.5">
      <button
        type="button"
        data-ledger-branch-row="true"
        onClick={() => onSelect({ kind: 'branch', repo: row.repo, path: row.path })}
        className="ui-row-press min-h-11 rounded-lg md:min-h-9"
      >
        <span className={`h-2 w-2 shrink-0 rounded-full ${STATUS_DOT[row.status]}`} />
        <span className="ui-name min-w-0 flex-1 font-mono" title={row.name}>
          {row.name}
        </span>
        <span
          className="flex shrink-0 items-center gap-1 text-xs text-text-muted tabular-nums"
          title="Sau main / trước main"
        >
          <span>{row.behind}</span>
          <span className="relative hidden h-1.5 w-20 overflow-hidden rounded bg-well md:block">
            <span
              className="absolute inset-y-0 right-1/2 bg-status-error"
              style={{ width: behindWidth }}
            />
            <span
              className="absolute inset-y-0 left-1/2 bg-status-active"
              style={{ width: aheadWidth }}
            />
            <span className="absolute inset-y-0 left-1/2 w-px bg-text-muted" />
          </span>
          <span className="md:hidden">/</span>
          <span>{row.ahead}</span>
        </span>
        <span className="flex shrink-0 gap-2 text-xs whitespace-nowrap tabular-nums">
          {row.collideFiles > 0 && (
            <span
              className="flex items-center gap-1 text-danger"
              title={`${row.collideFiles} file sẽ đụng`}
            >
              <Icon name="alert-triangle" />
              {row.collideFiles}
            </span>
          )}
          {row.unpushed > 0 && (
            <span className="flex items-center gap-1" title={`${row.unpushed} commit chưa đẩy`}>
              <Icon name="arrow-up" />
              {row.unpushed}
            </span>
          )}
          {row.dirty > 0 && (
            <span className="flex items-center gap-1" title={`${row.dirty} file sửa chưa commit`}>
              <Icon name="pencil" />
              {row.dirty}
            </span>
          )}
        </span>
        <span className="flex max-w-[40%] shrink-0 justify-end gap-1 overflow-hidden">
          {sessions.map((session) => {
            const key = boardSessionFor(session.sessionId, boardSessions);
            return (
              <span
                key={session.sessionId}
                className="ui-chip"
                title={`${session.agentName}${key === null ? '' : `, ${boardSessions[key]?.label ?? ''}`}`}
              >
                <LedgerFace sessionId={session.sessionId} session={session} />
                <span className="sr-only md:not-sr-only">
                  {session.agentName || session.agentKind}
                </span>
              </span>
            );
          })}
        </span>
      </button>
      <IconButton
        icon="diff"
        label={`So sánh nhánh ${row.name}`}
        title="So sánh nhánh"
        onClick={() => onCompare(row.repo, row.branch ?? row.name)}
      />
    </div>
  );
}

function toggleSet(current: ReadonlySet<string>, value: string): ReadonlySet<string> {
  const next = new Set(current);
  if (next.has(value)) next.delete(value);
  else next.add(value);
  return next;
}
