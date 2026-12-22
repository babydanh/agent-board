/**
 * Runs the `pa-services` serve example for the conformance suites: builds it once, starts it
 * with only the listed services and connects a Node RPC client to it.
 */
import { type ChildProcess, execFile, spawn, spawnSync } from 'node:child_process';
import { randomBytes, randomUUID } from 'node:crypto';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';

import { RustRpcClient, RustRpcError } from '../../src/rust/rpcClient.js';

const RUST_DIR = fileURLToPath(new URL('../../../rust', import.meta.url));
export const BUILD_TIMEOUT_MS = 600_000;
const READY_TIMEOUT_MS = 15_000;
const RECONNECT_ATTEMPTS = 50;
const RECONNECT_EVERY_MS = 100;
/** PA_SERVICES_SERVE_BIN may name a prebuilt `pa-services` serve example. */
export const hasRust =
  Boolean(process.env.PA_SERVICES_SERVE_BIN) || spawnSync('cargo', ['--version']).status === 0;

/** A running serve example and the client connected to it. */
export interface RustServe {
  child: ChildProcess;
  client: RustRpcClient;
  /** For a second connection after the first closed (connection-scoped members). Never log the secret. */
  endpoint: string;
  secret: string;
}

/** Builds the pa-services serve example once and returns the executable path. */
function buildServe(): Promise<string> {
  const prebuilt = process.env.PA_SERVICES_SERVE_BIN;
  if (prebuilt) return Promise.resolve(prebuilt);
  return new Promise((resolve, reject) => {
    execFile(
      'cargo',
      ['build', '-p', 'pa-services', '--example', 'serve', '--message-format=json'],
      { cwd: RUST_DIR, maxBuffer: 64 * 1024 * 1024 },
      (error, stdout, stderr) => {
        if (error) return reject(new Error(`cargo build failed: ${stderr}`));
        const artifact = stdout
          .split('\n')
          .filter(Boolean)
          .map(
            (line) =>
              JSON.parse(line) as {
                reason?: string;
                target?: { name?: string };
                executable?: string;
              },
          )
          .find(
            (m) => m.reason === 'compiler-artifact' && m.target?.name === 'serve' && m.executable,
          );
        if (!artifact?.executable)
          return reject(new Error('cargo build did not report the serve executable'));
        resolve(artifact.executable);
      },
    );
  });
}

function freshEndpoint(): string {
  if (process.platform === 'win32') return `\\\\.\\pipe\\pa-conformance-${randomUUID()}`;
  return path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'pa-rpc-')), 'rpc.sock');
}

/**
 * Starts the serve example with `env` (plus its RPC settings), serving `services` only, with no
 * client yet: it serves one connection at a time, so a test whose board connects leaves it free.
 */
export async function spawnServe(
  env: NodeJS.ProcessEnv,
  services: string,
): Promise<Omit<RustServe, 'client'>> {
  const endpoint = freshEndpoint();
  const secret = randomBytes(32).toString('hex');
  const child = spawn(await buildServe(), [], {
    env: {
      ...env,
      PIXEL_AGENTS_RPC: endpoint,
      PIXEL_AGENTS_RPC_SECRET: secret,
      PIXEL_AGENTS_RUST_SERVICES: services,
    },
    stdio: ['pipe', 'pipe', 'inherit'],
  });
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('serve did not get ready')), READY_TIMEOUT_MS);
    let out = '';
    child.stdout?.on('data', (chunk: Buffer) => {
      out += chunk.toString();
      if (!out.includes('READY ')) return;
      clearTimeout(timer);
      resolve();
    });
    child.once('exit', (code) => reject(new Error(`serve exited early with ${code}`)));
    // A spawn failure (e.g. ENOENT for a wrong PA_SERVICES_SERVE_BIN) emits 'error', never 'exit'.
    child.once('error', (error) => {
      clearTimeout(timer);
      reject(error);
    });
  });
  return { child, endpoint, secret };
}

/** Starts the serve example and connects a client to it. */
export async function startServe(env: NodeJS.ProcessEnv, services: string): Promise<RustServe> {
  const serve = await spawnServe(env, services);
  const { endpoint, secret } = serve;
  return { ...serve, client: await RustRpcClient.connect({ endpoint, secret }) };
}

/**
 * A new client on `rust`'s endpoint after the previous one was closed. The server serves one
 * connection at a time and may not have seen the last one close yet (a Unix socket tells it later
 * than a Windows pipe does), so a `busy` refusal is tried again.
 */
export async function connectAgain(
  rust: Pick<RustServe, 'endpoint' | 'secret'>,
  generation?: number,
): Promise<RustRpcClient> {
  for (let attempt = 1; ; attempt += 1) {
    try {
      return await RustRpcClient.connect({
        endpoint: rust.endpoint,
        secret: rust.secret,
        ...(generation === undefined ? {} : { generation }),
      });
    } catch (error) {
      if (
        !(error instanceof RustRpcError) ||
        error.code !== 'busy' ||
        attempt >= RECONNECT_ATTEMPTS
      )
        throw error;
      await new Promise((resolve) => setTimeout(resolve, RECONNECT_EVERY_MS));
    }
  }
}

export async function stopServe(
  rust: (Omit<RustServe, 'client'> & Partial<Pick<RustServe, 'client'>>) | undefined,
): Promise<void> {
  if (!rust) return;
  rust.client?.close();
  if (rust.child.exitCode !== null) return;
  const exited = new Promise((resolve) => rust.child.once('exit', resolve));
  rust.child.kill();
  await exited;
}
