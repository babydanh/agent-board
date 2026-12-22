/**
 * TC-CONTRACT-WORKITEMS-01: the work-items command family (design §12b.5, slice 8): every
 * `companyWorkItem*` command, `companyCloudIssueClose`, `companyAgentRoleSet`,
 * `companySquadSettingsSet` and `libraryWorkItemRestore`, against a fake herdr whose one pane is
 * busy, so items stay queued and every reply is deterministic. Ids the board mints are normalized,
 * and the test sends them back normalized in the golden's `send`.
 *
 * With `workItems` (and `runners`) listed, the Rust host must have served the folder: it prints
 * its attached lines on its own stdout (TC-CONTRACT-WI-ATTACHED-01, TC-CONTRACT-RUN-ATTACHED-01).
 */
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import { FakeHerdr } from '../fakes/fake-herdr.mjs';
import {
  collectReplies,
  connect,
  type GoldenLine,
  type Message,
  type WsConn,
} from '../src/client.js';
import { OMP_FAKE_ENTRY } from '../src/fakes.js';
import { type Board, eventually, launch } from '../src/launch.js';
import { normalize } from '../src/normalize.js';
import { readGolden, writeGolden } from '../src/record.js';

const GOLDEN = fileURLToPath(new URL('../golden/work-items/commands.jsonl', import.meta.url));
const RECORD = process.env.CONTRACT_RECORD === '1';
const rid = (n: number) => `00000000-0000-4000-8000-0000000007${n.toString().padStart(2, '0')}`;
const PANE = 'w1:p1';

let herdr: FakeHerdr;
let board: Board;
let conn: WsConn;

/** The folder's work items, as the last broadcast carried them. */
function lastWorkItems(): Message {
  const found = [...conn.messages].reverse().find((m) => m.type === 'companyWorkItems');
  if (found === undefined) throw new Error('no companyWorkItems yet');
  return found;
}

/** Sends one command and returns it with its normalized replies: its result and the next broadcast. */
async function exchange(send: Message, broadcast: boolean): Promise<GoldenLine> {
  const line = { send, ...(broadcast ? { await: ['companyWorkItems'] } : {}) };
  const got = await collectReplies(conn, line);
  const ctx = { home: board.home, workspace: board.workspace, token: board.token };
  return normalize(
    { ...line, replies: got },
    { ...ctx, keep: [String(send.requestId)] },
  ) as GoldenLine;
}

async function commands(): Promise<GoldenLine[]> {
  const lines: GoldenLine[] = [];
  const ask = async (command: Message, broadcast = true) => {
    const send: Message = { ...command, workspacePath: board.workspace };
    const line = await exchange(send, broadcast);
    lines.push(line);
    return conn.messages.filter((m) => m.requestId === send.requestId);
  };
  const settings = { ...(lastWorkItems().settings as Record<string, unknown>) };
  await ask({ type: 'companySquadSettingsSet', requestId: rid(1), settings: {} }, false);
  await ask({
    type: 'companySquadSettingsSet',
    requestId: rid(2),
    settings: { ...settings, maxParallel: 2, minFreeRamGb: 0, minFreeDiskGb: 0, autoJudge: false },
  });
  await ask({
    type: 'companyAgentRoleSet',
    requestId: rid(3),
    agent: { kind: 'herdr', paneId: PANE },
    description: 'Người soát lỗi',
  });
  const [createdA] = await ask({
    type: 'companyWorkItemCreate',
    requestId: rid(4),
    text: 'Việc A: sửa lỗi đăng nhập',
    assignee: { kind: 'herdr', paneId: PANE },
    priority: 1,
    acceptance: 'Đăng nhập được',
    areas: ['server/auth'],
  });
  const a = String(createdA?.workItemId);
  const [createdB] = await ask({
    type: 'companyWorkItemCreate',
    requestId: rid(5),
    text: 'Việc B: viết test',
    assignee: { kind: 'herdr', paneId: PANE },
    dependsOn: [a],
  });
  const b = String(createdB?.workItemId);
  await ask(
    {
      type: 'companyWorkItemCreate',
      requestId: rid(6),
      text: '   ',
      assignee: { kind: 'herdr', paneId: PANE },
    },
    false,
  );
  await ask(
    {
      type: 'companyWorkItemCreate',
      requestId: rid(7),
      text: 'Việc lạ',
      assignee: { kind: 'herdr', paneId: 'w9:p9' },
    },
    false,
  );
  await ask(
    {
      type: 'companyWorkItemCreate',
      requestId: rid(8),
      text: 'Việc lạ',
      assignee: { kind: 'session', sessionId: 'nope' },
    },
    false,
  );
  await ask(
    {
      type: 'companyWorkItemCreate',
      requestId: rid(9),
      text: 'Việc lạ',
      assignee: { kind: 'herdr', paneId: PANE },
      dependsOn: ['nope'],
    },
    false,
  );
  await ask(
    {
      type: 'companyWorkItemCreate',
      requestId: rid(10),
      text: 'Việc lạ',
      assignee: { kind: 'herdr', paneId: PANE },
      repo: 'C:/not/here',
    },
    false,
  );
  await ask(
    {
      type: 'companyWorkItemCreate',
      requestId: rid(11),
      text: 'Việc lạ',
      assignee: { kind: 'herdr', paneId: PANE },
      agent: 'no-such-agent',
    },
    false,
  );
  await ask(
    {
      type: 'companyWorkItemCreate',
      requestId: rid(12),
      text: 'Việc lạ',
      assignee: { kind: 'bogus' },
    },
    false,
  );
  // A resent create answers with the first item and creates nothing.
  await ask(
    {
      type: 'companyWorkItemCreate',
      requestId: rid(4),
      text: 'Việc A: sửa lỗi đăng nhập',
      assignee: { kind: 'herdr', paneId: PANE },
    },
    false,
  );
  await ask({ type: 'companyWorkItemCancel', requestId: rid(13), id: a }, false);
  await ask(
    { type: 'companyWorkItemDependencies', requestId: rid(14), id: b, dependsOn: [b] },
    false,
  );
  await ask({ type: 'companyWorkItemDependencies', requestId: rid(15), id: b, dependsOn: [] });
  await ask(
    { type: 'companyWorkItemFollowUp', requestId: rid(16), id: a, text: 'Làm tiếp' },
    false,
  );
  await ask({ type: 'companyWorkItemJudge', requestId: rid(17), id: a }, false);
  await ask({ type: 'companyWorkItemCleanWorktree', requestId: rid(18), id: a }, false);
  await ask({ type: 'companyWorkItemCloudPush', requestId: rid(19), id: a }, false);
  await ask({ type: 'companyWorkItemCloudPull', requestId: rid(20), id: a }, false);
  await ask({ type: 'companyCloudIssueClose', requestId: rid(21), issue: 7 }, false);
  await ask({ type: 'companyCloudIssueClose', requestId: rid(22), issue: 0 }, false);
  await ask({ type: 'companyWorkItemMark', requestId: rid(23), id: a, verdict: 'maybe' }, false);
  await ask(
    { type: 'companyWorkItemMark', requestId: rid(24), id: 'nope', verdict: 'done' },
    false,
  );
  await ask({
    type: 'companyWorkItemAssign',
    requestId: rid(25),
    id: b,
    assignee: { kind: 'herdr', paneId: PANE },
    areas: ['server/tests'],
  });
  await ask({ type: 'companyWorkItemCancel', requestId: rid(26), id: a });
  await ask({ type: 'companyWorkItemMark', requestId: rid(27), id: b, verdict: 'failed' });
  await ask({ type: 'libraryWorkItemRestore', requestId: rid(28), workItemId: b }, false);
  await ask({ type: 'companyWorkItemCancel', requestId: rid(29), id: b });
  return lines;
}

async function start(): Promise<void> {
  herdr = new FakeHerdr();
  await herdr.listen();
  board = await launch({
    fakes: ['omp', 'claude', 'agy'],
    env: {
      HERDR_SOCKET_PATH: herdr.endpoint,
      OMP_CLI_ENTRY: OMP_FAKE_ENTRY,
      BUN: process.execPath,
    },
    setup: ({ workspace }) =>
      herdr.reply('agent.list', () => ({
        agents: [
          {
            pane_id: PANE,
            workspace_id: 'w1',
            agent: 'omp',
            agent_status: 'working',
            name: 'fake-agent',
            cwd: workspace,
          },
        ],
      })),
  });
  await herdr.until(() => herdr.requestsTo('agent.list').length > 0);
  conn = await connect(board);
  conn.send({ type: 'companySnapshotRequest', requestId: rid(90) });
  await conn.waitFor('companyWorkItems', 0, 15_000);
  // The folder's work items see the pane once herdr reported it to the board.
  await eventually(
    () => conn.messages.some((m) => m.type === 'herdrAgents' && (m.agents as unknown[]).length > 0),
    15_000,
  );
}

async function stop(): Promise<void> {
  conn?.close();
  await board?.stop();
  await herdr?.close();
}

beforeAll(start, 60_000);
afterAll(stop);

describe('TC-CONTRACT-WORKITEMS-01 work-item commands', () => {
  it('replies match the golden recorded from the Node board', async () => {
    const actual = await commands();
    if (RECORD) writeGolden(GOLDEN, actual);
    expect(actual).toEqual(readGolden(GOLDEN));
  }, 120_000);

  it('the golden pins refusals and the queue moves', () => {
    const golden = readGolden(GOLDEN);
    const results = golden.map((line) => {
      const result = (line.replies as Message[]).find((m) => m.type === 'companyCommandResult');
      return result === undefined ? null : [result.ok, result.errorCode ?? null];
    });
    expect(results[0]).toEqual([false, 'settings_invalid']);
    expect(results[1]).toEqual([true, null]);
    expect(results[3]).toEqual([true, null]);
    expect(results[6]).toEqual([false, 'assignee_unknown']);
    const queued = (golden[4].replies as Message[]).find((m) => m.type === 'companyWorkItems');
    expect((queued?.items as Message[]).map((item) => item.status)).toEqual(['queued', 'queued']);
  });

  // TC-CONTRACT-WI-ATTACHED-01 (task 3.7, §12b.1.6): with workItems listed the folder's work items
  // were served by the Rust host, which printed its marker line on its own stdout.
  it.runIf(listedRustServices().has('workItems'))(
    'with workItems listed the host printed its attached line',
    () => {
      expect(board.output()).toContain('pa-services: workItems attached');
    },
  );

  // TC-CONTRACT-RUN-ATTACHED-01 (task 3.3): opening the folder builds its work items, whose runners
  // the Rust host serves when runners is listed.
  it.runIf(listedRustServices().has('runners'))(
    'with runners listed the host printed its attached line',
    () => {
      expect(board.output()).toContain('pa-services: runners attached');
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
