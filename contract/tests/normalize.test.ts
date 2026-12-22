import { describe, expect, it } from 'vitest';

import { diff, normalize } from '../src/normalize.js';

const ctx = {
  home: 'C:\\Users\\me\\AppData\\Local\\Temp\\pxl-home-1',
  workspace: '/tmp/pxl-ws-1',
  port: 50123,
  token: 'secret-token-abcdef0123',
};

describe('normalize', () => {
  it('replaces the token, the temp paths and the port inside strings', () => {
    expect(
      normalize(
        {
          url: 'http://127.0.0.1:50123/?token=secret-token-abcdef0123',
          file: 'C:\\Users\\me\\AppData\\Local\\Temp\\pxl-home-1\\.pixel-agents\\server.json',
          slashed: 'C:/Users/me/AppData/Local/Temp/pxl-home-1/x',
          cwd: '/tmp/pxl-ws-1/repo',
        },
        ctx,
      ),
    ).toEqual({
      url: 'http://127.0.0.1:<port>/?token=<token>',
      file: '<home>\\.pixel-agents\\server.json',
      slashed: '<home>/x',
      cwd: '<workspace>/repo',
    });
  });

  it('replaces random ids and ISO timestamps but keeps the ids the test sent', () => {
    const sent = '00000000-0000-4000-8000-000000000001';
    expect(
      normalize(
        {
          requestId: sent,
          id: '3f2b8c1e-9a4d-4c7e-8b1f-2d3e4f5a6b7c',
          at: '2026-12-18T12:00:00.123Z',
        },
        { ...ctx, keep: [sent] },
      ),
    ).toEqual({ requestId: sent, id: '<uuid>', at: '<iso>' });
  });

  it('replaces numeric ports, pids, versions and times by key, deep in arrays', () => {
    expect(
      normalize(
        [
          {
            port: 50123,
            pid: 4242,
            startedAt: 1797598811359,
            uptime: 3,
            extensionVersion: '1.5.0',
            count: 2,
          },
        ],
        ctx,
      ),
    ).toEqual([
      {
        port: '<port>',
        pid: '<pid>',
        startedAt: '<time>',
        uptime: '<time>',
        extensionVersion: '<version>',
        count: 2,
      },
    ]);
  });

  it('replaces local wall-clock times as the activity ledger writes them', () => {
    expect(
      normalize({ ts: '2026-12-18 20:24:59', note: 'at 2026-12-18 20:24:59 ok' }, ctx),
    ).toEqual({
      ts: '<local-time>',
      note: 'at <local-time> ok',
    });
  });

  it('replaces a running uptime in milliseconds', () => {
    expect(normalize({ uptimeMs: 1234, durationMs: 604800000 }, ctx)).toEqual({
      uptimeMs: '<time>',
      durationMs: 604800000,
    });
  });

  it('replaces a calendar day under a day key, which changes with the clock', () => {
    expect(normalize({ daily: [{ day: '2026-12-17', label: '2026-12-17' }] }, ctx)).toEqual({
      daily: [{ day: '<day>', label: '2026-12-17' }],
    });
  });
});

describe('diff', () => {
  it('is empty for equal values regardless of key order', () => {
    expect(diff({ a: 1, b: [1, { c: 'x' }] }, { b: [1, { c: 'x' }], a: 1 })).toEqual([]);
  });

  it('names each differing path', () => {
    expect(diff({ a: 1, b: [1, 2], c: 'x' }, { a: 2, b: [1], d: true })).toEqual([
      { path: '$.a', expected: 1, actual: 2 },
      { path: '$.b[1]', expected: 2, actual: undefined },
      { path: '$.c', expected: 'x', actual: undefined },
      { path: '$.d', expected: undefined, actual: true },
    ]);
  });
});
