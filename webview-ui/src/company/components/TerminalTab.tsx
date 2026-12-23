/**
 * TerminalTab: the session's live terminal, attached only while the session's
 * status says a process is there to attach to.
 *
 * A terminal stays attached only while this tab or a hover preview holds it, so a
 * session nobody is looking at keeps no lease. A parked or stopped session shows
 * why there is no terminal and, where the server accepts it, offers to resume.
 */

import { useCallback, useContext, useEffect, useState } from 'react';

import type { CompanyClient } from '../companyClient.js';
import type { CompanyViewState } from '../companyState.js';
import { terminalPolicy } from '../sessionActions.js';
import { textWrapClass, WrapLinesContext } from '../wrapLines.js';
import { CompanyButton } from './CompanyButton.js';
import { TerminalConsole, type TerminalJump } from './TerminalConsole.js';
import { Empty, Note } from './ui.js';

export interface TerminalTabProps {
  client: CompanyClient;
  state: CompanyViewState;
  sessionId: string;
  /** A command the Hoạt động tab asked to find; null when none is pending. */
  jump: TerminalJump | null;
}

export function TerminalTab({ client, state, sessionId, jump }: TerminalTabProps) {
  const session = state.sessions[sessionId];
  const policy = terminalPolicy(session?.status ?? '');
  // The epoch the terminal is attached to; null while there is no process to
  // attach to. A status change that keeps the same process keeps the lease.
  const liveEpoch = policy.attach && session !== undefined ? session.runEpoch : null;
  const runEpoch = session?.runEpoch;
  /** The jump request the console could not find in its buffer. */
  const [missedSeq, setMissedSeq] = useState<number | null>(null);

  useEffect(() => {
    if (liveEpoch === null) return undefined;
    return client.holdTerminal(sessionId, 'drawer');
  }, [client, sessionId, liveEpoch]);

  const onInput = useCallback(
    (data: string) => {
      if (runEpoch !== undefined) client.writeTerminal(sessionId, runEpoch, data);
    },
    [client, sessionId, runEpoch],
  );
  const onResize = useCallback(
    (cols: number, rows: number) => {
      if (runEpoch !== undefined) client.resizeTerminal(sessionId, runEpoch, cols, rows);
    },
    [client, sessionId, runEpoch],
  );
  const onFellBehind = useCallback(() => client.attachTerminal(sessionId), [client, sessionId]);
  const onJumpMissed = useCallback((seq: number) => setMissedSeq(seq), []);

  if (session === undefined || !policy.attach) {
    return (
      <Empty title={policy.message ?? 'Phiên này không còn nữa'}>
        {policy.resume && (
          <CompanyButton
            variant="accent"
            onClick={() => client.controlSession(sessionId, 'resume')}
          >
            Mở lại
          </CompanyButton>
        )}
      </Empty>
    );
  }

  const terminal = state.terminals[sessionId];
  return (
    <div className="flex h-full min-h-0 flex-col">
      {jump !== null && missedSeq === jump.seq && <JumpMissNote output={jump.output} />}
      <div className="min-h-0 flex-1 px-2 pb-2">
        <TerminalConsole
          sessionId={sessionId}
          attached={terminal?.attached ?? false}
          runEpoch={session.runEpoch}
          frames={terminal?.frames ?? []}
          closedReason={terminal?.closedReason ?? null}
          onInput={onInput}
          onResize={onResize}
          onFellBehind={onFellBehind}
          jump={jump}
          onJumpMissed={onJumpMissed}
        />
      </div>
    </div>
  );
}

/** Shown when the jumped command has scrolled out of the terminal's buffer. */
function JumpMissNote({ output }: { output: string | null }) {
  const wrap = useContext(WrapLinesContext);
  return (
    <div className="flex min-w-0 shrink-0 flex-col gap-2 px-3 pb-2">
      <Note>
        {output ? 'Terminal đã trôi qua lệnh này' : 'Lệnh này không còn trong terminal và nhật ký'}
      </Note>
      {output && <pre className={`ui-code max-h-40 ${textWrapClass(wrap)}`}>{output}</pre>}
    </div>
  );
}
