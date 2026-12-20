/**
 * TC-CONTRACT-CORE-01 (task 3.9, design §12b.5 slice 10): the company core family (settings,
 * model catalog, artifacts, files, attachments, sessions, prompts, contracts, questions,
 * folders, view mode, terminal attach, the webviewReady handshake) recorded against the Node
 * board. Slice 10 replays it with `--engine rust`. Every exchange is a read or a refusal that
 * needs no model: nothing here starts an omp run.
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import { connect, expectReplies, type WsConn } from '../src/client.js';
import { OMP_FAKE_ENTRY, PNG_1X1 } from '../src/fakes.js';
import { type Board, launch, type LaunchOptions } from '../src/launch.js';
import { type Exchange, readGolden, record, writeGolden } from '../src/record.js';

const GOLDEN = fileURLToPath(new URL('../golden/company-core/core.jsonl', import.meta.url));
const rid = (n: number) => `00000000-0000-4000-8000-0000000009${n.toString().padStart(2, '0')}`;
const UNKNOWN = '00000000-0000-4000-8000-00000000dead';

const LAUNCH: LaunchOptions = {
  fakes: ['omp'],
  env: { OMP_CLI_ENTRY: OMP_FAKE_ENTRY, BUN: process.execPath },
  setup: ({ workspace }) => {
    fs.writeFileSync(path.join(workspace, 'README.md'), '# Fixture\nhello\n');
    fs.mkdirSync(path.join(workspace, 'src'));
    fs.writeFileSync(path.join(workspace, 'src', 'main.ts'), 'export const answer = 42;\n');
    fs.writeFileSync(path.join(workspace, 'blob.bin'), Buffer.from([0, 1, 2, 0, 255]));
  },
};

function exchanges(_board?: Board): Exchange[] {
  return [
    { send: { type: 'webviewReady' }, await: ['officeAccess', 'providerCapabilities'] },
    { send: { type: 'companyViewMode', requestId: rid(1), mode: 'company' } },
    { send: { type: 'companyViewMode', requestId: rid(27), mode: 'folder' } },
    { send: { type: 'companySettingsUpdate', requestId: rid(28), roleProfiles: {} } },
    { send: { type: 'companyChatNew', requestId: rid(29), workspacePath: '<home>-missing' } },
    { send: { type: 'companyFileListRequest', requestId: rid(2), path: '' } },
    { send: { type: 'companyFileListRequest', requestId: rid(3), path: 'src' } },
    { send: { type: 'companyFileListRequest', requestId: rid(4), path: '../outside' } },
    { send: { type: 'companyFileReadRequest', requestId: rid(5), path: 'README.md', offset: 0 } },
    {
      send: {
        type: 'companyFileReadRequest',
        requestId: rid(6),
        path: 'src/main.ts',
        offset: 7,
        limit: 5,
      },
    },
    { send: { type: 'companyFileReadRequest', requestId: rid(7), path: 'blob.bin', offset: 0 } },
    { send: { type: 'companyFileReadRequest', requestId: rid(8), path: 'missing.txt', offset: 0 } },
    { send: { type: 'companyArtifactRequest', requestId: rid(9), artifactId: UNKNOWN, offset: 0 } },
    {
      send: {
        type: 'companyArtifactRequest',
        requestId: rid(10),
        artifactId: '../state.json',
        offset: 0,
      },
    },
    {
      send: {
        type: 'companyAttachmentUpload',
        requestId: rid(11),
        fileName: 'dot.png',
        mediaType: 'image/png',
        dataBase64: PNG_1X1.toString('base64'),
      },
    },
    {
      send: {
        type: 'companyAttachmentUpload',
        requestId: rid(12),
        fileName: 'bad.png',
        mediaType: 'image/png',
        dataBase64: '***',
      },
    },
    { send: { type: 'companySessionLogRequest', requestId: rid(13), sessionId: UNKNOWN } },
    { send: { type: 'companySessionInfoRequest', requestId: rid(14), sessionId: UNKNOWN } },
    { send: { type: 'companySessionRename', requestId: rid(15), sessionId: UNKNOWN, name: 'x' } },
    {
      send: {
        type: 'companySessionControl',
        requestId: rid(16),
        sessionId: UNKNOWN,
        runEpoch: 0,
        action: 'pause',
      },
    },
    {
      send: {
        type: 'companyContractDecision',
        requestId: rid(17),
        contractId: UNKNOWN,
        revision: 1,
        decision: 'approve',
      },
    },
    { send: { type: 'companyPromptCancel', requestId: rid(18), promptId: UNKNOWN } },
    { send: { type: 'companyOmpSessionsRequest', requestId: rid(19) } },
    {
      send: {
        type: 'companySessionResume',
        requestId: rid(20),
        file: '<home>-missing.jsonl',
        workspacePath: '<workspace>',
      },
    },
    { send: { type: 'terminalAttach', requestId: rid(21), sessionId: UNKNOWN, runEpoch: 0 } },
    { send: { type: 'companyWorkspaceOpen', requestId: rid(22), path: '<home>-missing' } },
    { send: { type: 'companyFolderForget', requestId: rid(23), path: '<home>-missing' } },
    {
      send: {
        type: 'companyFolderName',
        requestId: rid(24),
        path: '<workspace>',
        name: 'Fixture folder',
      },
    },
    {
      send: {
        type: 'companyArtifactRequest',
        requestId: rid(25),
        artifactId: UNKNOWN,
        offset: 0,
        workspacePath: '<home>-missing',
      },
    },
    { send: { type: 'companyModelCatalogRequest', requestId: rid(26) } },
  ];
}

type Send = Exchange['send'];

/** The temp home and workspace differ per run: goldens keep placeholders in what they send. */
function withPlaceholders(send: Send, board: Board): Send {
  return mapStrings(send, (text) =>
    text.replaceAll(board.workspace, '<workspace>').replaceAll(board.home, '<home>'),
  );
}

function withPaths(send: Send, board: Board): Send {
  return mapStrings(send, (text) =>
    text.replaceAll('<workspace>', board.workspace).replaceAll('<home>', board.home),
  );
}

function mapStrings(send: Send, map: (text: string) => string): Send {
  return Object.fromEntries(
    Object.entries(send).map(([key, value]) => [
      key,
      typeof value === 'string' ? map(value) : value,
    ]),
  );
}

let board: Board;
let conn: WsConn;
async function start(): Promise<void> {
  board = await launch(LAUNCH);
  conn = await connect(board);
}
async function stop(): Promise<void> {
  conn?.close();
  await board?.stop();
}
beforeAll(start);
afterAll(stop);

describe('TC-CONTRACT-CORE-01 company core family', () => {
  it('replies match the golden recorded from the Node board', async () => {
    if (process.env.CONTRACT_RECORD === '1') {
      const lines = await record(
        conn,
        exchanges(board).map((e) => ({ ...e, send: withPaths(e.send, board) })),
        board,
      );
      writeGolden(
        GOLDEN,
        lines.map((line) => ({ ...line, send: withPlaceholders(line.send, board) })),
      );
      await stop();
      await start();
    }
    const golden = readGolden(GOLDEN);
    expect(golden.map((line) => line.send)).toEqual(
      exchanges(board).map((e) => withPlaceholders(e.send, board)),
    );
    const live = golden.map((line) => ({ ...line, send: withPaths(line.send, board) }));
    expect(await expectReplies(conn, live, board)).toEqual([]);
  });
});
