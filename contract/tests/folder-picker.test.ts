/**
 * TC-CONTRACT-PICK-01..02: companyFolderPick with a fake pwsh
 * (server/src/company/folderPicker.ts). Windows runs the dialog script; every
 * other platform refuses without running anything.
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import { collectReplies, connect, expectReplies, type WsConn } from '../src/client.js';
import { type Board, launch } from '../src/launch.js';
import { type Exchange, readGolden, record, writeGolden } from '../src/record.js';
import type { GoldenLine } from '../src/client.js';

const GOLDEN = fileURLToPath(new URL('../golden/folder-picker/pick.jsonl', import.meta.url));
const rid = (n: number) => `00000000-0000-4000-8000-0000000001${n.toString().padStart(2, '0')}`;
const pick = (n: number): Exchange => ({ send: { type: 'companyFolderPick', requestId: rid(n) } });

/** What the fake dialog answers before each pick, in golden order. */
function dialogAnswers(board: Board): unknown[] {
  return [
    { stdout: path.join(board.workspace, 'picked') + '\r\n' },
    { stdout: '' },
    { stdout: 'relative\\folder' },
    { stdout: path.join(board.workspace, 'missing') },
    { exitCode: 1, stderr: 'dialog failed' },
  ];
}

let board: Board;
let conn: WsConn;
beforeAll(async () => {
  board = await launch({
    fakes: ['pwsh'],
    setup: ({ workspace }) => fs.mkdirSync(path.join(workspace, 'picked')),
  });
  conn = await connect(board);
});
afterAll(async () => {
  conn?.close();
  await board?.stop();
});

describe.runIf(process.platform === 'win32')('TC-CONTRACT-PICK-01 the Windows dialog', () => {
  it('replies match the golden recorded from the Node board', async () => {
    const answers = dialogAnswers(board);
    if (process.env.CONTRACT_RECORD === '1') {
      const lines: GoldenLine[] = [];
      for (const [i, answer] of answers.entries()) {
        board.fakes!.configure('pwsh', answer);
        lines.push(...(await record(conn, [pick(i + 1)], board)));
      }
      writeGolden(GOLDEN, lines);
    }
    const golden = readGolden(GOLDEN);
    expect(golden).toHaveLength(answers.length);
    const before = board.fakes!.calls('pwsh').length;
    for (const [i, answer] of answers.entries()) {
      board.fakes!.configure('pwsh', answer);
      expect(await expectReplies(conn, [golden[i]], board)).toEqual([]);
    }
    // The first program tried is pwsh, and the real dialog never ran.
    expect(board.fakes!.calls('pwsh').length - before).toBe(answers.length);
  });

  it('the golden holds the chosen folder, the cancel and each refusal', () => {
    const replies = readGolden(GOLDEN).map((line) => line.replies[0]);
    expect(replies[0]).toEqual({
      type: 'companyCommandResult',
      requestId: rid(1),
      ok: true,
      workspacePath: '<workspace>\\picked',
    });
    expect(replies[1]).toEqual({ type: 'companyCommandResult', requestId: rid(2), ok: true });
    expect(replies.slice(2).map((reply) => (reply as { errorCode: string }).errorCode)).toEqual([
      'folder_path_invalid',
      'folder_not_found',
      'folder_pick_failed',
    ]);
  });
});

describe.skipIf(process.platform === 'win32')('TC-CONTRACT-PICK-02 other platforms', () => {
  it('refuses with folder_pick_unsupported and runs nothing', async () => {
    const [reply] = await collectReplies(conn, pick(1));
    expect(reply).toEqual({
      type: 'companyCommandResult',
      requestId: rid(1),
      ok: false,
      errorCode: 'folder_pick_unsupported',
      message: 'Hộp chọn thư mục chỉ có khi board chạy trên Windows. Hãy dán đường dẫn thư mục.',
    });
    expect(board.fakes!.calls('pwsh')).toEqual([]);
  });
});
