/**
 * TC-CONTRACT-HTTP-01: the HTTP route inventory of the board today
 * (server/src/httpServer.ts and the route modules it registers).
 */
import * as fs from 'node:fs';
import * as path from 'node:path';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import { httpRequest } from '../src/client.js';
import { type Board, launch, REPO_ROOT } from '../src/launch.js';

/** The SPA is served only when the webview was built next to the CLI bundle;
 *  without it every unmatched route is Fastify's plain 404. */
const SPA_BUILT = fs.existsSync(path.join(REPO_ROOT, 'dist', 'webview', 'index.html'));

let board: Board;
let bearer: string;
beforeAll(async () => {
  board = await launch();
  bearer = `Bearer ${board.token}`;
});
afterAll(async () => {
  await board?.stop();
});

describe('TC-CONTRACT-HTTP-01 route inventory', () => {
  it('GET /api/health answers status, uptime and pid without auth', async () => {
    const response = await httpRequest(board, 'GET', '/api/health');
    expect(response.status).toBe(200);
    expect(response.contentType).toContain('application/json');
    const body = response.json as Record<string, unknown>;
    expect(Object.keys(body).sort()).toEqual(['pid', 'status', 'uptime']);
    expect(body.status).toBe('ok');
    expect(Number.isInteger(body.uptime) && (body.uptime as number) >= 0).toBe(true);
    expect(body.pid).toBe(board.pid);
  });

  it.each(['claude', 'some-provider'])(
    'POST /api/hooks/%s with a valid Bearer answers ok',
    async (providerId) => {
      const response = await httpRequest(board, 'POST', `/api/hooks/${providerId}`, {
        authorization: bearer,
        json: {},
      });
      expect(response.status).toBe(200);
      expect(response.contentType).toContain('text/plain');
      expect(response.text).toBe('ok');
    },
  );

  it('POST /api/hooks/:providerId rejects an id outside [a-z0-9-] with 400', async () => {
    const response = await httpRequest(board, 'POST', '/api/hooks/Bad_Id', {
      authorization: bearer,
      json: {},
    });
    expect(response.status).toBe(400);
  });

  it('GET /api/agent/status lists the caller, sessions and open work', async () => {
    const response = await httpRequest(board, 'GET', '/api/agent/status', {
      authorization: bearer,
    });
    expect(response.status).toBe(200);
    expect(response.json).toMatchObject({
      caller: {},
      sessions: [],
      workItems: [],
      undelivered: [],
      cloudIssues: [],
    });
  });

  it('GET /api/agent/task answers the caller and no items', async () => {
    const response = await httpRequest(board, 'GET', '/api/agent/task', { authorization: bearer });
    expect(response.status).toBe(200);
    expect(response.json).toEqual({ caller: {}, items: [] });
  });

  it('POST /api/agent/report without item and text answers 400', async () => {
    const response = await httpRequest(board, 'POST', '/api/agent/report', {
      authorization: bearer,
      json: {},
    });
    expect(response.status).toBe(400);
    expect(response.json).toEqual({ error: 'Cần số việc và nội dung báo cáo.' });
  });

  it('GET /api/library/proofs/:proofId for an unknown proof answers 404', async () => {
    const response = await httpRequest(board, 'GET', '/api/library/proofs/contract-missing', {
      authorization: bearer,
    });
    expect(response.status).toBe(404);
    expect(response.json).toEqual({ error: 'Không tìm thấy tệp minh chứng.' });
  });

  it('POST /api/voice/transcribe without audio answers 400', async () => {
    const response = await httpRequest(board, 'POST', '/api/voice/transcribe', {
      authorization: bearer,
    });
    expect(response.status).toBe(400);
    expect(response.json).toEqual({ error: 'Không nhận được âm thanh.' });
  });

  it('GET /share/:token for an unknown link answers a 404 page, a malformed one 400', async () => {
    const unknown = await httpRequest(board, 'GET', '/share/contract-unknown-link-0001');
    expect(unknown.status).toBe(404);
    expect(unknown.contentType).toContain('text/html');
    expect((await httpRequest(board, 'GET', '/share/short')).status).toBe(400);
  });

  it.each([
    ['GET', '/'],
    ['GET', '/api/does-not-exist'],
    ['POST', '/does-not-exist'],
  ])('%s %s falls through to the SPA or a 404', async (method, route) => {
    const response = await httpRequest(board, method, route);
    if (SPA_BUILT) {
      expect(response.status).toBe(200);
      expect(response.text).toContain('<div id="root">');
    } else {
      expect(response.status).toBe(404);
    }
  });

  it('CORS preflight echoes any Origin', async () => {
    const response = await httpRequest(board, 'OPTIONS', '/api/health', {
      headers: { origin: 'http://evil.example', 'access-control-request-method': 'GET' },
    });
    expect(response.status).toBe(204);
    expect(response.headers['access-control-allow-origin']).toBe('http://evil.example');
  });
});
