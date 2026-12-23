/**
 * UsageAccountCard: one account's limits. The header names the account and its provider and carries
 * a status chip; each limit is a row, and a row that reports a share opens its history beneath it.
 * The footer says when the report was taken.
 */

import { useState } from 'react';

import type {
  QuotaSnapshot,
  QuotaWindow,
  UsageHistoryEntry,
} from '../../../../../core/src/messages.js';
import { formatClock } from '../../usage/usageFormat.js';
import { buildHistorySeries } from '../../usage/usageHistory.js';
import { windowName } from '../../usage/usageLabels.js';
import { accountTitle, entryRecordsWindow, snapshotStatusLabel } from '../../usage/usageLimits.js';
import { Chip, type Tone } from '../ui.js';
import { UsageLimitRow } from './UsageLimitRow.js';
import { UsageSparkline } from './UsageSparkline.js';
import { parseTime } from './usageTime.js';

/** The history a card draws from: the entries with their span, or the reason there are none. */
export type HistoryPanel =
  { entries: readonly UsageHistoryEntry[]; sinceMs: number; endMs: number } | { note: string };

const STATUS_TONE: Record<QuotaSnapshot['status'], Tone> = {
  available: 'good',
  stale: 'warn',
  unsupported: 'plain',
  unauthenticated: 'plain',
  error: 'bad',
};

interface UsageAccountCardProps {
  snapshot: QuotaSnapshot;
  history: HistoryPanel;
}

export function UsageAccountCard({ snapshot, history }: UsageAccountCardProps) {
  const [openId, setOpenId] = useState<string | null>(null);
  const fetchedAt = parseTime(snapshot.fetchedAt);
  return (
    <article className="ui-group">
      <header className="flex min-w-0 items-center gap-3">
        <div className="ui-words">
          <h3 className="ui-name">{accountTitle(snapshot)}</h3>
          <p className="ui-meta">{snapshot.provider}</p>
        </div>
        <Chip tone={STATUS_TONE[snapshot.status]}>{snapshotStatusLabel(snapshot.status)}</Chip>
      </header>
      {snapshot.note ? <p className="text-xs text-text-muted">{snapshot.note}</p> : null}
      {snapshot.windows.length > 0 && (
        <div className="flex flex-col gap-1">
          {snapshot.windows.map((quotaWindow) => (
            <UsageLimitRow
              key={quotaWindow.id}
              quotaWindow={quotaWindow}
              expanded={openId === quotaWindow.id}
              onToggle={() => setOpenId(openId === quotaWindow.id ? null : quotaWindow.id)}
              detail={
                <HistoryDetail quotaWindow={quotaWindow} snapshot={snapshot} history={history} />
              }
            />
          ))}
        </div>
      )}
      {fetchedAt !== null && (
        <p className="text-xs text-text-muted">Lấy lúc {formatClock(fetchedAt)}</p>
      )}
    </article>
  );
}

interface HistoryDetailProps {
  quotaWindow: QuotaWindow;
  snapshot: QuotaSnapshot;
  history: HistoryPanel;
}

/** One limit's history over the chosen window, drawn only while its row is open. */
function HistoryDetail({ quotaWindow, snapshot, history }: HistoryDetailProps) {
  if ('note' in history) return <p className="ui-meta">{history.note}</p>;
  const [series] = buildHistorySeries(
    history.entries.filter((entry) => entryRecordsWindow(entry, snapshot, quotaWindow.id)),
    history.sinceMs,
  );
  if (series === undefined) {
    return (
      <p className="text-xs text-text-muted">
        Chưa có mẫu nào cho giới hạn này trong khoảng đã chọn.
      </p>
    );
  }
  return (
    <UsageSparkline
      series={series}
      label={windowName(quotaWindow)}
      sinceMs={history.sinceMs}
      endMs={history.endMs}
    />
  );
}
