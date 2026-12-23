/**
 * WorkItemCard: one work item on the board. The card reads what the server holds for the item:
 * its heading, who holds it and in which repo, why it waits, and where a queued item stands. Its
 * folder, role, areas and squad stay in the drawer, so a card is a few words, not a row of tags.
 * A click opens the drawer on the item, which carries the actions.
 */

import type { AgentMenuRequest } from '../agentMenu.js';
import { relativeTimeVi } from '../agentSidebarView.js';
import type { BoardWorkItem } from '../boardView.js';
import { useAgentMenuGestures } from '../useAgentMenuGestures.js';
import { conflictText, judgeChipFor } from '../workItemReviewView.js';
import {
  AUTO_ASSIGNEE_LABEL,
  blockerChip,
  blockerSentence,
  deliveryChip,
  PANE_CLOSED_LABEL,
  repoShortName,
  statusWordVi,
  WORK_ITEM_CLOUD_LABELS,
  workItemInterruptedNote,
  workItemKey,
  workItemProgressLine,
} from '../workItemView.js';
import { AgentFace } from './AgentFace.js';
import type { DotTone } from './StatusDot.js';
import { WorkItemReviewChips } from './WorkItemReviewChips.js';

export interface WorkItemCardProps {
  card: BoardWorkItem;
  /** The card's place in the board's flight order, after the cards above it. */
  index: number;
  now: number;
  selected: boolean;
  onOpen: () => void;
  onMenu: (request: AgentMenuRequest) => void;
}

const DELIVERY_TONE = {
  warning: 'text-warning',
  muted: 'text-text-muted',
  caution: 'text-caution',
  success: 'text-status-success',
} as const;

/** The mood of the holder's face, by where the item stands. */
const FACE_TONE: Readonly<Record<BoardWorkItem['status'], DotTone>> = {
  queued: 'idle',
  running: 'working',
  needs_input: 'needs',
  review: 'needs',
  done: 'done',
  failed: 'error',
};

export function WorkItemCard({ card, index, now, selected, onOpen, onMenu }: WorkItemCardProps) {
  const triggers = useAgentMenuGestures<HTMLButtonElement>(
    { kind: 'workItem', id: card.id, workspacePath: card.workspacePath },
    onMenu,
  );
  const updated = relativeTimeVi(card.updatedAt, now);
  const chip = blockerChip(card);
  const sentence = blockerSentence(card.blocker);
  const repoName = card.repo === null ? '' : repoShortName(card.repo);
  const reasonTone =
    card.status === 'failed' ? 'bad' : card.status === 'needs_input' ? 'warn' : undefined;
  const held =
    card.status !== 'queued' &&
    card.assignee !== AUTO_ASSIGNEE_LABEL &&
    card.assignee !== PANE_CLOSED_LABEL;
  const progress = workItemProgressLine(card);
  const interrupted = workItemInterruptedNote(card);
  // While an agent works, its branch is in flux: the chip only speaks once the item has stopped.
  const delivery =
    card.status === 'running' || card.status === 'queued' ? null : deliveryChip(card.delivery, now);
  // A finished item's pane closing is expected: saying so would only repeat on every done card.
  const showAssignee = !(
    card.assignee === PANE_CLOSED_LABEL &&
    (card.status === 'done' || card.status === 'failed')
  );
  return (
    <>
      <button
        type="button"
        onClick={onOpen}
        aria-pressed={selected}
        {...triggers}
        title={`${statusWordVi(card.status)} · ${card.assignee}`}
        data-testid="work-item-card"
        data-work-item-id={card.id}
        data-flight-key={`work:${workItemKey(card)}`}
        data-lane={card.lane}
        data-index={index}
        className="company-card kb cursor-pointer"
      >
        {held && (
          <span className="kb-face">
            <AgentFace
              id={card.holderId ?? card.claudeRun?.sessionId ?? card.assignee}
              tone={card.parked ? 'parked' : FACE_TONE[card.status]}
            />
          </span>
        )}
        <span className="kb-words">
          <span className="kb-title">
            <span
              className="font-medium tabular-nums text-text-muted"
              data-testid="work-item-sequence"
            >
              #{card.sequence}
            </span>{' '}
            {card.head === '' ? 'Việc chưa có nội dung' : card.head}
          </span>
          <span className="kb-meta">
            {showAssignee && <span>{card.assignee}</span>}
            {repoName !== '' && (
              <span data-testid="work-item-repo" title={card.repo ?? undefined}>
                {repoName}
              </span>
            )}
            {updated !== null && <span>{updated}</span>}
          </span>
          {(card.cloud != null || chip !== null || delivery !== null) && (
            <span className="kb-meta">
              {card.cloud != null && <span>{WORK_ITEM_CLOUD_LABELS[card.cloud.state]}</span>}
              {chip !== null && (
                <span
                  data-testid="work-item-blocker"
                  className={chip.tone === 'danger' ? 'text-danger' : undefined}
                >
                  {chip.text}
                </span>
              )}
              {delivery !== null && (
                <span
                  data-testid="work-item-delivery"
                  title={
                    delivery.stale === null
                      ? delivery.nextStep
                      : `${delivery.nextStep} (${delivery.stale})`
                  }
                  className={DELIVERY_TONE[delivery.tone]}
                >
                  {delivery.text}
                  {delivery.stale !== null && ' (cũ)'}
                </span>
              )}
            </span>
          )}
          {chip !== null && sentence !== null && (
            <span data-testid="work-item-blocker-reason" className="kb-text">
              {sentence}
            </span>
          )}
          <WorkItemReviewChips
            judge={judgeChipFor(card)}
            conflictText={conflictText(card.conflicts)}
            parked={card.parked}
          />
          {progress !== null && (
            <span data-testid="work-item-progress" title={progress} className="kb-text">
              {progress}
            </span>
          )}
          {interrupted !== null && (
            <span data-testid="work-item-interrupted" className="kb-text" data-tone="warn">
              {interrupted}
            </span>
          )}
          {card.reason !== null && (
            <span className="kb-text" data-tone={reasonTone}>
              {card.reason}
            </span>
          )}
        </span>
      </button>
      {card.cloud != null && (
        <a
          href={card.cloud.url}
          target="_blank"
          rel="noreferrer"
          data-testid="work-item-cloud-link"
          className="mx-2.5 block truncate text-xs text-text-muted hover:text-text hover:underline"
        >
          Issue #{card.cloud.issue}, {WORK_ITEM_CLOUD_LABELS[card.cloud.state]}
        </a>
      )}
    </>
  );
}
