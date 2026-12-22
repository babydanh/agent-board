/**
 * TC-CONTRACT-SNAPSHOT-01: companySnapshotRequest, the request that fans out
 * to several services (company/clientCommands.ts): the herdr roster from the
 * fake herdr, the reaper status (enabled, fake omp), the folder list and the
 * folder's own snapshot, work items and squad. Re-recorded after each swap.
 */
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import { FakeHerdr } from '../fakes/fake-herdr.mjs';
import { connect, expectReplies, type WsConn } from '../src/client.js';
import { OMP_FAKE_ENTRY } from '../src/fakes.js';
import { type Board, launch } from '../src/launch.js';
import { type Exchange, readGolden, record, writeGolden } from '../src/record.js';

const GOLDEN = fileURLToPath(new URL('../golden/company-snapshot/snapshot.jsonl', import.meta.url));
const rid = (n: number) => `00000000-0000-4000-8000-0000000005${n.toString().padStart(2, '0')}`;
const FAN_OUT = ['herdrAgents', 'browserReaperStatus', 'companyWorkspaces'];

const EXCHANGES: Exchange[] = [
  {
    send: { type: 'companySnapshotRequest', requestId: rid(1) },
    await: [...FAN_OUT, 'companyWorkItems', 'companySquad'],
  },
  {
    send: { type: 'companySnapshotRequest', requestId: rid(2), workspacePath: '/fake/not-open' },
    await: FAN_OUT,
  },
];

let herdr: FakeHerdr;
let board: Board;
let conn: WsConn;

async function start(): Promise<void> {
  herdr = new FakeHerdr();
  await herdr.listen();
  board = await launch({
    browserReaper: true,
    fakes: ['omp'],
    env: {
      HERDR_SOCKET_PATH: herdr.endpoint,
      OMP_CLI_ENTRY: OMP_FAKE_ENTRY,
      BUN: process.execPath,
    },
    setup: ({ workspace }) =>
      herdr.reply('agent.list', () => ({
        agents: [
          {
            pane_id: 'w1:p1',
            workspace_id: 'w1',
            agent: 'claude',
            agent_status: 'working',
            name: 'fake-agent',
            cwd: workspace,
          },
        ],
      })),
  });
  await herdr.until(() => herdr.requestsTo('agent.list').length > 0);
  await folderSettingsApplied();
  conn = await connect(board);
}

/**
 * Opening the folder applies its inherited settings in the background (cli.ts
 * onFoldersChanged -> projects.refreshSettings), which commits the work items once
 * (revision 1). The golden is recorded after that commit, so wait for it on a probe
 * connection; a request sent before it would read the transient revision 0.
 */
async function folderSettingsApplied(): Promise<void> {
  const probe = await connect(board);
  try {
    const deadline = Date.now() + 10_000;
    for (;;) {
      const from = probe.messages.length;
      probe.send({ type: 'companySnapshotRequest', requestId: rid(99) });
      const items = await probe.waitFor('companyWorkItems', from);
      if (typeof items.revision === 'number' && items.revision >= 1) return;
      if (Date.now() > deadline) throw new Error('the folder settings were never applied');
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
  } finally {
    probe.close();
  }
}

async function stop(): Promise<void> {
  conn?.close();
  await board?.stop();
  await herdr?.close();
}

beforeAll(start);
afterAll(stop);

describe('TC-CONTRACT-SNAPSHOT-01 companySnapshotRequest fan-out', () => {
  it('replies match the golden recorded from the Node board', async () => {
    if (process.env.CONTRACT_RECORD === '1') {
      writeGolden(GOLDEN, await record(conn, EXCHANGES, board));
      await stop();
      await start();
    }
    const golden = readGolden(GOLDEN);
    expect(golden.map((line) => line.send)).toEqual(EXCHANGES.map((e) => e.send));
    expect(await expectReplies(conn, golden, board)).toEqual([]);
  });

  it('the golden carries every service the request fans out to', () => {
    const [open, notOpen] = readGolden(GOLDEN).map((line) =>
      line.replies.map((reply) => reply as Record<string, unknown>),
    );
    expect(open.map((reply) => reply.type)).toEqual([
      'herdrAgents',
      'browserReaperStatus',
      'companyWorkspaces',
      'companySnapshot',
      'companyWorkItems',
      'companySquad',
    ]);
    expect(open[0]).toMatchObject({ available: true, agents: [{ paneId: 'w1:p1' }] });
    expect(open[1]).toEqual({
      type: 'browserReaperStatus',
      enabled: true,
      browsers: [],
      reapedCount: 0,
      freedMb: 0,
    });
    expect(open[3]).toMatchObject({ requestId: rid(1), workspacePath: '<workspace>' });
    expect(notOpen.at(-1)).toMatchObject({ ok: false, errorCode: 'workspace_not_open' });
  });

  // TC-CONTRACT-SUP-ATTACHED-01 (task 3.1, §12b.1.6): opening the workspace builds a
  // CompanyRuntime, so with supervisor listed the Rust host must have served it.
  it.runIf(listedRustServices().has('supervisor'))(
    'with supervisor listed the host printed its attached line',
    () => {
      expect(board.output()).toContain('pa-services: supervisor attached');
    },
  );
});

function listedRustServices(): Set<string> {
  const raw = process.env.PIXEL_AGENTS_RUST_SERVICES ?? '';
  return new Set(
    raw
      .split(',')
      .map((name) => name.trim())
      .filter(Boolean),
  );
}
