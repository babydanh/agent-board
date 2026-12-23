/** The face an agent of the ledger wears: the same one as its Board session, when it has one. */

import { createContext, type ReactNode, useContext } from 'react';

import type { LedgerSession } from '../../../../core/src/messages.js';
import { AgentFace } from '../components/AgentFace.js';
import type { DotTone } from '../components/StatusDot.js';
import { boardSessionFor, type BoardSessionIndex } from './ledgerMapping.js';

const BoardSessions = createContext<BoardSessionIndex>({});

export function LedgerFaces({
  boardSessions,
  children,
}: {
  boardSessions: BoardSessionIndex;
  children: ReactNode;
}) {
  return <BoardSessions.Provider value={boardSessions}>{children}</BoardSessions.Provider>;
}

function toneOf(session: LedgerSession | undefined): DotTone {
  if (session === undefined) return 'idle';
  if (!session.open) return 'parked';
  if (session.spamming) return 'needs';
  return session.live ? 'working' : 'idle';
}

export function LedgerFace({
  sessionId,
  session,
  tone,
}: {
  sessionId: string;
  /** Gives the face its mood; `tone` does so where only that is known. */
  session?: LedgerSession | undefined;
  tone?: DotTone;
}) {
  const boardKey = boardSessionFor(sessionId, useContext(BoardSessions));
  return <AgentFace id={boardKey ?? sessionId} tone={tone ?? toneOf(session)} size="sm" />;
}
