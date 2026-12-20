/**
 * The fake fleet hub (fleet/hub.mjs's API, design §12b.5): HTTPS on loopback with a throwaway CA,
 * and the hub's JWT check. A request is served only with a fresh EdDSA token whose issuer is a key
 * the hub knows (`board` reads, `board-command` queues) and whose role fits the route; anything
 * else answers 401, as the real hub does. Commands are kept in memory and settle at once.
 */
import { createPublicKey, verify } from 'node:crypto';
import * as fs from 'node:fs';
import * as https from 'node:https';
import type { AddressInfo } from 'node:net';
import * as path from 'node:path';

import { loopbackTls } from './cert.js';

export interface FakeHubCommand {
  id: string;
  target: string;
  verb: string;
  args: Record<string, unknown>;
  state: string;
  created_at: number;
  finished_at?: number;
  result?: { detail?: string };
}

export interface FakeHubRequest {
  method: string;
  path: string;
  /** The verified token's issuer and role; absent when the hub refused the token. */
  iss?: string;
  role?: string;
  status: number;
}

export interface FakeHub {
  /** `https://127.0.0.1:<port>` */
  readonly url: string;
  /** The authority to trust, as PEM text and as a file (NODE_EXTRA_CA_CERTS). */
  readonly caPem: string;
  readonly caFile: string;
  /** What `GET /v1/fleet` answers (`now` defaults to the time of the request). */
  setFleet(body: unknown): void;
  /** A status other than 200 makes `GET /v1/fleet` fail with it. */
  setFleetStatus(status: number): void;
  /** The public key a token issuer is checked with; `null` forgets the issuer (401). */
  setKey(issuer: string, publicKeyPem: string | null): void;
  /** How queued commands end: their state and detail, or a refusal of the queue call itself. */
  setCommandOutcome(outcome: {
    state?: string;
    detail?: string;
    refuse?: { status: number; error: string };
  }): void;
  commands(): FakeHubCommand[];
  requests(): FakeHubRequest[];
  close(): Promise<void>;
}

const b64url = (text: string): Buffer => Buffer.from(text, 'base64url');

function claims(
  header: string | undefined,
  keys: Map<string, string>,
): { iss: string; role: string } | null {
  const token = /^Bearer (.+)$/.exec(header ?? '')?.[1];
  const [head, body, signature] = token?.split('.') ?? [];
  if (head === undefined || body === undefined || signature === undefined) return null;
  try {
    const alg = JSON.parse(b64url(head).toString()) as { alg?: unknown; typ?: unknown };
    const payload = JSON.parse(b64url(body).toString()) as Record<string, unknown>;
    if (alg.alg !== 'EdDSA' || alg.typ !== 'JWT' || payload.aud !== 'fleet-hub') return null;
    const now = Math.floor(Date.now() / 1000);
    if (typeof payload.exp !== 'number' || payload.exp < now || typeof payload.iat !== 'number')
      return null;
    if (payload.exp - payload.iat > 300 || typeof payload.jti !== 'string') return null;
    const iss = typeof payload.iss === 'string' ? payload.iss : '';
    const key = keys.get(iss);
    if (key === undefined || typeof payload.role !== 'string') return null;
    const ok = verify(
      null,
      Buffer.from(`${head}.${body}`),
      createPublicKey(key),
      b64url(signature),
    );
    return ok ? { iss, role: payload.role } : null;
  } catch {
    return null;
  }
}

/** Starts the hub; `dir` receives the CA file. */
export async function startFakeHub(dir: string): Promise<FakeHub> {
  const tls = loopbackTls();
  fs.mkdirSync(dir, { recursive: true });
  const caFile = path.join(dir, 'fake-hub-ca.pem');
  fs.writeFileSync(caFile, tls.caPem);
  const keys = new Map<string, string>();
  const log: FakeHubRequest[] = [];
  const commands: FakeHubCommand[] = [];
  let fleet: unknown = { now: 0, machines: [] };
  let fleetStatus = 200;
  let outcome: { state?: string; detail?: string; refuse?: { status: number; error: string } } = {};

  const server = https.createServer({ cert: tls.certPem, key: tls.keyPem }, (request, response) => {
    const chunks: Buffer[] = [];
    request.on('data', (chunk: Buffer) => chunks.push(chunk));
    request.on('end', () => {
      const route = `${request.method ?? ''} ${(request.url ?? '').split('?')[0]}`;
      const reply = (status: number, body: unknown, who?: { iss: string; role: string }) => {
        log.push({ method: request.method ?? '', path: request.url ?? '', ...(who ?? {}), status });
        response.writeHead(status, { 'content-type': 'application/json' });
        response.end(JSON.stringify(body));
      };
      const who = claims(request.headers.authorization, keys);
      const wanted = route === 'POST /v1/commands' ? 'command' : 'read';
      if (who === null || who.role !== wanted) return reply(401, { error: 'unauthorized' });
      if (route === 'GET /v1/fleet') {
        if (fleetStatus !== 200) return reply(fleetStatus, { error: 'asleep' }, who);
        const body = fleet as { now?: number };
        return reply(200, { ...body, now: body.now || Date.now() }, who);
      }
      if (route === 'GET /v1/commands') return reply(200, { commands }, who);
      if (route === 'POST /v1/commands') {
        if (outcome.refuse)
          return reply(outcome.refuse.status, { error: outcome.refuse.error }, who);
        const input = JSON.parse(Buffer.concat(chunks).toString() || '{}') as Record<
          string,
          unknown
        >;
        const now = Date.now();
        const command: FakeHubCommand = {
          id: `cmd-${commands.length + 1}`,
          target: String(input.target),
          verb: String(input.verb),
          args: (input.args ?? {}) as Record<string, unknown>,
          state: outcome.state ?? 'success',
          created_at: now,
          finished_at: now,
          result: { detail: outcome.detail ?? `${String(input.verb)} xong` },
        };
        commands.push(command);
        return reply(200, { id: command.id }, who);
      }
      return reply(404, { error: 'not found' }, who);
    });
  });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  const port = (server.address() as AddressInfo).port;
  return {
    url: `https://127.0.0.1:${port}`,
    caPem: tls.caPem,
    caFile,
    setFleet: (body) => void (fleet = body),
    setFleetStatus: (status) => void (fleetStatus = status),
    setKey: (issuer, pem) => void (pem === null ? keys.delete(issuer) : keys.set(issuer, pem)),
    setCommandOutcome: (next) => void (outcome = next),
    commands: () => commands.map((command) => ({ ...command })),
    requests: () => [...log],
    close: () =>
      new Promise<void>((resolve) => {
        server.closeAllConnections();
        server.close(() => resolve());
      }),
  };
}
