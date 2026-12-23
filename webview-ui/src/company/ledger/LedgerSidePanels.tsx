/**
 * LedgerSidePanels: the read-only context around the graph: notices no session has
 * picked up, work left in checkouts, overlap scan status, folders never scanned, writes
 * to main, and the spam rule in force. Nothing here acts on the data.
 */

import type { LedgerView } from '../../../../core/src/messages.js';
import { Chip, Group } from '../components/ui.js';
import { LedgerFace } from './LedgerFace.js';
import {
  fileName,
  formatRelativeTime,
  pendingFlags,
  scanLabel,
  sessionTitle,
  shortSessionId,
} from './ledgerFormat.js';

export function LedgerSidePanels({ view }: { view: LedgerView }) {
  return (
    <div className="flex flex-col gap-2">
      <details className="ui-group">
        <summary className="ledger-summary !text-base !text-text">
          Tin chưa được nhận
          <span className="ui-count">{view.notices.length}</span>
        </summary>
        {view.notices.length === 0 ? (
          <p className="text-xs text-text-muted">Không có tin chờ.</p>
        ) : (
          <ul className="ui-list">
            {view.notices.map((notice) => (
              <li
                key={notice.id}
                className="ui-row !px-0"
                title={`${nameOf(view, notice.fromSession)} → ${nameOf(view, notice.toSession)}: ${notice.content}`}
              >
                <Face view={view} sessionId={notice.toSession} />
                <span className="ui-words">
                  <span className="ui-name">
                    {nameOf(view, notice.fromSession)} → {nameOf(view, notice.toSession)}
                  </span>
                  <span className="ui-meta">{notice.content}</span>
                </span>
              </li>
            ))}
          </ul>
        )}
      </details>

      <Group title="Việc chưa xong" count={view.pending.length}>
        {view.pending.length === 0 ? (
          <p className="text-xs text-text-muted">Không checkout nào còn việc dở dang.</p>
        ) : (
          <ul className="ui-list !gap-2">
            {view.pending.map((item) => (
              <li key={item.checkout} className="flex gap-2 text-xs">
                <Face view={view} sessionId={item.sessionId} />
                <div className="min-w-0 flex-1">
                  <p className="truncate text-text">
                    {fileName(item.checkout)}
                    {item.branch !== null && (
                      <span className="ml-2 font-mono text-text-muted">{item.branch}</span>
                    )}
                  </p>
                  <p className="flex flex-wrap gap-1 py-0.5">
                    {pendingFlags(item).map((flag) => (
                      <Chip key={flag}>{flag}</Chip>
                    ))}
                  </p>
                  <p className="text-text-muted">
                    {nameOf(view, item.sessionId)}, {formatRelativeTime(item.ts, view.generatedAt)}
                    {item.hasRemote ? '' : ', chưa có remote'}
                  </p>
                </div>
              </li>
            ))}
          </ul>
        )}
      </Group>

      <Group title="Quét trùng lặp">
        {view.overlaps.length === 0 ? (
          <p className="text-xs text-text-muted">Chưa có lần quét nào.</p>
        ) : (
          <ul className="ui-list !gap-2">
            {view.overlaps.map((scan) => {
              const repoName =
                view.repos.find((item) => item.repo === scan.repo)?.name ?? scan.repo;
              return (
                <li key={scan.repo} className="text-xs">
                  <p className="flex items-center justify-between gap-2">
                    <span className="truncate text-text">{repoName}</span>
                    <span className="shrink-0 text-text-muted">{scanLabel(scan)}</span>
                  </p>
                  {!scan.complete && (
                    <p className="text-warning">Chưa quét hết: không được coi là sạch.</p>
                  )}
                  {scan.pending.length > 0 && (
                    <p className="break-words text-text-muted">
                      Đang chờ: {scan.pending.join(', ')}
                    </p>
                  )}
                  {scan.error !== null && <p className="text-danger">{scan.error}</p>}
                </li>
              );
            })}
          </ul>
        )}
      </Group>

      <Group title="Thư mục chưa quét" count={view.unscannedFolders.length}>
        {view.unscannedFolders.length === 0 ? (
          <p className="text-xs text-text-muted">Mọi thư mục đều đã được quét.</p>
        ) : (
          <ul className="ui-list">
            {view.unscannedFolders.map((folder) => (
              <li
                key={folder.path}
                title={folder.path}
                className="truncate font-mono text-xs text-text-muted"
              >
                {folder.path}
              </li>
            ))}
          </ul>
        )}
      </Group>

      <Group title="Ghi trực tiếp vào main" count={view.mainWrites.length}>
        {view.mainWrites.length === 0 ? (
          <p className="text-xs text-text-muted">Không ghi nào vào main.</p>
        ) : (
          <ul className="ui-list !gap-2">
            {view.mainWrites.map((write, index) => (
              <li key={`${write.ts}|${write.sessionId}|${index}`} className="flex gap-2 text-xs">
                <Face view={view} sessionId={write.sessionId} />
                <div className="min-w-0 flex-1">
                  <p className="flex justify-between gap-2">
                    <span className="truncate text-text">{nameOf(view, write.sessionId)}</span>
                    <span className="shrink-0 text-text-muted">
                      {formatRelativeTime(write.ts, view.generatedAt)}
                    </span>
                  </p>
                  <p className="truncate font-mono text-text-muted">
                    {write.tool ?? '?'} {write.path ?? ''}
                  </p>
                  {write.intent !== null && <p className="text-text-secondary">{write.intent}</p>}
                </div>
              </li>
            ))}
          </ul>
        )}
      </Group>

      <p className="px-4 text-xs text-text-muted">
        Ngưỡng spam: {view.spamRule.callsPerWindow} lượt gọi trong {view.spamRule.windowMinutes}{' '}
        phút; {view.spamRule.sameIntentPerWindow} lượt cùng một việc; xét{' '}
        {view.spamRule.lookbackMinutes} phút gần nhất.
      </p>
    </div>
  );
}

function nameOf(view: LedgerView, sessionId: string | null): string {
  if (sessionId === null) return 'hệ thống';
  const session = view.sessions.find((item) => item.sessionId === sessionId);
  return session === undefined ? shortSessionId(sessionId) : sessionTitle(session);
}

/** The face of the session a line names; the system, which has none, wears none. */
function Face({ view, sessionId }: { view: LedgerView; sessionId: string | null }) {
  if (sessionId === null) return null;
  const session = view.sessions.find((item) => item.sessionId === sessionId);
  return <LedgerFace sessionId={sessionId} session={session} />;
}
