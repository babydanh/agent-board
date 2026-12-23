/**
 * CompanyBoard: the lanes, read from server state.
 *
 * The board is flow management, not a second workflow engine: the SERVER owns
 * every status, and this column shows where work actually is. Two things make
 * that readable at a glance:
 *
 *  - The flow strip above the lanes says how much is moving (running cards
 *    against the configured worker limit) and how much is held up, so a stalled
 *    board is visibly stalled instead of quietly full. There is no utilisation
 *    percentage: the company has no definition to divide by.
 *  - Each stalled card says WHY it is not moving. Blocked by a dependency, held
 *    for an answer, paused, and queued behind a full running lane are four
 *    different problems, and the user acts on them differently.
 *
 * Each lane names who holds its cards, and a card in review names whether QA or
 * the Trọng tài holds it. A card sent back after a failed verification says so.
 * When a card changes lane it arcs there, and a card that moves within its lane
 * glides (flip.ts); reduced motion skips both. A lane with no cards folds to a strip
 * that a click opens. Its width eases open or shut while its body fades in after it
 * (or out before it), so a card that lands in an empty lane opens that lane first.
 *
 * A card is a button, not a draggable: the only thing clicking does is select,
 * because status is the server's to change.
 *
 * An agent with work of its own and no task card (a herdr pane, or a company
 * session) shows as a card after the task cards. Clicking it opens that
 * agent; hovering previews its terminal, and right-click opens its menu.
 */

import './kanban.css';

import {
  type CSSProperties,
  type PointerEvent as ReactPointerEvent,
  type ReactElement,
  type ReactNode,
  useRef,
  useState,
} from 'react';

import type { ClaudeCodeStatus, SquadSettings } from '../../../../core/src/messages.js';
import type { AgentBoardCard, AgentCardSubject } from '../agentBoard.js';
import type { AgentMenuRequest } from '../agentMenu.js';
import { relativeTimeVi } from '../agentSidebarView.js';
import type { BoardCard, BoardFlow, BoardLane, PlanningPrompt } from '../boardView.js';
import { WAIT_REASON_LABELS } from '../boardView.js';
import type { CompanyClient } from '../companyClient.js';
import {
  COMPANY_LANE_ICONS,
  COMPANY_LANE_OWNERS,
  COMPANY_MOTION,
  type CompanyLaneId,
} from '../constants.js';
import type { FolderIdentity } from '../folderIdentity.js';
import { packLanes } from '../laneLayout.js';
import {
  defaultActiveLane,
  LANE_SWIPE_THRESHOLD_PX,
  stepActiveLane,
  swipeStep,
} from '../layoutMode.js';
import { companyRoleLabel } from '../roleProfiles.js';
import { type SquadRef, squadRunKey } from '../squadView.js';
import { taskStatusLabel } from '../statusLabels.js';
import type { PreviewTarget } from '../terminalPreview.js';
import { previewTriggers, useTerminalPreview } from '../terminalPreviewActions.js';
import { useAgentMenuGestures } from '../useAgentMenuGestures.js';
import { useElementWidth } from '../useElementWidth.js';
import { useFlightLayout } from '../useFlightLayout.js';
import { useLayoutMode } from '../useLayoutMode.js';
import { useNow } from '../useNow.js';
import { queueOrder, workItemKey, type WorkItemRef } from '../workItemView.js';
import { AgentFace } from './AgentFace.js';
import { CloudIssueCard } from './CloudIssueCard.js';
import { CompanyButton } from './CompanyButton.js';
import { FolderTag } from './FolderTag.js';
import { Icon } from './Icon.js';
import { SquadRunCard } from './SquadRunCard.js';
import { SquadSettingsButton } from './SquadSettingsSection.js';
import type { DotTone } from './StatusDot.js';
import { IconButton, Note } from './ui.js';
import { WorkItemCard } from './WorkItemCard.js';

/** Ready-made cards, each with its own key, by the lane they stand in. */
export type LaneExtra = Partial<Record<CompanyLaneId, readonly ReactElement[]>>;

export interface CompanyBoardProps {
  lanes: readonly BoardLane[];
  flow: BoardFlow;
  /** Prompts a Director is still planning; shown in the planned lane. */
  planning: readonly PlanningPrompt[];
  onSelectTask: (taskId: string) => void;
  onSelectSession: (sessionId: string) => void;
  /** Opens the drawer on a herdr pane's agent card. */
  onOpenHerdr: (paneId: string) => void;
  /** The cloud session open in the drawer, as its tree node id; null when none is. */
  selectedCloudId: string | null;
  onOpenCloud: (machine: string, session: string) => void;
  /** The herdr pane and session the drawer shows, so their agent cards read as pressed. */
  selectedPaneId: string | null;
  selectedSessionId: string | null;
  /** The work item the drawer shows, so its card reads as pressed. */
  selectedWorkItem: WorkItemRef | null;
  /** Opens the drawer on a work item card. */
  onOpenWorkItem: (ref: WorkItemRef) => void;
  /** The squad run the drawer shows, so its card reads as pressed. */
  selectedSquad: SquadRef | null;
  /** Opens the drawer on a squad run card. */
  onOpenSquad: (ref: SquadRef) => void;
  /** The client a squad card sends its approve, dismiss and retry commands through. */
  client: CompanyClient;
  onMenu: (request: AgentMenuRequest) => void;
  /** A card's checkout and the lines it adds and removes; null when none is known. */
  changesFor: (card: AgentBoardCard) => CheckoutChanges | null;
  /** Opens the Thay đổi page on a checkout's diff. */
  onOpenChanges: (checkout: string) => void;
  /** The folder a card's id belongs to, shown as a tag in all mode; null outside it. */
  identityOf: (id: string) => FolderIdentity | null;
  /** Cards of other parts of the app (the conductors' jobs) that belong in these lanes. */
  extra?: LaneExtra;
  /** The folder whose squad settings the board's top shows; null when no folder is active. */
  squadFolder: {
    workspacePath: string;
    settings: SquadSettings | null;
    claudeStatus: ClaudeCodeStatus | null;
    claudeMcpServers: string[];
  } | null;
}

/**
 * The detail a compact task card leaves out: its status word, contract, session,
 * evidence and route reason. It reads from the card's tooltip; the drawer shows the rest.
 */
function taskDetail(card: BoardCard): string {
  const lines = [
    `${card.code} ${card.title}`,
    taskStatusLabel(card.status),
    `${card.contractCode} · ${card.phaseTitle}`,
  ];
  if (card.session) {
    const model = card.session.effectiveModel ?? card.session.requestedModel;
    const mismatch =
      card.session.effectiveModel !== null &&
      card.session.effectiveModel !== card.session.requestedModel;
    lines.push(
      `${card.session.code} · ${companyRoleLabel(card.session.role)} · ${model}${mismatch ? ' (khác với mô hình đã yêu cầu)' : ''}`,
    );
  }
  if (card.evidence.total > 0) {
    const failed = card.evidence.failed > 0 ? ` (${card.evidence.failed} thất bại)` : '';
    lines.push(`bằng chứng ${card.evidence.passed}/${card.evidence.total}${failed}`);
  }
  if (card.routeReason) lines.push(card.routeReason);
  return lines.join('\n');
}

/**
 * A prompt a Director is still planning. The board lists it only while no Contract
 * holds it (planningPrompts). Its menu offers the cancel while the server can still
 * withdraw the prompt; a prompt with no session yet has no drawer to open.
 */
function PlanningCard({
  prompt,
  index,
  onSelect,
  onMenu,
  folder,
}: {
  prompt: PlanningPrompt;
  index: number;
  onSelect: () => void;
  onMenu: (request: AgentMenuRequest) => void;
  folder: FolderIdentity | null;
}) {
  const triggers = useAgentMenuGestures<HTMLButtonElement>(
    { kind: 'planning', promptId: prompt.promptId, sessionId: prompt.session?.id ?? null },
    onMenu,
  );
  return (
    <button
      type="button"
      onClick={onSelect}
      aria-disabled={prompt.session === null}
      {...triggers}
      title={prompt.preview}
      data-testid="planning-card"
      data-flight-key={`prompt:${prompt.promptId}`}
      data-lane="planned"
      data-index={index}
      className={`company-card kb ${prompt.session === null ? 'cursor-default' : 'cursor-pointer'}`}
    >
      {prompt.session !== null && (
        <span className="kb-face">
          <AgentFace id={prompt.session.id} tone="working" />
        </span>
      )}
      <span className="kb-words">
        <span className="kb-title">{prompt.preview}</span>
        <span className="kb-meta">
          <span>Giám đốc đang lập kế hoạch</span>
          {prompt.session && (
            <>
              <span className="font-mono">{prompt.session.code}</span>
              <span>{prompt.session.effectiveModel ?? prompt.session.requestedModel}</span>
            </>
          )}
        </span>
        {folder !== null && <FolderTag identity={folder} />}
      </span>
    </button>
  );
}

function FlowStrip({ flow, settings }: { flow: BoardFlow; settings: ReactNode }) {
  const limit = flow.runningLimit === null ? '?' : String(flow.runningLimit);
  return (
    <div
      className="flex flex-wrap items-center gap-x-4 gap-y-1 px-3 pt-1.5 text-xs"
      data-testid="board-flow"
      title={`Xếp hàng ${flow.ready}, chờ bạn ${flow.awaitingAnswer}, xong ${flow.done}, thất bại ${flow.failed}`}
    >
      <span className="text-text-secondary">
        <span className="font-semibold tabular-nums text-text">{flow.running}</span> / {limit} đang
        chạy
      </span>
      {flow.blocked > 0 && <span className="text-text-muted">{flow.blocked} bị chặn</span>}
      {flow.queuedBehindWip && (
        <span className="text-warning" data-testid="flow-queued-behind-wip">
          Đủ số việc chạy cùng lúc, việc mới đang xếp hàng
        </span>
      )}
      <span className="ml-auto flex">{settings}</span>
    </div>
  );
}

/**
 * The one meta line under a task's title. It names what holds the card: sent back,
 * the reviewer it waits on, or why it is not moving. A card that nothing holds
 * shows its contract and phase instead. Everything else reads from the tooltip.
 */
function TaskMeta({ card }: { card: BoardCard }) {
  const role = card.session ? <span>{companyRoleLabel(card.session.role)}</span> : null;
  if (!card.sentBack && card.reviewOwner === null && !card.waitReason) {
    return (
      <span className="kb-meta">
        {role}
        <span>{card.contractCode}</span>
        <span>{card.phaseTitle}</span>
      </span>
    );
  }
  return (
    <span className="kb-meta">
      {role}
      {card.sentBack && <span className="text-warning">trả lại</span>}
      {card.reviewOwner !== null && (
        <span className={card.reviewOwner === 'QA' ? 'text-status-active' : 'text-orchid'}>
          chờ {card.reviewOwner}
        </span>
      )}
      {card.waitReason && (
        <span className="text-warning" data-testid={`wait-${card.code}`}>
          {card.waitReason === 'blocked_by_dependencies'
            ? `${WAIT_REASON_LABELS[card.waitReason]} (${card.blockedByCodes.join(', ')})`
            : WAIT_REASON_LABELS[card.waitReason]}
        </span>
      )}
    </span>
  );
}

/** The mood of a task holder's face, by the lane the task stands in. */
const LANE_FACE_TONE: Partial<Record<CompanyLaneId, DotTone>> = {
  running: 'working',
  needs_input: 'needs',
  done: 'done',
  failed: 'error',
};

function TaskCard({
  card,
  index,
  onSelect,
  onMenu,
  folder,
}: {
  card: BoardCard;
  index: number;
  onSelect: () => void;
  onMenu: (request: AgentMenuRequest) => void;
  folder: FolderIdentity | null;
}) {
  const actions = useTerminalPreview();
  const previewTarget: PreviewTarget | null = card.session
    ? { kind: 'session', sessionId: card.session.id }
    : null;
  const triggers = useAgentMenuGestures<HTMLButtonElement>(
    { kind: 'task', taskId: card.taskId, sessionId: card.session?.id ?? null, drawer: null },
    onMenu,
    previewTarget === null ? undefined : () => actions.press(previewTarget),
  );
  return (
    <button
      type="button"
      onClick={onSelect}
      {...(previewTarget === null ? {} : previewTriggers(actions, previewTarget))}
      {...triggers}
      aria-pressed={card.selected}
      title={taskDetail(card)}
      data-testid={`task-card-${card.code}`}
      data-task-id={card.taskId}
      data-flight-key={`task:${card.taskId}`}
      data-lane={card.lane}
      data-index={index}
      className="company-card kb cursor-pointer"
    >
      {card.session && (
        <span className="kb-face">
          <AgentFace id={card.session.id} tone={LANE_FACE_TONE[card.lane] ?? 'idle'} />
        </span>
      )}
      <span className="kb-words">
        <span className="kb-title">
          <span className="font-mono font-medium text-text-muted">{card.code}</span> {card.title}
        </span>
        <TaskMeta card={card} />
        {folder !== null && <FolderTag identity={folder} />}
      </span>
    </button>
  );
}

/** A checkout and the lines it adds and removes against its last commit. */
export interface CheckoutChanges {
  checkout: string;
  additions: number;
  deletions: number;
}

/**
 * An agent with work of its own and no task card: a herdr pane or a company
 * session. Its status dot and project line set it apart from the company's own work. The
 * lane already names its status, so the card prints no status word. It shows the
 * project and branch, the title, the newest activity, and when it last changed. A pane
 * whose checkout has uncommitted lines shows them as +N −M; a click there opens that
 * diff (a sibling button: a button cannot hold another).
 */
function AgentCard({
  card,
  index,
  selected,
  onOpen,
  onMenu,
  now,
  folder,
  changes,
  onOpenChanges,
}: {
  card: AgentBoardCard;
  index: number;
  selected: boolean;
  onOpen: () => void;
  onMenu: (request: AgentMenuRequest) => void;
  now: number;
  folder: FolderIdentity | null;
  changes: CheckoutChanges | null;
  onOpenChanges: (checkout: string) => void;
}) {
  const { subject } = card;
  // A cloud session has no terminal tail or session menu on the board: its terminal opens in the drawer.
  const target: PreviewTarget | null =
    subject.kind === 'herdr'
      ? { kind: 'herdr', paneId: subject.paneId }
      : subject.kind === 'session'
        ? { kind: 'session', sessionId: subject.sessionId }
        : null;
  const actions = useTerminalPreview();
  const triggers = useAgentMenuGestures<HTMLButtonElement>(
    subject.kind === 'herdr'
      ? { kind: 'herdr', paneId: subject.paneId, drawer: null }
      : {
          kind: 'session',
          sessionId: subject.kind === 'session' ? subject.sessionId : card.key,
          drawer: null,
        },
    subject.kind === 'cloud' ? () => undefined : onMenu,
    () => {
      if (target !== null) actions.press(target);
    },
  );
  const updated = card.updatedAt === null ? null : relativeTimeVi(card.updatedAt, now);
  const showChanges = changes !== null && changes.additions + changes.deletions > 0;
  return (
    <div className="relative">
      <button
        type="button"
        onClick={onOpen}
        {...(target === null ? {} : previewTriggers(actions, target))}
        {...triggers}
        aria-pressed={selected}
        title={`${card.tag} · ${card.project} · ${card.title} · ${card.statusLabel}`}
        data-testid="agent-card"
        data-agent-kind={subject.kind}
        data-flight-key={card.key}
        data-lane={card.lane}
        data-index={index}
        className="company-card kb cursor-pointer"
      >
        <span className="kb-face">
          <AgentFace
            id={
              subject.kind === 'herdr'
                ? subject.paneId
                : subject.kind === 'session'
                  ? subject.sessionId
                  : card.key
            }
            tone={card.tone}
            cloud={subject.kind === 'cloud'}
          />
        </span>
        <span className="kb-words">
          <span className="kb-title">{card.title}</span>
          <span className="kb-meta">
            <span>{card.project}</span>
            {card.branch !== null && <span className="font-mono">{card.branch}</span>}
          </span>
          {folder !== null && <FolderTag identity={folder} />}
          {card.activity !== null && (
            <span className="kb-text" data-tone={card.tone === 'error' ? 'bad' : undefined}>
              {card.activity}
            </span>
          )}
          {/* The change count sits over the right end of this line. */}
          {(updated !== null || showChanges) && (
            <span className="min-h-5 text-xs text-text-muted">
              {updated === null ? '' : `cập nhật ${updated}`}
            </span>
          )}
        </span>
      </button>
      {showChanges && (
        <button
          type="button"
          onClick={() => onOpenChanges(changes.checkout)}
          aria-label={`Xem diff: thêm ${changes.additions} dòng, bớt ${changes.deletions} dòng`}
          title={`Xem diff: ${changes.checkout}`}
          data-testid="agent-card-changes"
          className="absolute right-2 bottom-2 cursor-pointer rounded-lg px-1.5 font-mono text-xs tabular-nums hover:bg-hover"
        >
          <span className="text-status-success">+{changes.additions}</span>{' '}
          <span className="text-status-error">−{changes.deletions}</span>
        </button>
      )}
    </div>
  );
}

/** The lane a phone opens on when the reader has not picked one: where attention is needed first. */
const LANE_ATTENTION_ORDER: readonly CompanyLaneId[] = [
  'needs_input',
  'running',
  'review',
  'ready',
  'planned',
  'failed',
  'done',
  'cloud',
];

/** The lanes row's padding on each side (p-1.5), taken out of the width the lanes pack into. */
const LANES_PADDING_PX = 6;

/** The motion custom properties the board's CSS reads (the lane rules in index.css): the ease and the lane width. */
const BOARD_MOTION_VARS: CSSProperties & Record<string, string> = {
  '--company-ease': COMPANY_MOTION.easing,
  '--company-lane-ms': `${COMPANY_MOTION.laneWidthMs}ms`,
};

/** One lane as the board draws it: its drafts and its card count. */
interface LaneView {
  lane: BoardLane;
  drafts: readonly PlanningPrompt[];
  count: number;
}

export function CompanyBoard({
  lanes,
  flow,
  planning,
  onSelectTask,
  onSelectSession,
  onOpenHerdr,
  selectedCloudId,
  onOpenCloud,
  selectedPaneId,
  selectedSessionId,
  selectedWorkItem,
  onOpenWorkItem,
  selectedSquad,
  onOpenSquad,
  client,
  onMenu,
  changesFor,
  onOpenChanges,
  identityOf,
  extra = {},
  squadFolder,
}: CompanyBoardProps) {
  const boardRef = useRef<HTMLDivElement>(null);
  const lanesRef = useRef<HTMLDivElement>(null);
  useFlightLayout(boardRef);
  const now = useNow();
  const mode = useLayoutMode();
  const lanesWidth = useElementWidth(lanesRef, mode);
  // The lane a phone shows, once the reader has picked one; until then the attention default.
  const [pickedLane, setPickedLane] = useState<CompanyLaneId | null>(null);
  const swipeStart = useRef<{ pointerId: number; x: number; y: number } | null>(null);
  // The lane whose "Xoá hết" waits for a second click: one stray click must not empty a lane.
  const [clearing, setClearing] = useState<CompanyLaneId | null>(null);
  // What a lane's last "Xoá hết" could not remove, and why: the server refuses to lose work.
  const [clearNotice, setClearNotice] = useState<{ lane: CompanyLaneId; text: string } | null>(
    null,
  );

  /** Removes every work item card in a finished lane; agent and task cards stay. Refusals are named. */
  async function clearLane(lane: BoardLane): Promise<void> {
    setClearing(null);
    setClearNotice(null);
    const verdicts = await Promise.all(
      lane.workItems.map(async (card) => ({
        card,
        verdict: await client.waitForCommand(client.cancelWorkItem(card.workspacePath, card.id)),
      })),
    );
    const refused = verdicts.filter(({ verdict }) => !verdict.ok);
    if (refused.length === 0) return;
    const first = refused[0];
    const why = first?.verdict.message ?? 'Server từ chối.';
    setClearNotice({
      lane: lane.id,
      text: `Chưa xoá được ${refused.length} việc (#${refused.map(({ card }) => card.sequence).join(', #')}): ${why}`,
    });
  }

  const views: LaneView[] = lanes.map((lane) => {
    const drafts = lane.id === 'planned' ? planning : [];
    const count =
      lane.cards.length +
      drafts.length +
      lane.workItems.length +
      lane.squads.length +
      lane.agents.length +
      lane.cloudIssues.length +
      (extra[lane.id]?.length ?? 0);
    return { lane, drafts, count };
  });
  const shownLane =
    pickedLane ??
    defaultActiveLane(
      views.map(({ lane, count }) => ({ id: lane.id, count })),
      LANE_ATTENTION_ORDER,
    );
  const packing = packLanes(views.length, lanesWidth - 2 * LANES_PADDING_PX);

  function openAgent(subject: AgentCardSubject): void {
    if (subject.kind === 'herdr') onOpenHerdr(subject.paneId);
    else if (subject.kind === 'cloud') onOpenCloud(subject.machine, subject.session);
    else onSelectSession(subject.sessionId);
  }

  // A phone's lanes move by swipe: a horizontal drag past the threshold steps one lane.
  function onSwipeStart(event: ReactPointerEvent<HTMLDivElement>): void {
    swipeStart.current = { pointerId: event.pointerId, x: event.clientX, y: event.clientY };
  }

  function onSwipeEnd(event: ReactPointerEvent<HTMLDivElement>): void {
    const start = swipeStart.current;
    swipeStart.current = null;
    if (start === null || start.pointerId !== event.pointerId || shownLane === null) return;
    const step = swipeStep(
      event.clientX - start.x,
      event.clientY - start.y,
      LANE_SWIPE_THRESHOLD_PX,
    );
    if (step === 0) return;
    const next = stepActiveLane(
      views.map((view) => view.lane.id),
      shownLane,
      step,
    );
    if (next !== null) setPickedLane(next);
  }

  function cancelSwipe(): void {
    swipeStart.current = null;
  }

  function renderLane(view: LaneView, fill: boolean, style?: CSSProperties) {
    const { lane, drafts, count } = view;
    const workItemCards = lane.id === 'ready' ? queueOrder(lane.workItems) : lane.workItems;
    return (
      <section
        key={lane.id}
        aria-label={lane.label}
        data-testid={`company-lane-${lane.id}`}
        data-lane={lane.id}
        className={`company-lane relative min-h-0 min-w-0 ${fill ? 'flex-1' : ''}`}
        style={style}
      >
        <div className="company-lane-body flex min-h-0 min-w-0 flex-1 flex-col">
          <header className="flex flex-col gap-1 px-2 pt-1.5 pb-1">
            <div className="flex min-h-8 flex-wrap items-center gap-x-2 gap-y-1">
              <h3
                title={COMPANY_LANE_OWNERS[lane.id]}
                className="flex min-w-0 flex-1 items-center gap-1.5 text-sm font-semibold text-text"
              >
                <Icon name={COMPANY_LANE_ICONS[lane.id]} className="text-[var(--lane-color)]" />
                <span className="truncate">{lane.label}</span>
                <span className="ui-count">{count}</span>
              </h3>
              {(lane.id === 'failed' || lane.id === 'done') &&
                lane.workItems.length > 0 &&
                (clearing === lane.id ? (
                  <span className="flex flex-wrap gap-1.5">
                    <CompanyButton size="sm" variant="danger" onClick={() => void clearLane(lane)}>
                      Xoá {lane.workItems.length} việc
                    </CompanyButton>
                    <CompanyButton size="sm" onClick={() => setClearing(null)}>
                      Thôi
                    </CompanyButton>
                  </span>
                ) : (
                  <IconButton icon="trash" label="Xoá hết" onClick={() => setClearing(lane.id)} />
                ))}
            </div>
            {clearNotice?.lane === lane.id && (
              <Note tone="warn">
                <span className="min-w-0 flex-1">{clearNotice.text}</span>
                <CompanyButton size="sm" onClick={() => setClearNotice(null)}>
                  Đóng
                </CompanyButton>
              </Note>
            )}
          </header>
          <div className="flex min-h-0 flex-1 flex-col gap-1.5 overflow-y-auto p-1.5">
            {count === 0 && (
              <p className="px-2 py-3 text-center text-xs text-text-muted">
                Chưa có việc nào ở cột này.
              </p>
            )}
            {extra[lane.id]}
            {drafts.map((prompt, index) => (
              <PlanningCard
                key={prompt.promptId}
                prompt={prompt}
                index={index}
                onSelect={() => prompt.session && onSelectSession(prompt.session.id)}
                onMenu={onMenu}
                folder={identityOf(prompt.promptId)}
              />
            ))}
            {lane.cards.map((card, index) => (
              <TaskCard
                key={card.taskId}
                card={card}
                index={index}
                onSelect={() => onSelectTask(card.taskId)}
                onMenu={onMenu}
                folder={identityOf(card.taskId)}
              />
            ))}
            {workItemCards.map((card, index) => (
              <WorkItemCard
                key={workItemKey(card)}
                card={card}
                index={drafts.length + lane.cards.length + index}
                now={now}
                selected={
                  selectedWorkItem !== null &&
                  selectedWorkItem.id === card.id &&
                  selectedWorkItem.workspacePath === card.workspacePath
                }
                onMenu={onMenu}
                onOpen={() => onOpenWorkItem({ id: card.id, workspacePath: card.workspacePath })}
              />
            ))}
            {lane.cloudIssues.map((card, index) => (
              <CloudIssueCard
                key={`${card.workspacePath}:${card.issue.issue}`}
                card={card}
                index={drafts.length + lane.cards.length + lane.workItems.length + index}
                client={client}
              />
            ))}
            {lane.squads.map((card, index) => (
              <SquadRunCard
                key={squadRunKey(card)}
                card={card}
                index={
                  drafts.length +
                  lane.cards.length +
                  lane.workItems.length +
                  lane.cloudIssues.length +
                  index
                }
                selected={
                  selectedSquad !== null &&
                  selectedSquad.runId === card.runId &&
                  selectedSquad.workspacePath === card.workspacePath
                }
                client={client}
                onOpen={() => onOpenSquad({ runId: card.runId, workspacePath: card.workspacePath })}
                onMenu={onMenu}
              />
            ))}
            {lane.agents.map((agent, index) => (
              <AgentCard
                key={agent.key}
                card={agent}
                index={
                  drafts.length +
                  lane.cards.length +
                  lane.workItems.length +
                  lane.cloudIssues.length +
                  lane.squads.length +
                  index
                }
                now={now}
                selected={
                  agent.subject.kind === 'herdr'
                    ? agent.subject.paneId === selectedPaneId
                    : agent.subject.kind === 'cloud'
                      ? agent.key === selectedCloudId
                      : agent.subject.sessionId === selectedSessionId
                }
                onOpen={() => openAgent(agent.subject)}
                onMenu={onMenu}
                changes={changesFor(agent)}
                onOpenChanges={onOpenChanges}
                folder={
                  agent.subject.kind === 'session' ? identityOf(agent.subject.sessionId) : null
                }
              />
            ))}
          </div>
        </div>
      </section>
    );
  }

  return (
    <div
      ref={boardRef}
      className="relative flex min-h-0 min-w-0 flex-1 flex-col"
      style={BOARD_MOTION_VARS}
      data-testid="company-board"
    >
      <FlowStrip
        flow={flow}
        settings={
          squadFolder === null ? null : (
            <SquadSettingsButton
              key={squadFolder.workspacePath}
              client={client}
              workspacePath={squadFolder.workspacePath}
              settings={squadFolder.settings}
              claudeStatus={squadFolder.claudeStatus}
              claudeMcpServers={squadFolder.claudeMcpServers}
            />
          )
        }
      />
      {mode === 'phone' ? (
        <>
          <div
            role="group"
            aria-label="Chọn cột việc"
            className="ui-tabs mx-1.5 mt-1.5 grid auto-cols-fr grid-flow-col"
          >
            {views.map(({ lane, count }) => (
              <button
                key={lane.id}
                type="button"
                aria-pressed={lane.id === shownLane}
                aria-label={`${lane.label}, ${count} việc`}
                onClick={() => setPickedLane(lane.id)}
                className="ui-tab touch-target min-w-0 flex-col !gap-0.5 !px-0 py-1"
              >
                <Icon name={COMPANY_LANE_ICONS[lane.id]} className="text-sm" />
                <span className="text-2xs font-semibold tabular-nums">{count}</span>
              </button>
            ))}
          </div>
          <div
            className="flex min-h-0 min-w-0 flex-1 flex-col p-1.5"
            data-testid="company-lane-swipe"
            onPointerDown={onSwipeStart}
            onPointerUp={onSwipeEnd}
            onPointerCancel={cancelSwipe}
          >
            {views
              .filter((view) => view.lane.id === shownLane)
              .map((view) => renderLane(view, true))}
          </div>
        </>
      ) : (
        <div
          ref={lanesRef}
          className="company-lanes flex min-h-0 flex-1 flex-col gap-1.5 overflow-hidden p-1.5"
          data-testid="company-lanes"
          data-layout={mode}
        >
          {packing.rows.map((row) => (
            <div key={row.join(',')} className="flex min-h-0 min-w-0 flex-1 gap-1.5">
              {row.map((index) => {
                const view = views[index];
                if (view === undefined) return null;
                return renderLane(view, false, { flex: '0 0 auto', width: packing.width });
              })}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
