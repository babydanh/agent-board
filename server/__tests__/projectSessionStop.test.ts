import { describe, expect, it } from 'vitest';

import type { ProcessProbeResult } from '../src/company/processSupervisor.js';
import { stopLedgerSession } from '../src/projects/sessionStop.js';
import { minutesAgo, sessionRow } from './ledgerFixtures.js';

const at = (minutes: number) => new Date(minutesAgo(minutes).replace(' ', 'T')).getTime();
const running = (
  pid: number,
  startTime: number | null,
  imageName = 'node.exe',
): ProcessProbeResult => ({
  kind: 'running',
  identity: { pid, imageName, startTime, processGroupId: null },
});

describe('stopLedgerSession', () => {
  const seen = { startedAt: minutesAgo(30), lastSeen: minutesAgo(5) };
  const rows = [
    sessionRow('omp-1', { pid: 40, ...seen }),
    sessionRow('sub-1', { pid: 40, agentKind: 'sub', ...seen }),
    sessionRow('gone', { pid: 41, endedAt: '2026-10-21', ...seen }),
    sessionRow('dead', { pid: 42, ...seen }),
    sessionRow('board', { pid: 7, ...seen }),
    sessionRow('no-pid', seen),
    sessionRow('recycled', { pid: 43, ...seen }),
    // Only its heartbeat moved since: omp's idle sessions write no last_seen.
    sessionRow('beating', { pid: 43, ...seen, heartbeat: minutesAgo(1) }),
    sessionRow('no-times', { pid: 40 }),
    sessionRow('no-start', { pid: 44, ...seen }),
    sessionRow('unreadable', { pid: 45, ...seen }),
    // Written in the second the process started in: the ledger's text drops the milliseconds.
    sessionRow('just-started', { pid: 46, lastSeen: minutesAgo(1) }),
    // agy's hook keeps the pid it knew while any process holds it, and writes it with a new time.
    sessionRow('agy-taken', { pid: 40, agentKind: 'agy', ...seen }),
    sessionRow('agy-own', { pid: 47, agentKind: 'agy', ...seen }),
  ];
  const probes: Record<number, ProcessProbeResult> = {
    7: running(7, at(60)),
    40: running(40, at(31)),
    43: running(43, at(2)),
    44: running(44, null),
    45: { kind: 'unknown', reason: 'access denied' },
    46: running(46, at(1) + 999),
    47: running(47, at(31), 'agy.exe'),
  };
  const run = async (sessionId: string) => {
    const killed: number[] = [];
    await stopLedgerSession(sessionId, {
      sessionRows: () => rows,
      isAlive: (pid) => pid !== 42,
      probe: async (pid) => probes[pid] ?? { kind: 'absent' },
      killTree: (pid) => killed.push(pid),
      selfPid: 7,
    });
    return killed;
  };

  it('ends the process tree of a live session', async () => {
    expect(await run('omp-1')).toEqual([40]);
    expect(await run('beating')).toEqual([43]);
    expect(await run('just-started')).toEqual([46]);
    expect(await run('agy-own')).toEqual([47]);
  });

  it('refuses what it must not or cannot stop, killing nothing', async () => {
    // A subagent shares its parent's process; the board never stops itself.
    for (const id of ['sub-1', 'gone', 'dead', 'board', 'no-pid', 'unknown']) {
      await expect(run(id), id).rejects.toThrow();
    }
  });

  it('TC-STOP-PID-01 refuses a pid another process holds now, and one it cannot verify', async () => {
    for (const id of ['recycled', 'agy-taken'])
      await expect(run(id), id).rejects.toThrow('nay thuộc chương trình khác');
    for (const id of ['no-times', 'no-start', 'unreadable']) {
      await expect(run(id), id).rejects.toThrow('Không xác minh được');
    }
  });
});
