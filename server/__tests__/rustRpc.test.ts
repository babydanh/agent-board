/**
 * TS side of the host RPC (task 1.2) against the Rust test server
 * `rust/crates/pa-rpc/examples/echo.rs`: TC-STUB-01..06 plus reverse calls,
 * reconnect resync, the handshake and PIXEL_AGENTS_RUST_SERVICES parsing.
 * Skipped when cargo is not on PATH; PA_RPC_ECHO_BIN may name a prebuilt echo.
 */
import { type ChildProcess, execFile, spawn, spawnSync } from 'node:child_process';
import { createHmac, randomBytes, randomUUID } from 'node:crypto';
import * as fs from 'node:fs';
import * as net from 'node:net';
import * as os from 'node:os';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';

import { CompanyError } from '../src/company/companyError.js';
import { RustRpcClient, RustRpcError } from '../src/rust/rpcClient.js';
import { parseRustServices, takeRustRpcEnv } from '../src/rust/services.js';
import { createRustStub, stubReady, type StubSpec } from '../src/rust/stub.js';

const RUST_DIR = fileURLToPath(new URL('../../rust', import.meta.url));
const CLI_JS = fileURLToPath(new URL('../../dist/cli.js', import.meta.url));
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
  dispose(): void;
}

const ECHO_SPEC: StubSpec<EchoApi> = {
  members: {
    say: { kind: 'rpc' },
    sleep: { kind: 'rpc' },
    fail: { kind: 'rpc' },
    askNode: { kind: 'rpc' },
  },
};

const ROSTER_SPEC: StubSpec<RosterApi> = {
  members: {
    snapshot: { kind: 'replica' },
    startAgent: { kind: 'rpc' },
    onChanged: { kind: 'event', notification: 'changed' },
    dispose: { kind: 'detach' },
  },
};

/** Connects, retrying while the server still holds the previous (closing) peer. */
async function connectWhenFree(endpoint: string, secret: string): Promise<RustRpcClient> {
  let client: RustRpcClient | undefined;
  await expect
    .poll(
      async () => {
        client = await RustRpcClient.connect({ endpoint, secret }).catch(() => undefined);
        return client !== undefined;
      },
      { timeout: 10_000 },
    )
    .toBe(true);
  clients.push(client as RustRpcClient);
  return client as RustRpcClient;
}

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
    const echo = createRustStub<EchoApi>('echo', ECHO_SPEC, client);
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
    const stub = createRustStub<EchoApi>('echo', ECHO_SPEC, client);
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
        ...ECHO_SPEC,
        errors: { TestUserError: (message, code) => new TestUserError(message, code) },
      },
      client,
    );
    const failure = stub.fail();
    await expect(failure).rejects.toBeInstanceOf(TestUserError);
    await expect(failure).rejects.toMatchObject({ code: 'nope', message: 'echo refused' });
  });

  it('TC-STUB-07: a reverse call from Rust reaches the stub handler', async () => {
    const { client } = await connected();
    const stub = createRustStub<EchoApi>(
      'echo',
      { ...ECHO_SPEC, reverse: { whoami: (name: string) => `node:${name}` } },
      client,
    );
    expect(await stub.askNode('herdr')).toBe('node:herdr');
  });

  it('TC-STUB-07: a throwing reverse handler reaches Rust as a typed CompanyError', async () => {
    const { client } = await connected();
    const stub = createRustStub<EchoApi>(
      'echo',
      {
        ...ECHO_SPEC,
        reverse: {
          whoami: () => {
            throw new CompanyError('usage_unavailable', 'no usage here');
          },
        },
      },
      client,
    );
    const failure = stub.askNode('usage');
    await expect(failure).rejects.toBeInstanceOf(CompanyError);
    await expect(failure).rejects.toMatchObject({
      code: 'usage_unavailable',
      message: 'no usage here',
    });
  });

  it('a member deadlineMs overrides the client default', async () => {
    const { client } = await connected();
    const stub = createRustStub<EchoApi>(
      'echo',
      { members: { ...ECHO_SPEC.members, sleep: { kind: 'rpc', deadlineMs: 100 } } },
      client,
    );
    const started = Date.now();
    await expect(stub.sleep(5_000)).rejects.toMatchObject({ code: 'timeout' });
    expect(Date.now() - started).toBeLessThan(2_000);
  });

  it('a member with deadlineMs null waits past the client default', async () => {
    const endpoint = freshEndpoint();
    const secret = randomBytes(32).toString('hex');
    await startEcho(endpoint, secret);
    const client = await RustRpcClient.connect({ endpoint, secret, callTimeoutMs: 50 });
    clients.push(client);
    const stub = createRustStub<EchoApi>(
      'echo',
      { members: { ...ECHO_SPEC.members, sleep: { kind: 'rpc', deadlineMs: null } } },
      client,
    );
    await expect(stub.sleep(300)).resolves.toBeNull();
  });

  it('TC-STUB-08: dispose detaches the stub; a new connection is still served', async () => {
    const { client, endpoint, secret } = await connected();
    const roster = createRustStub<RosterApi>('roster', ROSTER_SPEC, client);
    await stubReady(roster);
    const seen: string[] = [];
    roster.onChanged((event) => seen.push(event.pane));
    roster.dispose();
    await client.call('roster.startAgent', ['p1']);
    expect(seen).toEqual([]);

    client.close();
    const next = await connectWhenFree(endpoint, secret);
    const again = createRustStub<RosterApi>('roster', ROSTER_SPEC, next);
    await stubReady(again);
    await again.startAgent('p2');
    expect(again.snapshot()).toEqual(['p1', 'p2']);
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

  it('a second connection is refused as busy while the first is alive', async () => {
    const { endpoint, secret } = await connected();
    await expect(RustRpcClient.connect({ endpoint, secret })).rejects.toMatchObject({
      code: 'busy',
    });
  });

  it('a wrong secret is refused at connect', async () => {
    const endpoint = freshEndpoint();
    await startEcho(endpoint, randomBytes(32).toString('hex'));
    const attempt = RustRpcClient.connect({ endpoint, secret: 'wrong' });
    await expect(attempt).rejects.toMatchObject({ code: 'unauthorized' });
  });
});

interface WireFrame {
  id?: unknown;
  method?: string;
  params?: { nonce?: unknown } & Record<string, unknown>;
}

/** One connection the fake Rust server accepted. */
interface FakeConnection {
  socket: net.Socket;
  /** The hello frame, once received. */
  hello?: WireFrame;
  /** Frames after the hello, in arrival order. */
  frames: WireFrame[];
  /** Writes raw NDJSON lines in one chunk. */
  send(...frames: object[]): void;
  /** Answers the hello the way pa-rpc does (protocol and server proof). */
  answerHello(): void;
}

/**
 * A stand-in for the Rust server so tests control frame timing exactly.
 * Hellos are answered at once unless `holdHello(n)` is true for the n-th connection.
 */
async function fakeRustServer(
  secret: string,
  options: {
    holdHello?: (index: number) => boolean;
    onFrame?: (c: FakeConnection, f: WireFrame) => void;
    /** Answer hellos as an impostor that does not know the secret. */
    forgeProof?: boolean;
  } = {},
) {
  const endpoint = freshEndpoint();
  const connections: FakeConnection[] = [];
  const server = net.createServer((socket) => {
    const index = connections.length;
    const connection: FakeConnection = {
      socket,
      frames: [],
      send: (...frames) => socket.write(frames.map((f) => `${JSON.stringify(f)}\n`).join('')),
      answerHello: () => {
        const nonce = connection.hello?.params?.nonce;
        const proof =
          typeof nonce === 'string'
            ? createHmac('sha256', options.forgeProof ? 'guess' : secret)
                .update(nonce)
                .digest('hex')
            : undefined;
        connection.send({ jsonrpc: '2.0', id: 0, result: { protocol: 1, proof } });
      },
    };
    connections.push(connection);
    let buffer = '';
    socket.setEncoding('utf8');
    socket.on('error', () => undefined);
    socket.on('data', (chunk: string) => {
      const lines = (buffer + chunk).split('\n');
      buffer = lines.pop() ?? '';
      for (const line of lines) {
        const frame = JSON.parse(line) as WireFrame;
        if (!connection.hello) {
          connection.hello = frame;
          if (!options.holdHello?.(index)) connection.answerHello();
          continue;
        }
        connection.frames.push(frame);
        options.onFrame?.(connection, frame);
      }
    });
  });
  await new Promise<void>((resolve) => server.listen(endpoint, resolve));
  fakeServers.push(server);
  return { endpoint, connections };
}

const fakeServers: net.Server[] = [];

describe('Rust RPC client against a scripted server', () => {
  const secret = 'fake-secret';
  afterEach(async () => {
    for (const client of clients.splice(0)) client.close();
    await Promise.all(
      fakeServers.splice(0).map((server) => {
        server.close();
        return Promise.resolve();
      }),
    );
  });

  async function connectTo(endpoint: string): Promise<RustRpcClient> {
    const client = await RustRpcClient.connect({ endpoint, secret });
    clients.push(client);
    return client;
  }

  it('close() during a reconnect handshake leaves the client closed', async () => {
    const fake = await fakeRustServer(secret, { holdHello: (index) => index === 1 });
    const client = await connectTo(fake.endpoint);
    fake.connections[0].socket.destroy();
    await expect
      .poll(() => fake.connections[1]?.hello !== undefined, { timeout: 5_000 })
      .toBe(true);
    client.close();
    const second = fake.connections[1];
    const closed = new Promise<boolean>((resolve) =>
      second.socket.once('close', () => resolve(true)),
    );
    second.answerHello();
    expect(await Promise.race([closed, sleep(2_000).then(() => false)])).toBe(true);
    await expect(client.call('echo.say', ['x'], 200)).rejects.toMatchObject({
      code: 'disconnected',
    });
  });

  it('a server that cannot prove the secret is refused', async () => {
    const fake = await fakeRustServer(secret, { forgeProof: true });
    await expect(RustRpcClient.connect({ endpoint: fake.endpoint, secret })).rejects.toMatchObject({
      code: 'unauthorized',
    });
  });

  it('a failed first replica fetch is logged, not an unhandled rejection', async () => {
    const fake = await fakeRustServer(secret);
    const client = await connectTo(fake.endpoint);
    client.close();
    const unhandled = vi.fn();
    const logged = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    process.on('unhandledRejection', unhandled);
    try {
      const roster = createRustStub<RosterApi>('roster', ROSTER_SPEC, client);
      await sleep(50);
      expect(unhandled).not.toHaveBeenCalled();
      expect(logged).toHaveBeenCalledWith(expect.stringContaining('rust roster'));
      await expect(stubReady(roster)).rejects.toMatchObject({ code: 'disconnected' });
    } finally {
      process.off('unhandledRejection', unhandled);
      logged.mockRestore();
    }
  });

  it('a replica snapshot older than an applied notification is ignored', async () => {
    const fake = await fakeRustServer(secret, {
      onFrame: (connection, frame) => {
        if (frame.method !== 'roster.$replica') return;
        // The reply (older state) and a newer notification arrive in one chunk.
        connection.send(
          { jsonrpc: '2.0', id: frame.id, result: { version: 1, state: { snapshot: ['old'] } } },
          {
            jsonrpc: '2.0',
            method: 'roster.$replica',
            params: { version: 2, state: { snapshot: ['new'] } },
          },
        );
      },
    });
    const client = await connectTo(fake.endpoint);
    const roster = createRustStub<RosterApi>('roster', ROSTER_SPEC, client);
    await stubReady(roster);
    await sleep(20);
    expect(roster.snapshot()).toEqual(['new']);
  });

  it.each([
    [-32001, 'timeout'],
    [-32004, 'disconnected'],
  ])('wire error %i is rehydrated with code %s', async (wireCode, code) => {
    const fake = await fakeRustServer(secret, {
      onFrame: (connection, frame) =>
        connection.send({
          jsonrpc: '2.0',
          id: frame.id,
          error: { code: wireCode, message: 'from rust', data: { class: 'RpcX', code: null } },
        }),
    });
    const client = await connectTo(fake.endpoint);
    await expect(client.call('echo.say', ['x'])).rejects.toMatchObject({ code });
  });

  // 3-byte UTF-8 characters: under 16 Mi UTF-16 units, over Rust's 16 MiB frame limit in bytes.
  const pastFrameLimit = () => 'ệ'.repeat(5_600_000);

  it('TC-RPC-FRAME-01 a call past the frame limit in UTF-8 bytes is refused before it is sent; the pipe stays up', async () => {
    const fake = await fakeRustServer(secret, {
      onFrame: (connection, frame) =>
        connection.send({ jsonrpc: '2.0', id: frame.id, result: 'ok' }),
    });
    const client = await connectTo(fake.endpoint);
    await expect(client.call('echo.say', [pastFrameLimit()])).rejects.toMatchObject({
      code: 'frame_too_large',
    });
    await expect(client.call('echo.say', ['small'])).resolves.toBe('ok');
    expect(fake.connections).toHaveLength(1);
    expect(fake.connections[0].frames).toHaveLength(1);
  });

  it('TC-RPC-FRAME-02 a reverse-call answer past the frame limit goes back as an error, not as the frame', async () => {
    const fake = await fakeRustServer(secret);
    const client = await connectTo(fake.endpoint);
    client.handle('big.answer', () => pastFrameLimit());
    fake.connections[0].send({ jsonrpc: '2.0', id: 9, method: 'big.answer', params: null });
    await expect.poll(() => fake.connections[0].frames.length, { timeout: 5_000 }).toBe(1);
    const reply = fake.connections[0].frames[0] as {
      id?: unknown;
      result?: unknown;
      error?: { data?: { code?: unknown } };
    };
    expect(reply.id).toBe(9);
    expect(reply.result).toBeUndefined();
    expect(reply.error?.data?.code).toBe('frame_too_large');
  });
});

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

interface PairApi {
  first(): Promise<void>;
  second(): Promise<void>;
}

describe('StubSpec typing', () => {
  it('TC-STUB-09: a StubSpec missing a member fails tsc', () => {
    // @ts-expect-error -- `second` has no member kind
    const partial: StubSpec<PairApi> = { members: { first: { kind: 'rpc' } } };
    expect(Object.keys(partial.members)).toEqual(['first']);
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

  it.skipIf(!fs.existsSync(CLI_JS))(
    'TC-STUB-06: the CLI removes PIXEL_AGENTS_RPC* before anything else runs',
    () => {
      const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'pa-cli-env-'));
      const report = path.join(dir, 'report.cjs');
      // Runs at exit, after main() started; --help exits right after argument parsing.
      fs.writeFileSync(
        report,
        "process.on('exit', () => process.stdout.write('\\nRPC_ENV=' + Object.keys(process.env).filter((k) => k.startsWith('PIXEL_AGENTS_RPC')).join(',')));",
      );
      try {
        const child = spawnSync(process.execPath, ['-r', report, CLI_JS, '--help'], {
          env: { ...process.env, PIXEL_AGENTS_RPC: 'endpoint', PIXEL_AGENTS_RPC_SECRET: 'secret' },
          encoding: 'utf-8',
        });
        expect(child.stdout).toMatch(/\nRPC_ENV=$/);
      } finally {
        fs.rmSync(dir, { recursive: true, force: true });
      }
    },
  );

  it('takeRustRpcEnv returns null without an endpoint and secret', () => {
    expect(takeRustRpcEnv({})).toBeNull();
  });

  it('parses PIXEL_AGENTS_RUST_SERVICES as a trimmed, deduplicated set', () => {
    expect([...parseRustServices(' herdr, Ledger,,herdr ')]).toEqual(['herdr', 'ledger']);
    expect(parseRustServices(undefined).size).toBe(0);
  });
});
