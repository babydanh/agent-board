/**
 * TS side of the host RPC (task 1.2) against the Rust test server
 * `rust/crates/pa-rpc/examples/echo.rs`: TC-STUB-01..06 plus reverse calls,
 * reconnect resync, the handshake and PIXEL_AGENTS_RUST_SERVICES parsing.
 * Skipped when cargo is not on PATH; PA_RPC_ECHO_BIN may name a prebuilt echo.
 */
import { type ChildProcess, execFile, spawn, spawnSync } from 'node:child_process';
import { randomBytes, randomUUID } from 'node:crypto';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterEach, beforeAll, describe, expect, it } from 'vitest';

import { RustRpcClient, RustRpcError } from '../src/rust/rpcClient.js';
import { parseRustServices, takeRustRpcEnv } from '../src/rust/services.js';
import { createRustStub, stubReady } from '../src/rust/stub.js';

const RUST_DIR = fileURLToPath(new URL('../../rust', import.meta.url));
const BUILD_TIMEOUT_MS = 600_000;
const READY_TIMEOUT_MS = 15_000;
const hasEcho =
  Boolean(process.env.PA_RPC_ECHO_BIN) || spawnSync('cargo', ['--version']).status === 0;

interface CargoMessage {
  reason?: string;
  target?: { name?: string };
  executable?: string;
}

/** Builds the echo example once and returns the executable path. */
function buildEcho(): Promise<string> {
  const prebuilt = process.env.PA_RPC_ECHO_BIN;
  if (prebuilt) return Promise.resolve(prebuilt);
  return new Promise((resolve, reject) => {
    execFile(
      'cargo',
      ['build', '-p', 'pa-rpc', '--example', 'echo', '--message-format=json'],
      { cwd: RUST_DIR, maxBuffer: 64 * 1024 * 1024 },
      (error, stdout, stderr) => {
        if (error) return reject(new Error(`cargo build failed: ${stderr}`));
        const artifact = stdout
          .split('\n')
          .filter(Boolean)
          .map((line) => JSON.parse(line) as CargoMessage)
          .find(
            (m) => m.reason === 'compiler-artifact' && m.target?.name === 'echo' && m.executable,
          );
        if (!artifact?.executable)
          return reject(new Error('cargo build did not report the echo executable'));
        resolve(artifact.executable);
      },
    );
  });
}

function freshEndpoint(): string {
  if (process.platform === 'win32') return `\\\\.\\pipe\\pixel-agents-rpc-test-${randomUUID()}`;
  return path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'pa-rpc-')), 'rpc.sock');
}

let echoBin = '';
const children: ChildProcess[] = [];
const clients: RustRpcClient[] = [];

async function startEcho(endpoint: string, secret: string, roster = ''): Promise<ChildProcess> {
  const child = spawn(echoBin, [], {
    env: {
      ...process.env,
      PIXEL_AGENTS_RPC: endpoint,
      PIXEL_AGENTS_RPC_SECRET: secret,
      ECHO_ROSTER: roster,
    },
    stdio: ['pipe', 'pipe', 'inherit'],
  });
  children.push(child);
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('echo did not get ready')), READY_TIMEOUT_MS);
    let out = '';
    child.stdout?.on('data', (chunk: Buffer) => {
      out += chunk.toString();
      if (out.includes('READY ')) {
        clearTimeout(timer);
        resolve();
      }
    });
    child.once('exit', (code) => reject(new Error(`echo exited early with ${code}`)));
  });
  return child;
}

async function connected(roster = '') {
  const endpoint = freshEndpoint();
  const secret = randomBytes(32).toString('hex');
  const echo = await startEcho(endpoint, secret, roster);
  const client = await RustRpcClient.connect({ endpoint, secret });
  clients.push(client);
  return { endpoint, secret, echo, client };
}

function killed(child: ChildProcess): Promise<void> {
  return new Promise((resolve) => {
    if (child.exitCode !== null || child.signalCode !== null) return resolve();
    child.once('exit', () => resolve());
    child.kill();
  });
}

interface EchoApi {
  say(text: string): Promise<string>;
  sleep(ms: number): Promise<void>;
  fail(): Promise<void>;
  askNode(name: string): Promise<string>;
}

interface RosterApi {
  snapshot(): string[];
  startAgent(pane: string): Promise<{ pane: string }>;
  onChanged(listener: (event: { pane: string }) => void): () => void;
}

const ROSTER_SPEC = {
  members: {
    snapshot: { kind: 'replica' },
    startAgent: { kind: 'rpc' },
    onChanged: { kind: 'event', notification: 'changed' },
  },
} as const;

class TestUserError extends Error {
  constructor(
    message: string,
    readonly code: string | undefined,
  ) {
    super(message);
    this.name = 'TestUserError';
  }
}

describe.skipIf(!hasEcho)('Rust RPC client and stubs', () => {
  beforeAll(async () => {
    echoBin = await buildEcho();
  }, BUILD_TIMEOUT_MS);

  afterEach(async () => {
    for (const client of clients.splice(0)) client.close();
    await Promise.all(children.splice(0).map(killed));
  });

  it('TC-STUB-01: a stub rpc member calls the Rust method', async () => {
    const { client } = await connected();
    const echo = createRustStub<EchoApi>('echo', { members: { say: { kind: 'rpc' } } }, client);
    expect(await echo.say('xin chào')).toBe('xin chào');
  });

  it('TC-STUB-02: an event is re-emitted after the replica updated', async () => {
    const { client } = await connected();
    const roster = createRustStub<RosterApi>('roster', ROSTER_SPEC, client);
    await stubReady(roster);
    const seen: string[][] = [];
    roster.onChanged(() => seen.push([...roster.snapshot()]));
    await roster.startAgent('p1');
    expect(seen).toEqual([['p1']]);
  });

  it('TC-STUB-03: a lost pipe rejects the pending call with a typed error', async () => {
    const { client, echo } = await connected();
    const stub = createRustStub<EchoApi>('echo', { members: { sleep: { kind: 'rpc' } } }, client);
    const failure = stub.sleep(30_000).catch((error: unknown) => error);
    await killed(echo);
    const error = await failure;
    expect(error).toBeInstanceOf(RustRpcError);
    expect(error).toMatchObject({ code: 'disconnected' });
  });

  it('TC-STUB-04: startAgent resolves only after snapshot() lists the new pane', async () => {
    const { client } = await connected('p0');
    const roster = createRustStub<RosterApi>('roster', ROSTER_SPEC, client);
    await stubReady(roster);
    await roster.startAgent('p2');
    expect(roster.snapshot()).toEqual(['p0', 'p2']);
  });

  it('TC-STUB-05: a service error is rehydrated to its TS class', async () => {
    const { client } = await connected();
    const stub = createRustStub<EchoApi>(
      'echo',
      {
        members: { fail: { kind: 'rpc' } },
        errors: { TestUserError: (message, code) => new TestUserError(message, code) },
      },
      client,
    );
    const failure = stub.fail();
    await expect(failure).rejects.toBeInstanceOf(TestUserError);
    await expect(failure).rejects.toMatchObject({ code: 'nope', message: 'echo refused' });
  });

  it('a reverse call from Rust reaches the stub handler', async () => {
    const { client } = await connected();
    const stub = createRustStub<EchoApi>(
      'echo',
      {
        members: { askNode: { kind: 'rpc' } },
        reverse: { whoami: (name: string) => `node:${name}` },
      },
      client,
    );
    expect(await stub.askNode('herdr')).toBe('node:herdr');
  });

  it('after a reconnect the replica is refetched', async () => {
    const { client, echo, endpoint, secret } = await connected('a');
    const roster = createRustStub<RosterApi>('roster', ROSTER_SPEC, client);
    await stubReady(roster);
    expect(roster.snapshot()).toEqual(['a']);
    await killed(echo);
    await startEcho(endpoint, secret, 'b');
    await expect.poll(() => roster.snapshot(), { timeout: 10_000 }).toEqual(['b']);
  });

  it('a wrong secret is refused at connect', async () => {
    const endpoint = freshEndpoint();
    await startEcho(endpoint, randomBytes(32).toString('hex'));
    const attempt = RustRpcClient.connect({ endpoint, secret: 'wrong' });
    await expect(attempt).rejects.toMatchObject({ code: 'unauthorized' });
  });
});

describe('Rust RPC env', () => {
  const saved = { ...process.env };
  afterEach(() => {
    for (const key of Object.keys(process.env)) if (!(key in saved)) delete process.env[key];
    Object.assign(process.env, saved);
  });

  it('TC-STUB-06: an agent child spawned after takeRustRpcEnv has no PIXEL_AGENTS_RPC*', () => {
    process.env.PIXEL_AGENTS_RPC = 'endpoint';
    process.env.PIXEL_AGENTS_RPC_SECRET = 'secret';
    const taken = takeRustRpcEnv(process.env);
    const child = spawnSync(
      process.execPath,
      [
        '-e',
        "process.stdout.write(Object.keys(process.env).filter((k) => k.startsWith('PIXEL_AGENTS_RPC')).join(','))",
      ],
      { env: process.env, encoding: 'utf-8' },
    );
    expect(taken).toMatchObject({ endpoint: 'endpoint', secret: 'secret' });
    expect(child.stdout).toBe('');
  });

  it('takeRustRpcEnv returns null without an endpoint and secret', () => {
    expect(takeRustRpcEnv({})).toBeNull();
  });

  it('parses PIXEL_AGENTS_RUST_SERVICES as a trimmed, deduplicated set', () => {
    expect([...parseRustServices(' herdr, Ledger,,herdr ')]).toEqual(['herdr', 'ledger']);
    expect(parseRustServices(undefined).size).toBe(0);
  });
});
