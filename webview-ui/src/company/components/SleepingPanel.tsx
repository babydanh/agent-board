/**
 * SleepingPanel: one hibernated omp session, seen from the drawer and woken from it.
 *
 * Its pane is still held in herdr, but no agent runs in it. Waking it is the one action
 * here: the optional prompt goes with the wake. The draft clears only when the server
 * confirms the wake, and the session leaves the sleeping list only when the server says
 * so, so this panel never removes the session on its own.
 */

import type { FormEvent } from 'react';
import { useEffect, useState } from 'react';

import { sleepingRowFor } from '../agentSidebarView.js';
import { failureNotice } from '../commandResults.js';
import type { CompanyClient } from '../companyClient.js';
import type { CompanyViewState } from '../companyState.js';
import { useNow } from '../useNow.js';
import { AgentFace } from './AgentFace.js';
import { CompanyButton } from './CompanyButton.js';
import { ConfirmAction } from './ConfirmAction.js';
import { Empty } from './ui.js';

/** The server's limit on a wake prompt, in characters. */
const WAKE_PROMPT_MAX_CHARS = 4000;

export interface SleepingPanelProps {
  client: CompanyClient;
  state: CompanyViewState;
  paneId: string;
  onClose: () => void;
}

export function SleepingPanel({ client, state, paneId, onClose }: SleepingPanelProps) {
  const now = useNow();
  // The whole roster: the drawer already decided to show this session, and a folder view that
  // hides its folder must not make the panel claim it is gone.
  const session = state.herdrRoster.sleeping.find((entry) => entry.paneId === paneId);
  const [draft, setDraft] = useState('');
  const [wakeRequest, setWakeRequest] = useState<string | null>(null);
  const [closeRequest, setCloseRequest] = useState<string | null>(null);
  const [confirmingClose, setConfirmingClose] = useState(false);
  const [localNotice, setLocalNotice] = useState<string | null>(null);

  // The draft is cleared only when the server confirms the wake, so a refused wake keeps
  // its prompt there to be fixed and sent again.
  const wakeOutcome = wakeRequest === null ? undefined : state.commandResults[wakeRequest];
  useEffect(() => {
    if (wakeOutcome?.ok !== true) return;
    setDraft('');
    setWakeRequest(null);
    // The session runs in the pane the server names (a new tab when the sleep closed its pane):
    // pick it, so the drawer turns to that terminal instead of staying on a record now gone.
    if (wakeOutcome.paneId !== undefined) client.select({ herdrPaneId: wakeOutcome.paneId });
  }, [client, wakeOutcome]);
  const closeOutcome = closeRequest === null ? undefined : state.commandResults[closeRequest];

  useEffect(() => {
    if (closeOutcome?.ok !== true) return;
    setCloseRequest(null);
    onClose();
  }, [closeOutcome, onClose]);

  const waking = wakeRequest !== null && wakeOutcome === undefined;
  const closing = closeRequest !== null && closeOutcome === undefined;
  const notice =
    localNotice ??
    failureNotice(closeOutcome, 'Không xoá được.') ??
    failureNotice(wakeOutcome, 'Máy chủ từ chối lệnh này.');

  if (session === undefined) {
    return <Empty title="Phiên ngủ đông này không còn trong herdr." />;
  }

  const row = sleepingRowFor(session, now);
  const sleptAt = new Date(row.sleptAt).toLocaleString('vi-VN');

  function wake(event: FormEvent<HTMLFormElement>): void {
    event.preventDefault();
    const text = draft.trim();
    const handle = client.herdrWake(paneId, text === '' ? undefined : text);
    setLocalNotice(failureNotice(handle, 'Không đánh thức được.'));
    setWakeRequest(handle.ok ? handle.requestId : null);
  }

  function close(): void {
    const handle = client.herdrClose(paneId);
    setConfirmingClose(false);
    setLocalNotice(failureNotice(handle, 'Không xoá được.'));
    setCloseRequest(handle.ok ? handle.requestId : null);
  }
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3 p-3 text-xs" data-testid="sleeping-panel">
      <div className="flex min-w-0 items-center gap-2.5">
        <AgentFace id={paneId} tone="parked" size="lg" />
        <div className="ui-words">
          <span className="ui-name">{row.name}</span>
          <span className="ui-meta">
            Ngủ đông ở {row.repo.label}
            {row.sleptLabel !== null && `, ${row.sleptLabel}`}
          </span>
        </div>
      </div>

      {notice && (
        <p role="alert" className="ui-note" data-tone="warn">
          {notice}
        </p>
      )}

      <form onSubmit={wake} className="flex flex-wrap gap-1.5">
        <input
          aria-label="Lời nhắc khi đánh thức"
          value={draft}
          maxLength={WAKE_PROMPT_MAX_CHARS}
          onChange={(event) => setDraft(event.target.value)}
          placeholder="Lời nhắc (không bắt buộc)"
          className="ui-input min-w-[min(100%,200px)] flex-1"
        />
        <CompanyButton type="submit" variant="accent" disabled={waking}>
          {waking ? 'Đang đánh thức…' : 'Đánh thức'}
        </CompanyButton>
      </form>

      <dl className="ui-facts">
        <dt>Ngủ lúc</dt>
        <dd>{sleptAt}</dd>
        {row.branch !== null && (
          <>
            <dt>Nhánh</dt>
            <dd className="font-mono">{row.branch}</dd>
          </>
        )}
        {row.worktreeRoot !== null && (
          <>
            <dt>Worktree</dt>
            <dd className="truncate font-mono" title={row.worktreeRoot}>
              {row.worktreeRoot}
            </dd>
          </>
        )}
        {row.cwd !== null && (
          <>
            <dt>Thư mục</dt>
            <dd className="truncate font-mono" title={row.cwd}>
              {row.cwd}
            </dd>
          </>
        )}
        <dt>Tệp phiên</dt>
        <dd className="truncate font-mono" title={row.sessionFile}>
          {row.sessionFile}
        </dd>
      </dl>

      {confirmingClose ? (
        <ConfirmAction
          message="Xoá phiên này? Pane herdr sẽ bị đóng. Lịch sử omp vẫn còn trong file phiên."
          confirmLabel="Xoá phiên"
          danger
          disabled={closing}
          onConfirm={close}
          onCancel={() => setConfirmingClose(false)}
        />
      ) : (
        <CompanyButton
          type="button"
          size="sm"
          className="self-start text-danger"
          disabled={closing}
          onClick={() => setConfirmingClose(true)}
        >
          Xoá phiên
        </CompanyButton>
      )}
    </div>
  );
}
