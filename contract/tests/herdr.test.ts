/**
 * TC-CONTRACT-HERDR-01: herdr pane commands against the fake herdr
 * (contract/fakes/fake-herdr.mjs; server/src/herdr/herdrLink.ts and
 * company/clientCommands.ts). The board reaches it only through
 * HERDR_SOCKET_PATH in its launch environment.
 */
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import { FakeHerdr, ReplyError } from '../fakes/fake-herdr.mjs';
import { connect, expectReplies, type WsConn } from '../src/client.js';
import { type Board, launch } from '../src/launch.js';
import { type Exchange, readGolden, record, writeGolden } from '../src/record.js';

const GOLDEN = fileURLToPath(new URL('../golden/herdr/pane-commands.jsonl', import.meta.url));
const rid = (n: number) => `00000000-0000-4000-8000-0000000003${n.toString().padStart(2, '0')}`;
const PANE = 'w1:p1';

const EXCHANGES: Exchange[] = [
  { send: { type: 'herdrRead', requestId: rid(1), paneId: PANE, lines: 50 } },
  { send: { type: 'herdrPrompt', requestId: rid(2), paneId: PANE, text: 'fake prompt' } },
  { send: { type: 'herdrKeys', requestId: rid(3), paneId: PANE, keys: ['enter'] } },
  { send: { type: 'herdrFocus', requestId: rid(4), paneId: PANE } },
  { send: { type: 'herdrRead', requestId: rid(5), paneId: 'w9:p9' } },
  { send: { type: 'herdrRead', requestId: rid(6), paneId: 'not-a-pane' } },
];

let herdr: FakeHerdr;
let board: Board;
let conn: WsConn;

/** One idle fake agent in the board's own workspace, and a pane that is gone. */
function script(fake: FakeHerdr, workspace: string): void {
  fake.reply('agent.list', () => ({
    agents: [
      {
        pane_id: PANE,
        workspace_id: 'w1',
        agent: 'claude',
        agent_status: 'idle',
        name: 'fake-agent',
        cwd: workspace,
      },
    ],
  }));
  fake.reply('workspace.list', () => ({
    type: 'workspace_list',
    workspaces: [{ workspace_id: 'w1', label: 'fake-workspace' }],
  }));
  fake.reply('pane.list', () => ({
    panes: [{ pane_id: PANE, workspace_id: 'w1', cwd: workspace, agent: 'claude' }],
  }));
  fake.reply('agent.read', (params) => {
    if (params.target !== PANE) throw new ReplyError('pane_not_found');
    return { read: { text: 'fake screen line\n' } };
  });
}

async function start(): Promise<void> {
  herdr = new FakeHerdr();
  await herdr.listen();
  board = await launch({
    env: { HERDR_SOCKET_PATH: herdr.endpoint },
    setup: ({ workspace }) => script(herdr, workspace),
  });
  // The link is up once herdr has served its first roster.
  await herdr.until(() => herdr.requestsTo('agent.list').length > 0);
  conn = await connect(board);
}

async function stop(): Promise<void> {
  conn?.close();
  await board?.stop();
  await herdr?.close();
}

beforeAll(start);
afterAll(stop);

describe('TC-CONTRACT-HERDR-01 pane commands against the fake herdr', () => {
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

  it('the golden holds the screen, the acks and the two refusals', () => {
    const replies = readGolden(GOLDEN).map((line) => line.replies[0] as Record<string, unknown>);
    expect(replies[0]).toMatchObject({
      type: 'herdrScreen',
      paneId: PANE,
      text: 'fake screen line\n',
    });
    for (const ack of replies.slice(1, 4)) expect(ack).toMatchObject({ ok: true });
    expect(replies[4]).toMatchObject({ ok: false, errorCode: 'agent_not_found' });
    expect(replies[5]).toMatchObject({ ok: false, errorCode: 'invalid_request' });
  });

  it('herdr got the wire calls the commands stand for', () => {
    expect(herdr.requestsTo('agent.prompt').map((r) => r.params)).toEqual([
      { target: PANE, text: 'fake prompt' },
    ]);
    expect(herdr.requestsTo('agent.send_keys').map((r) => r.params)).toEqual([
      { target: PANE, keys: ['enter'] },
    ]);
    expect(herdr.requestsTo('agent.focus').map((r) => r.params)).toEqual([{ target: PANE }]);
  });
});
