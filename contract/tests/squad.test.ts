/**
 * TC-CONTRACT-SQUAD-01: the squad command family (design §12b.5, slice 9): every `companySquad*`
 * command a run takes from request to removal, against a fake herdr whose one pane is busy (so the
 * approved item stays queued) and a fake claude as the leader engine, scripted with one proposal.
 * Ids the board mints are normalized, and the test sends them back normalized in the golden's `send`.
 *
 * With `squad` listed, the Rust host must have served the folder's squad: it prints its attached
 * line on its own stdout (TC-CONTRACT-SQ-ATTACHED-01).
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

const GOLDEN = fileURLToPath(new URL('../golden/squad/commands.jsonl', import.meta.url));
const RECORD = process.env.CONTRACT_RECORD === '1';
const rid = (n: number) => `00000000-0000-4000-8000-0000000008${n.toString().padStart(2, '0')}`;
const PANE = 'w1:p1';
/** The leader's one proposal: one row for the busy pane. */
const LEADER_REPLY = {
  assignments: [
    {
      assignee: 'herdr:' + PANE,
      text: 'Sửa nút lưu',
      acceptance: 'Nút lưu chạy',
      priority: 1,
    },
  ],
  note: 'Chia xong.',
  done: false,
};

let herdr: FakeHerdr;
let board: Board;
let conn: WsConn;

function lastOf(type: string): Message {
  const found = [...conn.messages].reverse().find((m) => m.type === type);
  if (found === undefined) throw new Error('no ' + type + ' yet');
  return found;
}

/** The squad's runs, as the last broadcast carried them. */
function runs(): Message[] {
  return lastOf('companySquad').runs as Message[];
}

/** Sends one command and returns it with its normalized replies: its result and the next broadcast. */
async function exchange(send: Message, broadcast: boolean): Promise<GoldenLine> {
  const line = { send, ...(broadcast ? { await: ['companySquad'] } : {}) };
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
    lines.push(await exchange(send, broadcast));
    return conn.messages.filter((m) => m.requestId === send.requestId);
  };
  await ask({ type: 'companySquadRequest', requestId: rid(1), text: '   ' }, false);
  await ask({ type: 'companySquadRequest', requestId: rid(2) }, false);
  await ask({ type: 'companySquadRetry', requestId: rid(3), runId: 'nope' }, false);
  const [started] = await ask({
    type: 'companySquadRequest',
    requestId: rid(4),
    text: 'Sửa nút lưu trên trang cài đặt',
  });
  const runId = String(started?.squadRunId);
  await eventually(() => runs().some((run) => run.status === 'proposed'), 15_000);
  // A resent request answers with the first run and starts nothing.
  await ask(
    { type: 'companySquadRequest', requestId: rid(4), text: 'Sửa nút lưu trên trang cài đặt' },
    false,
  );
  const proposal = runs()[0]?.proposal as Message;
  const proposalId = String(proposal.id);
  await ask({ type: 'companySquadRetry', requestId: rid(5), runId }, false);
  await ask({ type: 'companySquadReply', requestId: rid(6), runId, text: 'Ừ' }, false);
  await ask({ type: 'companySquadRemove', requestId: rid(7), runId }, false);
  await ask({ type: 'companySquadApprove', requestId: rid(8), runId, proposalId, rows: [] }, false);
  await ask({
    type: 'companySquadApprove',
    requestId: rid(9),
    runId,
    proposalId,
    rows: proposal.rows,
  });
  await ask({ type: 'companySquadDismiss', requestId: rid(10), runId, proposalId }, false);
  await ask({ type: 'companySquadCancel', requestId: rid(11), runId });
  await ask({ type: 'companySquadClose', requestId: rid(12), runId }, false);
  await ask({ type: 'companySquadRemove', requestId: rid(13), runId });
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
  board.fakes?.configure('claude', {
    lines: [
      JSON.stringify({
        type: 'result',
        is_error: false,
        subtype: 'success',
        result: '',
        structured_output: LEADER_REPLY,
      }),
    ],
  });
  await herdr.until(() => herdr.requestsTo('agent.list').length > 0);
  conn = await connect(board);
  conn.send({ type: 'companySnapshotRequest', requestId: rid(90) });
  await conn.waitFor('companyWorkItems', 0, 15_000);
  await conn.waitFor('companySquad', 0, 15_000);
  await eventually(
    () => conn.messages.some((m) => m.type === 'herdrAgents' && (m.agents as unknown[]).length > 0),
    15_000,
  );
  // Regular runs led by claude: each proposal waits for the user; the judge stays off.
  const settings = { ...(lastOf('companyWorkItems').settings as Record<string, unknown>) };
  conn.send({
    type: 'companySquadSettingsSet',
    requestId: rid(91),
    workspacePath: board.workspace,
    settings: {
      ...settings,
      engineLeader: 'claude',
      compactSquad: false,
      autoApproveNext: false,
      autoJudge: false,
      minFreeRamGb: 0,
      minFreeDiskGb: 0,
    },
  });
  await eventually(
    () => conn.messages.some((m) => m.requestId === rid(91) && m.ok === true),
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

describe('TC-CONTRACT-SQUAD-01 squad commands', () => {
  it('replies match the golden recorded from the Node board', async () => {
    const actual = await commands();
    if (RECORD) writeGolden(GOLDEN, actual);
    expect(actual).toEqual(readGolden(GOLDEN));
  }, 120_000);

  it('the golden pins refusals and the run moves', () => {
    const golden = readGolden(GOLDEN);
    const results = golden.map((line) => {
      const result = (line.replies as Message[]).find((m) => m.type === 'companyCommandResult');
      return result === undefined ? null : [result.ok, result.errorCode ?? null];
    });
    expect(results[0]).toEqual([false, 'empty_text']);
    expect(results[2]).toEqual([false, 'squad_run_not_found']);
    expect(results[3]).toEqual([true, null]);
    expect(results[8]).toEqual([false, 'squad_rows_invalid']);
    expect(results[9]).toEqual([true, null]);
    const statusAfter = (index: number) =>
      (
        (golden[index]?.replies as Message[]).find((m) => m.type === 'companySquad')
          ?.runs as Message[]
      )[0]?.status;
    expect(statusAfter(3)).toBe('planning');
    expect(statusAfter(9)).toBe('working');
  });

  // TC-CONTRACT-SQ-ATTACHED-01 (task 3.8, §12b.1.6): with squad listed the folder's squad was
  // served by the Rust host, which printed its marker line on its own stdout.
  it.runIf(listedRustServices().has('squad'))(
    'with squad listed the host printed its attached line',
    () => {
      expect(board.output()).toContain('pa-services: squad attached');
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
