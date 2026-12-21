/**
 * TC-CONTRACT-CHAIN-01 (task 3.10): the company chain end to end against a fake omp that loads the
 * real bridge extension and calls the company tools from its instruction text
 * (contract/fakes/bin/omp-bridge.cjs, scenario "company-chain"): a company prompt is planned by
 * the Director, approved by the Advisor and the user, implemented by a Worker, verified by QA
 * (the approved command runs for real) and passed by the Judge. The golden is the ordered tool
 * calls with the board's answers and the final state, recorded against the Node board.
 *
 * TC-CONTRACT-CHAIN-02 (--engine rust only): once the last task is done the Judge is asked for the
 * final report and publishes it. Node never asks (companyRuntime.ts:3391 reads the Contract's
 * embedded task copies, frozen at approval), so this half has no Node golden: the Rust host reads
 * the live task rows on purpose (results.rs maybe_publish_report, report.rs).
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import { connect, type GoldenLine, type Message, type WsConn } from '../src/client.js';
import { OMP_FAKE_ENTRY } from '../src/fakes.js';
import {
  type Board,
  boardCommand,
  boardEngine,
  DEFAULT_BOARD_CMD,
  eventually,
  launch,
} from '../src/launch.js';
import { diff, normalize } from '../src/normalize.js';
import { readGolden, writeGolden } from '../src/record.js';

const GOLDEN = fileURLToPath(new URL('../golden/company-chain/chain.jsonl', import.meta.url));
const OMP_BRIDGE_FAKE = path.join(path.dirname(OMP_FAKE_ENTRY), 'omp-bridge.cjs');
const CHAIN_MS = 90_000;

interface Step {
  role: string;
  tool: string;
  isError: boolean;
  text: string;
}

let board: Board;
let conn: WsConn;
let requests = 0;

beforeAll(async () => {
  board = await launch({
    fakes: ['omp'],
    env: { OMP_CLI_ENTRY: OMP_BRIDGE_FAKE, BUN: process.execPath },
    setup: ({ workspace }) => {
      // The one verification profile the Director may bind to; QA runs it for real.
      fs.writeFileSync(
        path.join(workspace, 'package.json'),
        JSON.stringify({ name: 'chain', private: true, scripts: { test: 'node t.mjs' } }),
      );
      fs.writeFileSync(path.join(workspace, 't.mjs'), 'process.exit(0);\n');
      fs.mkdirSync(path.join(workspace, 'src'));
    },
  });
  board.fakes?.configure('omp-bridge', { scenario: 'company-chain' });
  conn = await connect(board);
}, 60_000);

afterAll(async () => {
  conn?.close();
  await board?.stop();
});

/**
 * The answered calls in the order they were made. The fake logs a call when it is made and its
 * answer later under the call's id: role processes get their answers back in no fixed order.
 */
function steps(): Step[] {
  const file = path.join(board.fakes?.state ?? '', 'omp-bridge-steps.jsonl');
  if (!fs.existsSync(file)) return [];
  const made = new Map<string, Partial<Step>>();
  for (const line of fs.readFileSync(file, 'utf-8').split('\n')) {
    if (line.trim() === '') continue;
    const { id, ...entry } = JSON.parse(line) as Partial<Step> & { id: string };
    made.set(id, { ...made.get(id), ...entry });
  }
  return [...made.values()].filter((step): step is Step => step.text !== undefined);
}

/** One correlated request; its first reply. */
async function ask(message: Message): Promise<Message> {
  const requestId = `00000000-0000-4000-8000-0000000c${(++requests).toString().padStart(4, '0')}`;
  const from = conn.messages.length;
  // A prompt submit is answered on its prompt's own requestId.
  const prompt = message.prompt as Message | undefined;
  conn.send({ ...message, requestId, ...(prompt ? { prompt: { ...prompt, requestId } } : {}) });
  let found: Message | undefined;
  await eventually(() => {
    found = conn.messages.slice(from).find((m) => m.requestId === requestId);
    return found !== undefined;
  }, 10_000);
  return found as Message;
}

async function snapshot(): Promise<Record<string, unknown[]> & Record<string, unknown>> {
  const reply = await ask({ type: 'companySnapshotRequest', workspacePath: board.workspace });
  return reply.snapshot as Record<string, unknown[]> & Record<string, unknown>;
}

async function until(what: string, check: () => boolean | Promise<boolean>): Promise<void> {
  try {
    await eventually(check, CHAIN_MS);
  } catch {
    throw new Error(
      `no ${what}: steps ${JSON.stringify(steps(), null, 1)}\n${board.output().slice(-3_000)}`,
    );
  }
}

type Snapshot = Record<string, unknown> & {
  settings: { verificationProfiles: Record<string, unknown> };
  contracts: Message[];
  tasks: Message[];
  attempts: Message[];
  sessions: Message[];
  evidence: Message[];
  reports: Message[];
};

/** Chat prompt (seeds the verification profiles), company prompt, the user's approval, the run. */
async function driveToJudgePass(): Promise<void> {
  conn.send({ type: 'webviewReady' });
  await conn.waitFor('providerCapabilities');
  const prompt = (text: string, mode: string) => ({
    type: 'companyPromptSubmit',
    workspacePath: board.workspace,
    prompt: { text, delivery: 'prompt', mode },
  });
  expect((await ask(prompt('hello', 'chat'))).type).toBe('companyCommandResult');
  await until('verification profile', async () => {
    const s = (await snapshot()) as Snapshot;
    return Object.keys(s.settings.verificationProfiles).length > 0;
  });
  expect((await ask(prompt('Render team standings.', 'company'))).type).toBe(
    'companyCommandResult',
  );
  let contract: Message | undefined;
  await until('Contract awaiting approval', async () => {
    contract = ((await snapshot()) as Snapshot).contracts.find(
      (c) => c.status === 'awaiting_approval',
    );
    return contract !== undefined;
  });
  const decided = await ask({
    type: 'companyContractDecision',
    workspacePath: board.workspace,
    contractId: contract?.id,
    revision: contract?.revision,
    decision: 'approve',
  });
  expect(decided.type).toBe('companyCommandResult');
  await until('task done', async () =>
    ((await snapshot()) as Snapshot).tasks.some((t) => t.status === 'done'),
  );
}

function parsed(text: string): unknown {
  try {
    return JSON.parse(text) as unknown;
  } catch {
    return text;
  }
}

/**
 * The tool answers up to the Judge's verdict, normalized. `revision` in an answer is the store's
 * journal revision, which counts every commit including session status writes whose number
 * depends on timing, so it is masked; the Contract's own revision is in the final state.
 */
function chainLines(snap: Snapshot): GoldenLine[] {
  const all = steps();
  const judged = all.findIndex((s) => s.tool === 'company_judge_result');
  const lines: GoldenLine[] = all.slice(0, judged + 1).map((step) => {
    const answer = parsed(step.text);
    if (answer !== null && typeof answer === 'object' && 'revision' in answer) {
      (answer as Message).revision = '<revision>';
    }
    return {
      send: { role: step.role, tool: step.tool },
      replies: [normalize({ isError: step.isError, answer }, board)],
    };
  });
  const state = {
    contracts: snap.contracts.map((c) => ({
      code: c.code,
      revision: c.revision,
      status: c.status,
    })),
    tasks: snap.tasks.map((t) => ({
      code: t.code,
      status: t.status,
      attempts: (t.attemptIds as unknown[]).length,
    })),
    attempts: snap.attempts.map((a) => ({
      status: a.status,
      changes: a.changes,
      qa: (a.qaVerdict as Message | undefined)?.verdict,
      judge: (a.judgeVerdict as Message | undefined)?.verdict,
      evidence: (a.evidenceIds as unknown[]).length,
    })),
    evidence: snap.evidence.map((e) => ({
      command: (e.command as Message).id,
      argv: (e.command as Message).argv,
      exitCode: e.exitCode,
    })),
    // The roles that took part. Not the session list itself: the Rust host may mint a second
    // Judge for the report while this is read, and lists sessions in id order (Node: insertion).
    roles: [...new Set(snap.sessions.map((s) => String(s.role)))].sort(),
  };
  lines.push({ send: { state: 'after the Judge pass' }, replies: [normalize(state, board)] });
  return lines;
}

describe('TC-CONTRACT-CHAIN-01 company chain', () => {
  it('runs to a Judge pass as the golden recorded from the Node board', async () => {
    await driveToJudgePass();
    const lines = chainLines((await snapshot()) as Snapshot);
    if (process.env.CONTRACT_RECORD === '1') {
      if (boardCommand() !== DEFAULT_BOARD_CMD) throw new Error('record from the Node board only');
      writeGolden(GOLDEN, lines);
    }
    expect(diff(readGolden(GOLDEN), lines)).toEqual([]);
  }, 200_000);

  // TC-CONTRACT-CHAIN-02: Rust only (see the file comment); no Node golden by design.
  it.skipIf(boardEngine() !== 'rust')(
    'asks the Judge for the final report and publishes it (--engine rust)',
    async () => {
      await until('report', async () => ((await snapshot()) as Snapshot).reports.length > 0);
      const published = steps().find((s) => s.tool === 'company_report');
      expect(published?.isError).toBe(false);
      expect(parsed(published?.text ?? '')).toMatchObject({ accepted: true, revision: 1 });
      const [report] = ((await snapshot()) as Snapshot).reports;
      expect((report.requirements as Message[]).map((r) => r.result)).toEqual(['satisfied']);
      expect((report.verificationEvidenceIds as unknown[]).length).toBe(1);
      expect(report.relatedChanges).toEqual([
        { path: 'src/standings.txt', kind: 'create', summary: 'The standings.' },
      ]);
    },
    120_000,
  );
});
