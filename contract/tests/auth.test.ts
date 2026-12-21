/**
 * TC-CONTRACT-AUTH-01..05: who may connect and who may act, black box.
 * Expectations describe the Node server today: server/src/wsAuth.ts,
 * httpServer.ts (registerWebSocketRoute), clientMessageHandler.ts
 * (refuseReadOnly) and company/clientCommands.ts (handleCompanyCommand).
 */
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import { closeOf, connect, expectReplies, httpRequest } from '../src/client.js';
import { type Board, boardEngine, eventually, launch } from '../src/launch.js';
import { type Exchange, readGolden, record, writeGolden } from '../src/record.js';

const GOLDEN = fileURLToPath(new URL('../golden/auth/read-only-refusals.jsonl', import.meta.url));
const WRONG_TOKEN = 'wrong-token-00000000';
const FOREIGN_ORIGIN = 'http://evil.example';

/** Fixed request ids, so the golden can pin the correlation itself. */
const rid = (n: number) => `00000000-0000-4000-8000-0000000000${n.toString().padStart(2, '0')}`;

/** Commands a read-only socket may send; every one gets an answer, never silence. */
const READ_ONLY_EXCHANGES: Exchange[] = [
  { send: { type: 'companySnapshotRequest', requestId: rid(1) } },
  { send: { type: 'ledgerViewRequest', requestId: rid(2) } },
  { send: { type: 'fleetRequest', requestId: rid(3) } },
  { send: { type: 'shareListRequest', requestId: rid(4) } },
  { send: { type: 'projectTreeRequest', requestId: rid(5) } },
  { send: { type: 'setSoundEnabled', enabled: false }, await: ['settingsLoaded'] },
  {
    send: { type: 'setHooksEnabled', providerId: 'claude', enabled: true },
    await: ['hooksStatus'],
  },
  {
    send: { type: 'addExternalAssetDirectory', path: '/contract/assets' },
    await: ['externalAssetDirectoriesUpdated'],
  },
  { send: { type: 'saveAreaMappings', mappings: {} }, await: ['areaMappingsLoaded'] },
];

/**
 * Legacy pixel-office settings messages: Node still answers them, the Rust engine drops them by
 * decision D2 (no legacy office or hooks port) and D1 (no VS Code extension). Only the VS Code
 * adapter and Node's clientMessageHandler use these replies; webview-ui never does. Their golden
 * entries apply to the Node engine only; under Rust the test below holds the security property.
 */
const LEGACY_SETTINGS_TYPES = new Set([
  'setSoundEnabled',
  'setHooksEnabled',
  'addExternalAssetDirectory',
  'saveAreaMappings',
]);
const LEGACY_REPLY_TYPES = [
  'settingsLoaded',
  'hooksStatus',
  'externalAssetDirectoriesUpdated',
  'areaMappingsLoaded',
];
const isLegacySettings = (send: { type?: unknown }) => LEGACY_SETTINGS_TYPES.has(String(send.type));

/** The golden lines the engine under test answers (D1/D2: Rust drops the legacy settings). */
function forEngine<T extends { send: { type?: unknown } }>(lines: T[]): T[] {
  return boardEngine() === 'rust' ? lines.filter((line) => !isLegacySettings(line.send)) : lines;
}

let board: Board;
beforeAll(async () => {
  board = await launch();
});
afterAll(async () => {
  await board?.stop();
});

async function officeAccess(options: Parameters<typeof connect>[1]): Promise<unknown> {
  const conn = await connect(board, options);
  try {
    conn.send({ type: 'webviewReady' });
    return (await conn.waitFor('officeAccess')).readOnly;
  } finally {
    conn.close();
  }
}

describe('TC-CONTRACT-AUTH-01 a wrong token stays connected read-only', () => {
  it.each([
    ['a wrong token', WRONG_TOKEN],
    ['no token', null],
  ])('%s connects, stays open and is told it is read-only first', async (_label, token) => {
    const conn = await connect(board, { token });
    try {
      conn.send({ type: 'webviewReady' });
      await conn.waitFor('officeAccess');
      expect(conn.messages[0]).toEqual({ type: 'officeAccess', readOnly: true });
      expect((await conn.waitFor('terminalAvailability')).available).toBe(false);
      expect(conn.isOpen()).toBe(true);
    } finally {
      conn.close();
    }
  });

  it('the valid token is privileged', async () => {
    expect(await officeAccess({})).toBe(false);
  });

  it('read-only commands get the recorded correlated refusals and the socket stays open', async () => {
    const conn = await connect(board, { token: WRONG_TOKEN });
    try {
      if (process.env.CONTRACT_RECORD === '1') {
        writeGolden(GOLDEN, await record(conn, READ_ONLY_EXCHANGES, board));
      }
      const golden = readGolden(GOLDEN);
      expect(golden.map((line) => line.send)).toEqual(READ_ONLY_EXCHANGES.map((e) => e.send));
      expect(await expectReplies(conn, forEngine(golden), board)).toEqual([]);
      expect(conn.isOpen()).toBe(true);
    } finally {
      conn.close();
    }
  });

  it.runIf(boardEngine() === 'rust')(
    'under Rust a read-only socket sending the legacy settings changes nothing and stays usable',
    async () => {
      const conn = await connect(board, { token: WRONG_TOKEN });
      try {
        for (const exchange of READ_ONLY_EXCHANGES.filter((e) => isLegacySettings(e.send))) {
          conn.send(exchange.send);
        }
        conn.send({ type: 'webviewReady' });
        expect(await conn.waitFor('officeAccess')).toEqual({
          type: 'officeAccess',
          readOnly: true,
        });
        // A second socket with the valid token sees no setting applied by the read-only one.
        const privileged = await connect(board, {});
        try {
          privileged.send({ type: 'webviewReady' });
          await privileged.waitFor('officeAccess');
          await new Promise((resolve) => setTimeout(resolve, 300));
          const legacy = [...conn.messages, ...privileged.messages].filter((m) =>
            LEGACY_REPLY_TYPES.includes(String(m.type)),
          );
          expect(legacy).toEqual([]);
        } finally {
          privileged.close();
        }
        expect(conn.isOpen()).toBe(true);
      } finally {
        conn.close();
      }
    },
  );

  it('the golden holds the refusals the Node code sends', () => {
    const replies = readGolden(GOLDEN).map((line) => line.replies);
    expect(replies[0]).toEqual([
      {
        type: 'companyCommandResult',
        requestId: rid(1),
        ok: false,
        errorCode: 'forbidden',
        message: 'Kết nối này không được phép chạy lệnh công ty.',
      },
    ]);
    expect(replies[1]).toEqual([
      {
        type: 'ledgerCommandResult',
        requestId: rid(2),
        ok: false,
        reason: 'Kết nối này chỉ xem được; không gửi được lệnh cây git.',
      },
    ]);
    expect(replies[2]).toEqual([
      {
        type: 'fleetCommandResult',
        requestId: rid(3),
        ok: false,
        code: 'forbidden',
        reason: 'Kết nối chỉ đọc không được phép xem Cloud.',
      },
    ]);
    expect(replies[3]).toEqual([
      {
        type: 'shareResult',
        requestId: rid(4),
        ok: false,
        shares: [],
        reason: 'Kết nối chỉ đọc không được phép share session.',
      },
    ]);
    expect(replies[4]).toEqual([
      {
        type: 'projectCommandResult',
        requestId: rid(5),
        command: 'settingsSet',
        ok: false,
        reason: 'Chỉ kết nối được cấp quyền mới được quản lý Project.',
      },
    ]);
    expect(replies[5]).toHaveLength(1);
    expect(replies[5][0]).toMatchObject({ type: 'settingsLoaded', soundEnabled: true });
    expect(replies[6]).toEqual([{ type: 'hooksStatus', providerId: 'claude', installed: false }]);
    expect(replies[7]).toEqual([{ type: 'externalAssetDirectoriesUpdated', dirs: [] }]);
    expect(replies[8]).toEqual([{ type: 'areaMappingsLoaded', mappings: {} }]);
  });
});

describe('TC-CONTRACT-AUTH-02 untrusted host', () => {
  it('a valid token under an unlisted Host is read-only and the server says why', async () => {
    const host = `evil.example:${board.port}`;
    expect(await officeAccess({ host })).toBe(true);
    await eventually(() =>
      board.output().includes(`Tokened connection via Host "${host}" is read-only`),
    );
  });

  it('a rebound page (Origin matches Host, valid token) is read-only', async () => {
    const host = `rebound.example:${board.port}`;
    expect(await officeAccess({ host, origin: `http://${host}` })).toBe(true);
  });

  it('a name given with --allowed-host is privileged', async () => {
    const proxied = await launch({ args: ['--allowed-host', 'proxy.example'] });
    try {
      const conn = await connect(proxied, {
        host: 'proxy.example',
        origin: 'https://proxy.example',
      });
      try {
        conn.send({ type: 'webviewReady' });
        expect((await conn.waitFor('officeAccess')).readOnly).toBe(false);
      } finally {
        conn.close();
      }
    } finally {
      await proxied.stop();
    }
  });
});

describe('TC-CONTRACT-AUTH-03 foreign Origin', () => {
  it.each([[FOREIGN_ORIGIN], ['null'], ['http://127.0.0.1:1']])(
    'Origin %s closes /ws with 4003 even with the valid token',
    async (origin) => {
      expect(await closeOf(board, { origin })).toEqual({ code: 4003, reason: 'forbidden origin' });
    },
  );

  it('a foreign Origin without a token closes with 4003 too', async () => {
    expect(await closeOf(board, { origin: FOREIGN_ORIGIN, token: null })).toEqual({
      code: 4003,
      reason: 'forbidden origin',
    });
  });

  it('the board origin itself connects privileged', async () => {
    expect(await officeAccess({ origin: `http://127.0.0.1:${board.port}` })).toBe(false);
  });
});

describe('TC-CONTRACT-AUTH-04 Bearer-only HTTP routes', () => {
  const ROUTES: [string, string, unknown][] = [
    ['POST', '/api/hooks/claude', 'unauthorized'],
    ['GET', '/api/agent/status', { error: 'unauthorized' }],
    ['GET', '/api/agent/task', { error: 'unauthorized' }],
    ['POST', '/api/agent/report', { error: 'unauthorized' }],
    ['GET', '/api/library/proofs/contract-proof', { error: 'Không có quyền truy cập.' }],
    ['POST', '/api/voice/transcribe', { error: 'unauthorized' }],
    ['POST', '/api/voice/capture', { error: 'unauthorized' }],
  ];

  it.each(ROUTES)('%s %s answers 401 without the Bearer header', async (method, route, body) => {
    const attempts = [
      { authorization: undefined, query: '' },
      { authorization: `Bearer ${WRONG_TOKEN}`, query: '' },
      // The raw token without the scheme, and the token as a query, are not Bearer.
      { authorization: board.token, query: '' },
      { authorization: undefined, query: `?token=${board.token}` },
    ];
    for (const { authorization, query } of attempts) {
      const response = await httpRequest(board, method, route + query, { authorization });
      expect(response.status).toBe(401);
      expect(typeof body === 'string' ? response.text : response.json).toEqual(body);
    }
  });
});

describe('TC-CONTRACT-AUTH-05 close codes', () => {
  it('/terminal/:agentId without a token or with a wrong one closes 4001', async () => {
    for (const token of [null, WRONG_TOKEN]) {
      expect(await closeOf(board, { path: '/terminal/1', token })).toEqual({
        code: 4001,
        reason: 'unauthorized',
      });
    }
  });

  it('/terminal/:agentId with the token from a foreign Origin or unlisted Host closes 4003', async () => {
    const refusal = { code: 4003, reason: 'forbidden origin' };
    expect(await closeOf(board, { path: '/terminal/1', origin: FOREIGN_ORIGIN })).toEqual(refusal);
    expect(await closeOf(board, { path: '/terminal/1', host: 'evil.example' })).toEqual(refusal);
  });

  it('/terminal/:agentId for an agent with no PTY closes 4004', async () => {
    expect(await closeOf(board, { path: '/terminal/1' })).toEqual({
      code: 4004,
      reason: 'no terminal for agent',
    });
  });

  it('/share-ws/:token for an unknown link closes 4404, from a foreign Origin 4003', async () => {
    const path = '/share-ws/contract-unknown-link-0001';
    expect(await closeOf(board, { path, token: null })).toEqual({
      code: 4404,
      reason: 'unknown link',
    });
    expect(await closeOf(board, { path, token: null, origin: FOREIGN_ORIGIN })).toEqual({
      code: 4003,
      reason: 'forbidden origin',
    });
  });
});
