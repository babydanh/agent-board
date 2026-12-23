/**
 * ActivityCounts: how many agents are working, waiting on the user, idle, and
 * failed (only when there are some), across companies and herdr. The sidebar
 * draws them as chips under its title; the collapsed rail draws them as a stack.
 */

import { ACTIVITY_LABELS, type ActivityCounts } from '../agentSidebarView.js';
import { StatusDot } from './StatusDot.js';
import type { Tone } from './ui.js';

type ActivityKey = keyof ActivityCounts;

/** The order the counts read in: what moves, what needs you, what rests, what failed. */
const ACTIVITY_KEYS: readonly ActivityKey[] = ['working', 'needs', 'idle', 'error'];

/** A clean board shows three counts; the failed count joins only when there is one. */
function shownKeys(counts: ActivityCounts): ActivityKey[] {
  return ACTIVITY_KEYS.filter((key) => key !== 'error' || counts[key] > 0);
}

const COUNT_TONE: Readonly<Record<ActivityKey, Tone>> = {
  working: 'good',
  needs: 'warn',
  idle: 'plain',
  error: 'bad',
};

export function ActivityChips({ counts }: { counts: ActivityCounts }) {
  return (
    <p
      aria-label="Tóm tắt hoạt động"
      data-testid="activity-counts"
      className="flex flex-wrap gap-1 px-2.5 py-1.5"
    >
      {shownKeys(counts).map((key) => (
        <span key={key} className="ui-chip" data-tone={counts[key] > 0 ? COUNT_TONE[key] : 'plain'}>
          <StatusDot tone={key} />
          <strong className="tabular-nums">{counts[key]}</strong>
          <span>{ACTIVITY_LABELS[key]}</span>
        </span>
      ))}
    </p>
  );
}

export function ActivityStack({ counts }: { counts: ActivityCounts }) {
  return (
    <div data-testid="rail-counts" className="flex flex-col items-center gap-1 px-1 py-2 text-xs">
      {shownKeys(counts).map((key) => (
        <span
          key={key}
          title={`${ACTIVITY_LABELS[key]}: ${counts[key]}`}
          className="inline-flex items-center gap-1 tabular-nums text-text"
        >
          <StatusDot tone={key} />
          {counts[key]}
        </span>
      ))}
    </div>
  );
}
