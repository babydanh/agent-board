/**
 * LedgerDetailPanel: what the selected branch, conflict, or session is, and the actions
 * the ledger allows on it: read a changed file's diff, send a message, open the board
 * session. Nothing here changes a checkout.
 */

import type {
  LedgerOverlapConflict,
  LedgerOverlapHunk,
  LedgerSession,
  LedgerView,
  LedgerWorktree,
} from '../../../../core/src/messages.js';
import { CompanyButton } from '../components/CompanyButton.js';
import { Icon } from '../components/Icon.js';
import { Chip, IconButton, Note, RowWords, Section } from '../components/ui.js';
import { ledgerStore } from './ledgerClient.js';
import { LedgerFace } from './LedgerFace.js';
import {
  aheadLabel,
  behindLabel,
  dirtyLabel,
  formatRelativeTime,
  presenceLabel,
  scanLabel,
  sessionTitle,
} from './ledgerFormat.js';
import { boardSessionFor, type BoardSessionIndex } from './ledgerMapping.js';
import { LedgerMessageForm, type LedgerMessageTarget } from './LedgerMessageForm.js';
import type { ResolvedSelection } from './ledgerSelection.js';
import type { LedgerDiffView, LedgerState } from './ledgerStore.js';

type ConflictSelection = Extract<ResolvedSelection, { kind: 'conflict' }>;

export interface LedgerDetailPanelProps {
  ledger: LedgerState;
  view: LedgerView;
  resolved: ResolvedSelection;
  boardSessions: BoardSessionIndex;
  onOpenBoardSession: (sessionId: string) => void;
  /** Shown as a close button in the header; a sheet that already has one omits it. */
  onClose?: () => void;
}

export function LedgerDetailPanel({
  ledger,
  view,
  resolved,
  boardSessions,
  onOpenBoardSession,
  onClose,
}: LedgerDetailPanelProps) {
  return (
    <section aria-label="Chi tiết" className="ui-group">
      <header className="ui-group-head">
        {resolved.kind === 'session' && (
          <LedgerFace sessionId={resolved.session.sessionId} session={resolved.session} />
        )}
        <h2 className="ui-group-title">
          <span className="min-w-0 truncate" title={titleOf(resolved)}>
            {titleOf(resolved)}
          </span>
        </h2>
        {onClose !== undefined && (
          <IconButton icon="close" label="Đóng chi tiết" onClick={onClose} />
        )}
      </header>
      {resolved.kind === 'branch' && (
        <BranchDetail ledger={ledger} view={view} worktree={resolved.worktree} />
      )}
      {resolved.kind === 'conflict' && <ConflictDetail resolved={resolved} view={view} />}
      {resolved.kind === 'session' && (
        <SessionDetail
          ledger={ledger}
          view={view}
          session={resolved.session}
          boardKey={boardSessionFor(resolved.session.sessionId, boardSessions)}
          onOpenBoardSession={onOpenBoardSession}
        />
      )}
    </section>
  );
}

function titleOf(resolved: ResolvedSelection): string {
  if (resolved.kind === 'branch') return resolved.worktree.name;
  if (resolved.kind === 'conflict') return `${resolved.leftLabel} ↔ ${resolved.rightLabel}`;
  return sessionTitle(resolved.session);
}

function targetLabel(session: LedgerSession): string {
  return `${sessionTitle(session)}${session.live ? '' : ' (đã dừng)'}`;
}

function BranchDetail({
  ledger,
  view,
  worktree,
}: {
  ledger: LedgerState;
  view: LedgerView;
  worktree: LedgerWorktree;
}) {
  const sessions = view.sessions.filter((session) =>
    worktree.sessionIds.includes(session.sessionId),
  );
  const diff = ledger.diff !== null && ledger.diff.worktree === worktree.path ? ledger.diff : null;
  const targets: LedgerMessageTarget[] = sessions.map((session) => ({
    sessionId: session.sessionId,
    label: targetLabel(session),
  }));
  const hiddenDirty = worktree.dirtyCount - worktree.dirtyFiles.length;

  return (
    <>
      <p className="truncate font-mono text-xs text-text-muted" title={worktree.path}>
        {worktree.path}
      </p>
      <dl className="ui-facts">
        <dt>Nhánh</dt>
        <dd className="flex min-w-0 flex-wrap items-center gap-1.5">
          <span className="min-w-0 font-mono break-all">{worktree.branch ?? 'chưa có nhánh'}</span>
          <span className="font-mono text-text-muted">{worktree.head.slice(0, 8)}</span>
        </dd>
        <dt>So với main</dt>
        <dd className="flex flex-wrap items-center gap-1">
          {worktree.isMain ? (
            'checkout chính'
          ) : (
            <>
              <Chip>{aheadLabel(worktree.ahead)}</Chip>
              <Chip>{behindLabel(worktree.behind)}</Chip>
            </>
          )}
          {worktree.merged && <Chip tone="good">đã gộp</Chip>}
          {!worktree.hasUpstream && <Chip>chưa có upstream</Chip>}
        </dd>
        <dt>Thay đổi</dt>
        <dd>{dirtyLabel(worktree.dirtyCount)}</dd>
        <dt>Commit cuối</dt>
        <dd>
          {worktree.lastCommitSubject || '—'}{' '}
          <span className="text-text-muted">
            {formatRelativeTime(worktree.lastCommitAt, view.generatedAt)}
          </span>
        </dd>
      </dl>
      {worktree.gitError !== undefined && <Note tone="bad">{worktree.gitError}</Note>}
      {worktree.dirtyFiles.length > 0 && (
        <Section title="Tệp đã sửa">
          <ul className="ui-list" title="Bấm một tệp để xem thay đổi">
            {worktree.dirtyFiles.map((file) => {
              const picked = diff !== null && diff.path === file.path;
              return (
                <li key={file.path}>
                  <button
                    type="button"
                    aria-pressed={picked}
                    title={file.path}
                    onClick={() => ledgerStore.requestFileDiff(worktree.path, file.path)}
                    className="ui-row min-h-7 py-0.5 font-mono text-xs"
                  >
                    <span className="w-6 shrink-0 text-text-muted">{file.status}</span>
                    <span className="truncate">{file.path}</span>
                  </button>
                </li>
              );
            })}
          </ul>
          {hiddenDirty > 0 && (
            <p className="text-xs text-text-muted">… còn {hiddenDirty} tệp khác.</p>
          )}
          {diff !== null && <DiffView diff={diff} />}
        </Section>
      )}
      <Section title="Phiên làm việc" aside={sessions.length}>
        {sessions.length === 0 ? (
          <p className="text-xs text-text-muted">Chưa có phiên nào trên nhánh này.</p>
        ) : (
          <ul className="ui-list">
            {sessions.map((session) => (
              <li key={session.sessionId} className="ui-row">
                <RowWords
                  lead={<LedgerFace sessionId={session.sessionId} session={session} />}
                  name={sessionTitle(session)}
                  meta={
                    session.lastIntent === null
                      ? presenceLabel(session)
                      : `${presenceLabel(session)}, ${session.lastIntent}`
                  }
                />
              </li>
            ))}
          </ul>
        )}
      </Section>
      <LedgerMessageForm key={worktree.path} targets={targets} sends={ledger.sends} />
    </>
  );
}

function DiffView({ diff }: { diff: LedgerDiffView }) {
  return (
    <div className="flex flex-col gap-1">
      <p className="truncate font-mono text-xs text-text-muted" title={diff.path}>
        {diff.path}
      </p>
      {diff.status === 'loading' && <Note>Đang tải thay đổi…</Note>}
      {diff.status === 'failed' && (
        <Note tone="bad">{diff.reason ?? 'Không đọc được thay đổi.'}</Note>
      )}
      {diff.status === 'done' && diff.diff.trim() === '' && (
        <p className="text-xs text-text-muted">Không có thay đổi so với HEAD.</p>
      )}
      {diff.status === 'done' && diff.diff.trim() !== '' && (
        <pre className="ui-code max-h-64 whitespace-pre">{diff.diff}</pre>
      )}
      {diff.status === 'done' && diff.truncated && (
        <p className="text-xs text-text-muted">Diff bị cắt ngắn.</p>
      )}
    </div>
  );
}

function ConflictDetail({ resolved, view }: { resolved: ConflictSelection; view: LedgerView }) {
  const { scan, leftLabel, rightLabel, conflicts, auto } = resolved;
  const complete = scan.complete;
  return (
    <>
      <p className="flex flex-wrap items-center gap-1.5 text-xs text-text-muted">
        <Chip>{scanLabel(scan)}</Chip>
        {scan.startedAt !== null && (
          <span>quét lúc {formatRelativeTime(scan.startedAt, view.generatedAt)}</span>
        )}
      </p>
      {!complete && (
        <Note tone="warn">
          Quét chưa hoàn tất: danh sách có thể chưa đầy đủ, không được coi là sạch.
        </Note>
      )}
      {scan.error !== null && <Note tone="bad">{scan.error}</Note>}
      {conflicts.length === 0 ? (
        <p className="text-xs text-text-muted">
          {complete ? 'Không có tệp xung đột.' : 'Chưa thấy tệp xung đột trong phần đã quét.'}
        </p>
      ) : (
        conflicts.map((conflict) => (
          <ConflictFile
            key={conflict.file}
            conflict={conflict}
            leftLabel={leftLabel}
            rightLabel={rightLabel}
          />
        ))
      )}
      {auto.length > 0 && (
        <p className="text-xs break-words text-text-muted">Tự gộp được: {auto.join(', ')}</p>
      )}
      {scan.pending.length > 0 && (
        <p className="text-xs break-words text-text-muted">
          Đang chờ quét: {scan.pending.join(', ')}
        </p>
      )}
    </>
  );
}

function ConflictFile({
  conflict,
  leftLabel,
  rightLabel,
}: {
  conflict: LedgerOverlapConflict;
  leftLabel: string;
  rightLabel: string;
}) {
  return (
    <section className="ui-section">
      <h3 className="truncate font-mono text-xs text-text" title={conflict.file}>
        {conflict.file}
      </h3>
      {conflict.hunks.map((hunk) => (
        <HunkView key={hunk.line} hunk={hunk} leftLabel={leftLabel} rightLabel={rightLabel} />
      ))}
    </section>
  );
}

function HunkView({
  hunk,
  leftLabel,
  rightLabel,
}: {
  hunk: LedgerOverlapHunk;
  leftLabel: string;
  rightLabel: string;
}) {
  return (
    <div className="flex flex-col gap-1">
      <p className="text-xs text-text-muted">
        Dòng {hunk.line}
        {hunk.symbol !== '' && <span className="ml-2 font-mono">{hunk.symbol}</span>}
      </p>
      <HunkSide label={leftLabel} lines={hunk.ours} />
      <HunkSide label={rightLabel} lines={hunk.theirs} />
    </div>
  );
}

function HunkSide({ label, lines }: { label: string; lines: string[] }) {
  return (
    <div className="flex flex-col gap-0.5">
      <p className="text-xs text-text-secondary">{label}</p>
      <pre className="ui-code whitespace-pre">{lines.join('\n')}</pre>
    </div>
  );
}

function SessionDetail({
  ledger,
  view,
  session,
  boardKey,
  onOpenBoardSession,
}: {
  ledger: LedgerState;
  view: LedgerView;
  session: LedgerSession;
  boardKey: string | null;
  onOpenBoardSession: (sessionId: string) => void;
}) {
  return (
    <>
      <dl className="ui-facts">
        <dt>Trạng thái</dt>
        <dd className="flex flex-wrap gap-1">
          <Chip>{presenceLabel(session)}</Chip>
          <Chip>{session.state}</Chip>
        </dd>
        <dt>Repo</dt>
        <dd className="flex min-w-0 flex-wrap gap-1.5">
          <span>{session.repo ?? 'không rõ'}</span>
          {session.branch !== null && <span className="font-mono">{session.branch}</span>}
        </dd>
        <dt>Thư mục</dt>
        <dd className="truncate font-mono" title={session.cwd}>
          {session.cwd}
        </dd>
        <dt>Gọi công cụ</dt>
        <dd>
          {session.calls5m} lần / 5 phút, {session.calls30m} lần / 30 phút
        </dd>
        <dt>Gọi gần nhất</dt>
        <dd>{formatRelativeTime(session.lastCallAt, view.generatedAt)}</dd>
        <dt>Việc gần nhất</dt>
        <dd>{session.lastIntent ?? '—'}</dd>
      </dl>
      {session.spamming && (
        <p role="status" className="ui-note" data-tone="bad">
          Phiên này đang spam: {session.spamReason ?? 'vượt ngưỡng gọi.'}
        </p>
      )}
      {boardKey !== null && (
        <CompanyButton
          type="button"
          onClick={() => onOpenBoardSession(boardKey)}
          className="self-start"
        >
          <Icon name="external" /> Mở trong ngăn kéo
        </CompanyButton>
      )}
      <LedgerMessageForm
        key={session.sessionId}
        targets={[{ sessionId: session.sessionId, label: targetLabel(session) }]}
        sends={ledger.sends}
      />
    </>
  );
}
