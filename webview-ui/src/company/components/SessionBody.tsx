/**
 * SessionBody: one managed session in detail, as four tabs: its activity timeline,
 * its live terminal, the work it holds, and its details. A pending question sits
 * above the tabs as a banner, because it blocks the work whatever tab is open.
 *
 * Only the selected tab is mounted, so ten parked sessions do not mean ten terminals.
 */

import { type ReactNode, useEffect, useRef, useState } from 'react';

import type { CompanyClient } from '../companyClient.js';
import type { CompanyDrawerTab, CompanyViewState } from '../companyState.js';
import { SESSION_DRAWER_TABS } from '../drawerTabPrefs.js';
import { defaultDrawerTab } from '../drawerView.js';
import { terminalPolicy } from '../sessionActions.js';
import { DRAWER_TAB_LABELS } from '../statusLabels.js';
import { SessionDetailsTab } from './SessionDetailsTab.js';
import { SessionActivityTab } from './SessionLog.js';
import { SessionTasksTab } from './SessionTasksTab.js';
import type { TerminalJump } from './TerminalConsole.js';
import { TerminalTab } from './TerminalTab.js';
import { Empty, Note, Tabs } from './ui.js';

/** The drawer tab in use for one session: the reader's pick, or a request from the shared selection. */
interface TabChoice {
  sessionId: string;
  /** The selection the tab was read from, so a newer request is noticed. */
  selection: CompanyViewState['selection'];
  /** The tab the reader or a request chose; null means the drawer's default. */
  tab: CompanyDrawerTab | null;
}

export interface SessionBodyProps {
  client: CompanyClient;
  state: CompanyViewState;
  sessionId: string;
  /** The task the drawer is about, or null when it shows the session itself. */
  taskId: string | null;
  /** The task's own facts, drawn at the top of the Việc tab when the drawer is about a task. */
  tasksHeader?: ReactNode;
  /** The tab the reader last picked for a session; null until they pick one. */
  rememberedTab: CompanyDrawerTab | null;
  onRememberTab: (tab: CompanyDrawerTab) => void;
  onOpenArtifact: (artifactId: string) => void;
  onOpenQuestion: (questionId: string) => void;
}

export function SessionBody({
  client,
  state,
  sessionId,
  taskId,
  tasksHeader,
  rememberedTab,
  onRememberTab,
  onOpenArtifact,
  onOpenQuestion,
}: SessionBodyProps) {
  // The reader's tab for this session. A tab a card or bubble asked for, carried in the
  // shared selection, overrides a pick; a new session starts on the remembered tab.
  const [stored, setStored] = useState<TabChoice>(() => ({
    sessionId,
    selection: state.selection,
    tab: state.selection.tab,
  }));
  let choice = stored;
  if (stored.sessionId !== sessionId) {
    choice = { sessionId, selection: state.selection, tab: state.selection.tab };
  } else if (stored.selection !== state.selection) {
    choice = { sessionId, selection: state.selection, tab: state.selection.tab ?? stored.tab };
  }
  if (choice !== stored) setStored(choice);

  // The server keeps the log on disk; live entries only cover what happened
  // since this page connected, so opening a session asks for its history.
  useEffect(() => {
    client.requestSessionLog(sessionId);
  }, [client, sessionId]);

  // The command an activity row asked the terminal to find. It is keyed to the session,
  // so a jump made for one session never lands in another.
  const [jumpState, setJumpState] = useState<{ sessionId: string; jump: TerminalJump } | null>(
    null,
  );
  const jumpCounter = useRef(0);

  const session = state.sessions[sessionId];
  if (session === undefined) {
    return <Empty title="Phiên này không còn nữa" />;
  }

  const tab = choice.tab ?? defaultDrawerTab(session.status, rememberedTab);
  const live = terminalPolicy(session.status).attach;
  const jump = jumpState?.sessionId === sessionId ? jumpState.jump : null;
  const onJump = (command: string, output: string | null) => {
    jumpCounter.current += 1;
    setJumpState({ sessionId, jump: { seq: jumpCounter.current, command, output } });
    setStored({ ...choice, tab: 'terminal' });
  };
  const pending = Object.values(state.questions).filter(
    (question) => question.sessionId === sessionId && question.status === 'pending',
  );
  const pickTab = (entry: CompanyDrawerTab) => {
    setStored({ ...choice, tab: entry });
    onRememberTab(entry);
  };

  return (
    <section className="flex min-h-0 flex-1 flex-col" data-testid="session-body">
      {pending.length > 0 && (
        <div className="shrink-0 px-3 pb-2">
          <Note tone="accent">
            <span className="min-w-0 flex-1 truncate">
              {pending.length === 1 ? pending[0].title : `${pending.length} câu hỏi chờ bạn`}
            </span>
            <button
              type="button"
              onClick={() => onOpenQuestion(pending[0].id)}
              className="company-btn company-btn-accent shrink-0"
            >
              Trả lời
            </button>
          </Note>
        </div>
      )}

      <div className="shrink-0 px-3 pb-2">
        <Tabs
          label="Phần của phiên"
          items={SESSION_DRAWER_TABS.map((id) => ({ id, label: DRAWER_TAB_LABELS[id] }))}
          active={tab}
          onPick={pickTab}
        />
      </div>

      <div className="flex min-h-0 flex-1 flex-col overflow-auto">
        {tab === 'activity' && (
          <SessionActivityTab
            state={state}
            sessionId={sessionId}
            taskId={taskId}
            live={live}
            onJump={onJump}
          />
        )}
        {tab === 'terminal' && (
          <TerminalTab client={client} state={state} sessionId={sessionId} jump={jump} />
        )}
        {tab === 'tasks' && (
          <SessionTasksTab
            state={state}
            sessionId={sessionId}
            taskId={taskId}
            header={tasksHeader}
            onOpenArtifact={onOpenArtifact}
          />
        )}
        {tab === 'details' && (
          <SessionDetailsTab
            client={client}
            state={state}
            sessionId={sessionId}
            taskId={taskId}
            onOpenArtifact={onOpenArtifact}
          />
        )}
      </div>
    </section>
  );
}
