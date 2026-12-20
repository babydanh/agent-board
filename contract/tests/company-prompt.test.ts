/**
 * TC-CONTRACT-PROMPT-01 (task 3.10): a chat prompt submitted over /ws runs end to end against a
 * fake omp that loads the real bridge extension (contract/fakes/bin/omp-bridge.cjs): the board
 * opens a chat session, delivers the prompt, streams the fake turn's text and acknowledges the
 * submit. Recorded against the Node board; `--engine rust` replays the same golden.
 */
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import { connect, expectReplies, type WsConn } from '../src/client.js';
import { OMP_FAKE_ENTRY } from '../src/fakes.js';
import { type Board, launch } from '../src/launch.js';
import { type Exchange, readGolden, record, writeGolden } from '../src/record.js';

const GOLDEN = fileURLToPath(new URL('../golden/company-prompt/prompt.jsonl', import.meta.url));
const OMP_BRIDGE_FAKE = path.join(path.dirname(OMP_FAKE_ENTRY), 'omp-bridge.cjs');
const rid = (n: number) => `00000000-0000-4000-8000-000000000a${n.toString().padStart(2, '0')}`;

/** `<workspace>` stands for the temp workspace, which differs per run. */
function exchanges(workspace: string): Exchange[] {
  const prompt = (n: number) => ({
    requestId: rid(n),
    text: 'hello',
    delivery: 'prompt',
    mode: 'chat',
  });
  return [
    { send: { type: 'webviewReady' }, await: ['officeAccess', 'providerCapabilities'] },
    // No folder named and none active: refused before any session starts.
    { send: { type: 'companyPromptSubmit', prompt: prompt(1) }, await: ['companyCommandResult'] },
    {
      send: { type: 'companyPromptSubmit', prompt: prompt(2), workspacePath: workspace },
      await: ['companyTextDelta', 'companyCommandResult'],
    },
  ];
}

let board: Board;
let conn: WsConn;
async function start(): Promise<void> {
  board = await launch({
    fakes: ['omp'],
    env: { OMP_CLI_ENTRY: OMP_BRIDGE_FAKE, BUN: process.execPath },
  });
  conn = await connect(board);
}
async function stop(): Promise<void> {
  conn?.close();
  await board?.stop();
}
beforeAll(start);
afterAll(stop);

describe('TC-CONTRACT-PROMPT-01 chat prompt submit', () => {
  it('replies match the golden recorded from the Node board', async () => {
    if (process.env.CONTRACT_RECORD === '1') {
      const lines = await record(conn, exchanges(board.workspace), board);
      const placeholders = exchanges('<workspace>');
      writeGolden(
        GOLDEN,
        lines.map((line, index) => ({ ...line, send: placeholders[index]?.send ?? line.send })),
      );
      await stop();
      await start();
    }
    const golden = readGolden(GOLDEN).map((line, index) => ({
      ...line,
      send: exchanges(board.workspace)[index]?.send ?? line.send,
    }));
    expect(golden).toHaveLength(exchanges('').length);
    expect(await expectReplies(conn, golden, board)).toEqual([]);
  }, 60_000);
});
