import { useEffect, useMemo, useState } from 'react';

import { Icon } from '../components/Icon.js';
import { Chip, Group, IconButton } from '../components/ui.js';
import { whileSeen } from '../whileSeen.js';
import { ledgerStore } from './ledgerClient.js';
import { LedgerFace } from './LedgerFace.js';
import { formatLedgerStamp } from './ledgerFormat.js';
import type { LedgerState } from './ledgerStore.js';

export function LedgerCoordinationTab({ ledger }: { ledger: LedgerState }) {
  const [session, setSession] = useState('');
  useEffect(() => {
    ledgerStore.requestCoordination();
    const timer = window.setInterval(
      whileSeen(() => ledgerStore.requestCoordination()),
      10_000,
    );
    return () => window.clearInterval(timer);
  }, []);
  const messages = useMemo(() => ledger.coordination?.messages ?? [], [ledger.coordination]);
  // Every session that sent or received a message, with the label the list shows for it.
  const sessions = useMemo(() => {
    const labels = new Map<string, string>();
    for (const message of messages) {
      if (message.fromSession !== null) {
        labels.set(
          message.fromSession,
          sessionLabel(message.fromSession, message.fromKind, message.fromCwd),
        );
      }
      labels.set(message.toSession, sessionLabel(message.toSession, message.toKind, message.toCwd));
    }
    return [...labels].sort((a, b) => a[1].localeCompare(b[1]));
  }, [messages]);
  const filtered = messages.filter(
    (message) => session === '' || message.fromSession === session || message.toSession === session,
  );
  return (
    <div className="flex flex-col gap-3">
      <Group
        title="Tin nhắn giữa agent"
        actions={
          <>
            <select
              aria-label="Lọc phiên"
              title="Lọc phiên"
              className="ui-input !w-auto max-w-[50%]"
              value={session}
              onChange={(event) => setSession(event.target.value)}
            >
              <option value="">Tất cả phiên</option>
              {sessions.map(([id, label]) => (
                <option key={id} value={id}>
                  {label}
                </option>
              ))}
            </select>
            <IconButton
              icon="refresh"
              label="Làm mới"
              onClick={() => ledgerStore.requestCoordination()}
            />
          </>
        }
      >
        {filtered.length === 0 ? (
          <p className="text-xs text-text-muted">Chưa có tin nhắn trong 7 ngày gần đây.</p>
        ) : (
          <ul className="ui-list !gap-2">
            {filtered.map((message) => (
              <li key={message.id} className="rounded-xl bg-raised p-2.5">
                <div className="flex flex-wrap items-center gap-2 text-xs">
                  {message.fromSession === null || message.fromSession === 'user' ? (
                    <Icon name="users" className="text-text-muted" />
                  ) : (
                    <LedgerFace sessionId={message.fromSession} />
                  )}
                  <span className="min-w-0 break-words text-text-secondary">
                    {sessionLabel(message.fromSession, message.fromKind, message.fromCwd)} →{' '}
                    {sessionLabel(message.toSession, message.toKind, message.toCwd)}
                  </span>
                  <Chip tone={message.delivered ? 'good' : 'warn'}>
                    {message.delivered ? 'Đã giao' : 'Chưa giao'}
                  </Chip>
                  <time className="ui-count ml-auto">{formatLedgerStamp(message.ts)}</time>
                </div>
                <p className="mt-1 text-sm break-words whitespace-pre-wrap text-text">
                  {message.content}
                </p>
              </li>
            ))}
          </ul>
        )}
      </Group>
      <Group title="File bàn giao">
        {(ledger.coordination?.handoffs.length ?? 0) === 0 ? (
          <p className="text-xs text-text-muted">
            Không tìm thấy file bàn giao trong các worktree đang theo dõi.
          </p>
        ) : (
          <ul className="ui-list !gap-2">
            {ledger.coordination!.handoffs.map((handoff) => (
              <li
                key={`${handoff.worktree}:${handoff.path}`}
                className="flex flex-col gap-1 rounded-xl bg-raised p-2.5"
              >
                <div className="flex flex-wrap items-center gap-2">
                  <strong className="ui-name min-w-0">{handoff.worktree}</strong>
                  <Chip>
                    <span className="font-mono">{handoff.branch ?? 'Không rõ nhánh'}</span>
                  </Chip>
                  <time className="ui-count ml-auto">{formatLedgerStamp(handoff.modifiedAt)}</time>
                </div>
                <div className="font-mono text-xs break-all text-text-muted">{handoff.path}</div>
                {(handoff.goal || handoff.status || handoff.openQuestions) && (
                  <dl className="ui-facts">
                    {handoff.goal && (
                      <>
                        <dt>Mục tiêu</dt>
                        <dd>{handoff.goal}</dd>
                      </>
                    )}
                    {handoff.status && (
                      <>
                        <dt>Trạng thái</dt>
                        <dd>{handoff.status}</dd>
                      </>
                    )}
                    {handoff.openQuestions && (
                      <>
                        <dt>Câu hỏi còn mở</dt>
                        <dd>{handoff.openQuestions}</dd>
                      </>
                    )}
                  </dl>
                )}
              </li>
            ))}
          </ul>
        )}
      </Group>
    </div>
  );
}

function sessionLabel(id: string | null, kind: string | null, cwd: string | null): string {
  if (id === null || id === 'user') return 'người dùng';
  const cli = kind === 'claude' || kind === 'agy' ? kind : 'omp';
  const folder = cwd?.split(/[\\/]/).filter(Boolean).at(-1);
  return `${cli} ${id.slice(-8)}${folder ? ` (${folder})` : ''}`;
}
