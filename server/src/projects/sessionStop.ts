/**
 * sessionStop: ends a live ledger session the Project tree lists, by its process.
 *
 * The ledger records each agent process (omp, Claude, agy) with its pid. Stopping
 * kills that process and the ones it started (shells, test runs), the way closing
 * its terminal would; a herdr pane falls back to its shell. A subagent shares its
 * parent's process, so it cannot be stopped alone. The board never stops itself.
 *
 * The OS gives the pid of a process that ended to a new one, and the ledger keeps no start time.
 * What it does keep is when the session last wrote to it, from its own process: a process that
 * started after that is not the session's.
 */

import {
  type ProcessIdentity,
  type ProcessProbe,
  readStartTimes,
} from '../company/processSupervisor.js';
import type { SessionRow } from '../ledger/ledgerDb.js';
import { parseLedgerTime } from '../ledger/ledgerTime.js';
import { LibraryUserError } from '../library/libraryError.js';

export interface SessionStopDeps {
  /** The ledger's session rows, live and ended. */
  readonly sessionRows: () => readonly SessionRow[];
  /** Whether a process with this pid is running. */
  readonly isAlive: (pid: number) => boolean;
  /** Which process holds a pid right now, and since when. */
  readonly probe: ProcessProbe;
  /** Ends a process and its children. */
  readonly killTree: (pid: number) => void;
  /** The board's own pid, never stopped. */
  readonly selfPid: number;
}

/**
 * How much later than the session's last ledger time its own process may seem to have started:
 * the ledger's text drops the milliseconds, and a start time read on Linux (whole-second boot time)
 * or macOS (`ps` elapsed seconds) is coarse. The Rust side has the same slack.
 */
const START_SLACK_MS =
  1_000 + (process.platform === 'win32' ? 1 : process.platform === 'linux' ? 1_000 : 2_000);

/**
 * Whether the process that started at `startMs` can be the session's; undefined when the row has no
 * time to compare. A resumed session writes its new pid and the time together, so it can.
 */
export function startedWithinSession(startMs: number, row: SessionRow): boolean | undefined {
  const times = [row.lastSeen, row.heartbeat, row.startedAt].flatMap(
    (text) => parseLedgerTime(text) ?? [],
  );
  if (times.length === 0) return undefined;
  return startMs <= Math.max(...times) + START_SLACK_MS;
}

/**
 * Whether the process is the session's, for a stop. agy's hook keeps the pid it knew for as long as
 * any process holds it, and writes it with a new time: there the image has to be agy's as well.
 */
function ownsSession(process: ProcessIdentity, row: SessionRow): boolean | undefined {
  const image = process.imageName.split(/[\\/]/).pop() ?? '';
  if (row.agentKind?.toLowerCase() === 'agy' && !/^agy(\.exe)?$/i.test(image)) return false;
  return process.startTime === null ? undefined : startedWithinSession(process.startTime, row);
}

export async function stopLedgerSession(sessionId: string, deps: SessionStopDeps): Promise<void> {
  const row = deps.sessionRows().find((candidate) => candidate.sessionId === sessionId);
  if (row === undefined || row.endedAt !== null)
    throw new LibraryUserError('Phiên này đã kết thúc.');
  if (row.agentKind?.toLowerCase() === 'sub') {
    throw new LibraryUserError(
      'Subagent chạy chung tiến trình với phiên cha: tắt phiên cha để dừng nó.',
    );
  }
  const pid = row.pid;
  if (pid === null || !Number.isInteger(pid) || pid <= 0)
    throw new LibraryUserError('Sổ hoạt động không ghi tiến trình của phiên này.');
  if (pid === deps.selfPid) throw new LibraryUserError('Đây là tiến trình của chính board.');
  if (!deps.isAlive(pid)) throw new LibraryUserError('Tiến trình của phiên đã dừng.');
  // Read last, right before the kill: the pid may have changed hands since the tree was drawn.
  const found = await deps.probe(pid);
  if (found.kind === 'absent') throw new LibraryUserError('Tiến trình của phiên đã dừng.');
  const own = found.kind === 'running' ? ownsSession(found.identity, row) : undefined;
  if (own === undefined)
    throw new LibraryUserError(
      'Không xác minh được tiến trình này có phải của phiên hay không nên không dừng.',
    );
  if (!own)
    throw new LibraryUserError(
      'Tiến trình của phiên đã dừng: mã tiến trình của nó nay thuộc chương trình khác.',
    );
  deps.killTree(pid);
}

/** `process.kill(pid, 0)` probes without signalling; it throws when no such process runs. */
export function processAlive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    // EPERM: the process runs but belongs to someone else.
    return (error as NodeJS.ErrnoException).code === 'EPERM';
  }
}

/** How long a start time is reused for display; a stop always reads its own. */
const START_TIME_REUSE_MS = 60_000;
const startTimes = new Map<
  number,
  { readonly at: number; readonly start: Promise<number | undefined> }
>();

/**
 * `readStartTimes` for display. Trees are rebuilt every few seconds and Windows needs a PowerShell
 * per read, so a reading is reused for a minute: a pid that changes hands meanwhile shows its
 * session as running until then.
 */
async function processStartTimes(pids: readonly number[]): Promise<ReadonlyMap<number, number>> {
  const now = Date.now();
  for (const [pid, { at }] of startTimes)
    if (now - at >= START_TIME_REUSE_MS) startTimes.delete(pid);
  const unread = pids.filter((pid) => !startTimes.has(pid));
  if (unread.length > 0) {
    const read = readStartTimes(unread);
    for (const pid of unread)
      startTimes.set(pid, { at: now, start: read.then((starts) => starts.get(pid)) });
  }
  // All taken before the first wait: another build may drop an expired reading meanwhile.
  const readings = await Promise.all(pids.map((pid) => startTimes.get(pid)?.start));
  const starts = new Map<number, number>();
  for (const [index, pid] of pids.entries()) {
    const start = readings[index];
    if (start !== undefined) starts.set(pid, start);
  }
  return starts;
}

/** The tree options that tell a session's process from one that is gone or took its pid. */
export const processLiveness = { isAlive: processAlive, startTimes: processStartTimes } as const;
