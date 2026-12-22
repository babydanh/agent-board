/**
 * TC-CONTRACT-CLI-01..04: the board command's command-line surface, black box.
 * Expectations describe what server/src/cli.ts and server/src/server.ts do today.
 */
import * as fs from 'node:fs';
import * as path from 'node:path';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import { type Board, launch, runBoard } from '../src/launch.js';

const FLAGS = [
  '--port, -p',
  '--host',
  '--workspace',
  '--allowed-host',
  '--rotate-token',
  '--no-terminal',
  '--no-browser-reaper',
  '--hide-token',
  '--help',
];

describe('TC-CONTRACT-CLI-01 --help', () => {
  it('exits 0 and prints the usage text with every flag', async () => {
    const result = await runBoard(['--help']);
    expect(result.code).toBe(0);
    expect(result.stdout).toContain('Usage: pixel-agents [options]');
    for (const flag of FLAGS) expect(result.stdout).toContain(flag);
  });
});

describe('TC-CONTRACT-CLI-02 invalid --port', () => {
  it.each(['not-a-number', '0', '65536', '3.5'])('rejects --port %s with exit 1', async (value) => {
    const result = await runBoard(['--port', value]);
    expect(result.code).toBe(1);
    expect(result.stderr).toContain(`Invalid --port "${value}"`);
  });

  it('rejects a missing --port value with exit 1', async () => {
    const result = await runBoard(['--port']);
    expect(result.code).toBe(1);
    expect(result.stderr).toContain('Missing value for --port');
  });
});

describe('TC-CONTRACT-CLI-03 ready line', () => {
  it('prints the loopback URL carrying the minted token', async () => {
    const board = await launch();
    try {
      // output() replaces the minted token with <token>, so this line only
      // matches when the printed token IS the one in server.json.
      expect(board.output()).toContain(
        `\n  Pixel Agents server running at http://127.0.0.1:${board.port}/?token=<token>\n`,
      );
    } finally {
      await board.stop();
    }
  });

  it('--hide-token prints the URL with the token redacted and never the token', async () => {
    const board = await launch({ args: ['--hide-token'] });
    try {
      expect(board.output()).toContain(
        `\n  Pixel Agents server running at http://127.0.0.1:${board.port}/?token=[redacted] (token: ~/.pixel-agents/standalone-token)\n`,
      );
      expect(board.output()).not.toContain('<token>');
    } finally {
      await board.stop();
    }
  });
});

describe('TC-CONTRACT-CLI-04 discovery files', () => {
  let board: Board;
  let launchedAt: number;
  beforeAll(async () => {
    launchedAt = Date.now();
    board = await launch();
  });
  afterAll(async () => {
    await board?.stop();
  });

  const dir = () => path.join(board.home, '.pixel-agents');
  const readJson = (file: string) =>
    JSON.parse(fs.readFileSync(file, 'utf-8')) as Record<string, unknown>;
  const entryName = (pid: unknown) => path.join('servers', `${String(pid)}-${board.port}.json`);

  it('server.json carries exactly the discovery fields', () => {
    const config = readJson(path.join(dir(), 'server.json'));
    expect(Object.keys(config).sort()).toEqual(
      ['pid', 'port', 'protocol', 'servesSpa', 'standalone', 'startedAt', 'token'].sort(),
    );
    expect(config.port).toBe(board.port);
    expect(Number.isSafeInteger(config.pid) && (config.pid as number) > 0).toBe(true);
    expect(config.servesSpa).toBe(true);
    expect(config.protocol).toBe(1);
    expect(config.standalone).toEqual({ terminal: true, host: '127.0.0.1', allowedHosts: [] });
    const startedAt = config.startedAt as number;
    expect(Number.isSafeInteger(startedAt)).toBe(true);
    expect(startedAt >= launchedAt && startedAt <= Date.now()).toBe(true);
    // Compared as booleans so a failure never prints the token.
    expect(config.token === board.token).toBe(true);
    expect(/^[A-Za-z0-9-]{16,128}$/.test(board.token)).toBe(true);
  });

  it('the registry entry servers/<pid>-<port>.json equals server.json', () => {
    const config = readJson(path.join(dir(), 'server.json'));
    const entry = path.join(dir(), entryName(config.pid));
    expect(fs.existsSync(entry)).toBe(true);
    expect(JSON.stringify(readJson(entry)) === JSON.stringify(config)).toBe(true);
  });

  it('standalone-token holds the token and a newline', () => {
    const content = fs.readFileSync(path.join(dir(), 'standalone-token'), 'utf-8');
    expect(content === `${board.token}\n`).toBe(true);
  });

  it.skipIf(process.platform === 'win32')('discovery files are mode 0600', () => {
    const config = readJson(path.join(dir(), 'server.json'));
    for (const file of ['server.json', 'standalone-token', entryName(config.pid)]) {
      expect((fs.statSync(path.join(dir(), file)).mode & 0o777).toString(8)).toBe('600');
    }
  });

  it('records --no-terminal and normalized, sorted --allowed-host names', async () => {
    const other = await launch({
      args: ['--no-terminal', '--allowed-host', 'B.example', '--allowed-host', 'a.example'],
    });
    try {
      const config = readJson(path.join(other.home, '.pixel-agents', 'server.json'));
      expect(config.standalone).toEqual({
        terminal: false,
        host: '127.0.0.1',
        allowedHosts: ['a.example', 'b.example'],
      });
    } finally {
      await other.stop();
    }
  });
});
