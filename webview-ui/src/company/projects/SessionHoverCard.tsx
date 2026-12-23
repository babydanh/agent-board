/**
 * SessionHoverCard: what a session row hides, shown beside it while the pointer rests on it. The
 * session's first request and the user's newest messages (up to five, newest first), the task in
 * hand, the todo progress, what blocks it, the code it changed, and one verdict line.
 */

import type { ReactNode } from 'react';
import { createPortal } from 'react-dom';

import type { ProjectTreeNode } from '../../../../core/src/messages.js';
import { Icon } from '../components/Icon.js';
import { Chip } from '../components/ui.js';
import type { IconName } from '../iconNames.js';
import { sessionVerdict } from './sessionHover.js';

const CARD_WIDTH_PX = 320;
const GAP_PX = 8;
/** Room kept below the card's top so a row near the bottom does not push it off screen; five prompts make it tall. */
const CARD_ROOM_PX = 420;

export interface SessionHoverCardProps {
  readonly node: ProjectTreeNode;
  /** The row's box: the card opens to its right. */
  readonly anchor: DOMRect;
  /** The branch it works on; main is left out by the caller. */
  readonly where?: string;
  /** The checkout row it sits under, for its changed lines. */
  readonly checkout?: ProjectTreeNode;
  readonly stateLabel?: string;
  readonly running: boolean;
}

export function SessionHoverCard({
  node,
  anchor,
  where,
  checkout,
  stateLabel,
  running,
}: SessionHoverCardProps) {
  const progress = node.progress;
  const left = Math.min(anchor.right + GAP_PX, window.innerWidth - CARD_WIDTH_PX - GAP_PX);
  const top = Math.max(GAP_PX, Math.min(anchor.top, window.innerHeight - CARD_ROOM_PX));
  const added = node.additions ?? 0;
  const removed = node.deletions ?? 0;
  const kind = node.agentKind === 'herdr' ? undefined : node.agentKind;
  // The first request already has its own line: the newest prompts list the others.
  const recent = (node.recentRequests ?? []).filter((text) => text !== node.request);
  // The portal leaves the board's DOM: the company-ui scope brings its text sizes and colours along.
  return createPortal(
    <div
      role="tooltip"
      className="company-ui ui-menu pointer-events-none fixed z-50 gap-1.5 p-3 text-xs text-text-secondary shadow-lg"
      style={{ left, top, width: CARD_WIDTH_PX, maxWidth: `calc(100vw - ${GAP_PX * 2}px)` }}
    >
      {(kind !== undefined || stateLabel !== undefined || where !== undefined) && (
        <p className="flex min-w-0 flex-wrap gap-1">
          {stateLabel !== undefined && <Chip>{stateLabel}</Chip>}
          {kind !== undefined && <Chip>{kind}</Chip>}
          {where !== undefined && (
            <Chip>
              <span className="font-mono">{where}</span>
            </Chip>
          )}
        </p>
      )}
      {node.request !== undefined && (
        <Line icon="flag" className="text-text">
          {node.request}
        </Line>
      )}
      {recent.length > 0 ? (
        <>
          <p className="text-text-muted">
            {recent.length === 1 ? 'Câu gần nhất' : `${recent.length} câu gần nhất`}
          </p>
          {recent.map((text, index) => (
            <Line key={index} icon="chevron-right">
              {text}
            </Line>
          ))}
        </>
      ) : (
        node.lastRequest !== undefined && (
          <Line icon="chevron-right">Mới nhất: {node.lastRequest}</Line>
        )
      )}
      {progress?.current !== undefined && <Line icon="play">{progress.current}</Line>}
      {progress !== undefined && (
        <span className="flex items-center gap-2">
          <span aria-hidden="true" className="ui-meter h-1 flex-1">
            <span
              className="block bg-status-success"
              style={{ width: `${Math.round((progress.done / progress.total) * 100)}%` }}
            />
          </span>
          <span className="shrink-0 tabular-nums">
            {progress.done}/{progress.total}
          </span>
        </span>
      )}
      {progress?.blocked !== undefined && (
        <Line icon="alert-triangle" className="text-status-error">
          Kẹt: {progress.blocked}
        </Line>
      )}
      {/* The session's own lines: the files it edited that are still uncommitted. */}
      {(added > 0 || removed > 0) && (
        <Line icon="diff">
          <span className="text-status-success">+{added}</span>{' '}
          <span className="text-status-error">−{removed}</span>
          {checkout?.dirty === true && <span className="ml-2 text-warning">chưa commit</span>}
        </Line>
      )}
      <p className="rounded-[10px] bg-well px-2 py-1.5 text-text">
        {sessionVerdict(progress, running)}
      </p>
    </div>,
    document.body,
  );
}

/** One fact, cut to two lines: the card stays a glance, the row's drawer has the rest. */
function Line({
  icon,
  className = '',
  children,
}: {
  icon: IconName;
  className?: string;
  children: ReactNode;
}) {
  return (
    <p className={`flex gap-1.5 ${className}`}>
      <Icon name={icon} className="mt-0.5 shrink-0" />
      <span className="line-clamp-2 min-w-0 flex-1 break-words">{children}</span>
    </p>
  );
}
