/**
 * WorkItemReviewChips: the review-stage chips a work item shows on its board card, its drawer and
 * its squad row: the judge's state, the items it overlaps, and whether its assignee is parked.
 * Each chip reads what the server holds; a chip the server does not send is left out.
 */

import { type JudgeChip, PARKED_BADGE_TEXT, type ReviewChipTone } from '../workItemReviewView.js';

/** The kit's chip tone for each judge tone. */
const CHIP_TONE: Readonly<Record<ReviewChipTone, string>> = {
  muted: 'plain',
  warning: 'warn',
  danger: 'bad',
  success: 'good',
};

export interface WorkItemReviewChipsProps {
  /** The judge's chip, or null when the judge shows nothing on this item. */
  judge: JudgeChip | null;
  /** The conflict chip's words, or null when the item overlaps nothing. */
  conflictText: string | null;
  /** Whether the item's assignee is a squad session the server reports as parked. */
  parked: boolean;
  className?: string;
}

export function WorkItemReviewChips({
  judge,
  conflictText,
  parked,
  className,
}: WorkItemReviewChipsProps) {
  if (judge === null && conflictText === null && !parked) return null;
  return (
    <span
      data-testid="work-item-review-chips"
      className={`flex min-w-0 flex-wrap items-center gap-1 ${className ?? ''}`}
    >
      {judge !== null && (
        <span data-testid="work-item-judge" className="ui-chip" data-tone={CHIP_TONE[judge.tone]}>
          <span>{judge.text}</span>
        </span>
      )}
      {conflictText !== null && (
        <span data-testid="work-item-conflicts" className="ui-chip" data-tone="warn">
          <span>{conflictText}</span>
        </span>
      )}
      {parked && (
        <span data-testid="work-item-parked" className="ui-chip">
          <span>{PARKED_BADGE_TEXT}</span>
        </span>
      )}
    </span>
  );
}
