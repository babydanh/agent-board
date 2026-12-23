import { type ReactNode, useEffect } from 'react';

import type { LedgerFileTouch } from '../../../../core/src/messages.js';
import { relativeTimeVi } from '../agentSidebarView.js';
import { useNow } from '../useNow.js';
import { ledgerStore } from './ledgerClient.js';
import { LedgerFace } from './LedgerFace.js';
import type { LedgerState } from './ledgerStore.js';

export function LedgerFileHistory({
  ledger,
  absolutePath,
}: {
  ledger: LedgerState;
  absolutePath: string;
}) {
  const history = ledger.fileHistory;
  useEffect(() => {
    if (history?.path !== absolutePath) ledgerStore.requestFileHistory(absolutePath);
  }, [absolutePath, history?.path]);

  if (history === null || history.path !== absolutePath || history.status === 'loading') {
    return (
      <Shell>
        <p role="status" className="text-xs text-text-muted">
          Đang tải lịch sử…
        </p>
      </Shell>
    );
  }
  if (history.status === 'failed') {
    return (
      <Shell>
        <p role="status" className="text-xs text-text-muted">
          {history.reason ?? 'Không tải được lịch sử file.'}
        </p>
      </Shell>
    );
  }
  return (
    <Shell>
      {history.entries.length === 0 ? (
        <p className="text-xs text-text-muted">Chưa có hoạt động trong 7 ngày.</p>
      ) : (
        <ul className="ui-list">
          {history.entries.map((entry, index) => (
            <HistoryEntry key={`${entry.ts}-${entry.sessionId}-${index}`} entry={entry} />
          ))}
        </ul>
      )}
    </Shell>
  );
}

function Shell({ children }: { children: ReactNode }) {
  return (
    <section aria-label="Lịch sử file" className="ui-section">
      <h4 className="ui-section-title">Lịch sử file</h4>
      {children}
    </section>
  );
}

function HistoryEntry({ entry }: { entry: LedgerFileTouch }) {
  const time = relativeTimeVi(entry.ts, useNow()) ?? 'không rõ thời gian';
  const agent = entry.agentName ?? entry.agentKind ?? 'Agent không rõ';
  return (
    <li className="flex items-center gap-2 text-xs" title={entry.intent ?? undefined}>
      <LedgerFace sessionId={entry.sessionId} />
      <span className="shrink-0 text-text">{agent}</span>
      <span className="min-w-0 flex-1 truncate text-text-muted">
        {entry.branch !== null && <span className="mr-2 font-mono">{entry.branch}</span>}
        {entry.intent}
      </span>
      <span className="ui-count shrink-0">{time}</span>
    </li>
  );
}
