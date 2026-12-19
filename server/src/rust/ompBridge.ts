/**
 * Slice 2, ompBridge host (task 3.2, token `ompBridge`, design §12b.4.2): the stub of
 * `OmpBridgeHandle` served by `pa-services/src/omp_bridge` (the pipe itself is
 * `pa-os/src/omp_bridge`, byte-compatible with `company/ompBridge.ts`).
 * Seam: `OmpRunnerOptions.createBridge` (`ompRunner.ts`).
 *
 * The stub mints the nonce, the endpoint and the child environment exactly as Node's bridge does
 * and returns at once; `ompBridge.open` binds the endpoint in Rust and its reply resolves
 * `bound`. Rust tells the stub `ompBridge.ready`, `ompBridge.event` (the event as the JSON text
 * the extension wrote) and `ompBridge.closed`, numbered per bridge: a repeated number is dropped
 * and a missing one is reported as the channel lost. Rust queues each of them on the connection
 * that is up; one queued just before that connection broke is gone with it, and nothing after it
 * may reveal the gap. So at every resync the stub asks `ompBridge.status` (`{pending, n, closed}`):
 * `n` above the last number taken is a delivery lost with the pipe (reported as the channel
 * lost, which disposes the bridge), and `closed` ends the bridge here (`ready` rejects as Node's
 * does when its bridge closes before the handshake). The extension's requests reach `rpcHandler`
 * as the reverse call `ompBridge.rpc`, answered with the decision or the refusal Node's bridge
 * would write. `pendingRpcs` mirrors `ompBridge.pending` and the status. Prompts, abort,
 * questions and the two reads are calls; a lost pipe rejects them as the bridge being closed.
 * `dispose` never rejects: a dispose the pipe lost is sent again after the reconnect.
 */
import { randomBytes, randomUUID } from 'node:crypto';

import { CompanyError } from '../company/companyError.js';
import {
  OMP_BRIDGE_ABORT_TIMEOUT_MS,
  OMP_BRIDGE_CATALOG_TIMEOUT_MS,
  OMP_BRIDGE_DEFAULT_RPC_TIMEOUT_MS,
  OMP_BRIDGE_ENV,
  OMP_BRIDGE_INFO_TIMEOUT_MS,
  OMP_BRIDGE_PROMPT_ACK_TIMEOUT_MS,
  type OmpBridgeAnswerQuestion,
  type OmpBridgeCancelQuestion,
  type OmpBridgeEvent,
  type OmpBridgeEventHandler,
  type OmpBridgeHandle,
  type OmpBridgeModelCatalog,
  type OmpBridgeOptions,
  OmpBridgeRpcError,
  type OmpBridgeRpcHandler,
  type OmpBridgeRpcRequest,
  type OmpBridgeSendPrompt,
  type OmpBridgeSessionDescription,
  resolveOmpBridgeEndpoint,
} from '../company/ompBridge.js';
import { type RustRpcClient, RustRpcError } from './rpcClient.js';

/** RPC prefix and `PIXEL_AGENTS_RUST_SERVICES` token. */
export const OMP_BRIDGE_SERVICE = 'ompBridge';

/** Slack over the bridge's own deadlines, for the pipe round trip. */
const DEADLINE_MARGIN_MS = 10_000;
/** A question frame is one pipe write; Node waits for it with no deadline of its own. */
const WRITE_DEADLINE_MS = 30_000;
/** How long an open or a dispose that lost the pipe waits for the reconnect (backoff tops at 5 s). */
const RECONNECT_WAIT_MS = 10_000;
const DISCONNECTED = 'omp_bridge_disconnected';
const DISCONNECTED_TEXT = 'the bridge is closed';
const DISPOSED_TEXT = 'the bridge was disposed before the handshake completed';

/** A lost pipe or no peer: the call may be sent again once the pipe is back. */
function isTransportError(error: unknown): boolean {
  return (
    error instanceof RustRpcError &&
    (error.code === 'disconnected' || error.code === 'not_connected')
  );
}

function disconnected(): CompanyError {
  return new CompanyError(DISCONNECTED, DISCONNECTED_TEXT);
}

function deferred<T>(): {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (error: Error) => void;
} {
  let resolve!: (value: T) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

/** What Rust knows of one bridge, re-read at every resync. */
interface BridgeStatus {
  pending?: unknown;
  n?: unknown;
  closed?: unknown;
}

/** What Node's handler answered, as `pa-services` writes it to the extension. */
type RpcReply = { ok: true; result: string } | { ok: false; code?: string; message?: string };

class OmpBridgeStub implements OmpBridgeHandle {
  readonly id = randomUUID();
  readonly endpoint: string;
  readonly nonce: string;
  readonly sessionId: string;
  readonly runEpoch: number;
  readonly role: string;
  readonly childEnv: Readonly<Record<string, string>>;
  readonly ready: Promise<void>;
  readonly bound: Promise<void>;

  private readonly readyGate = deferred<void>();
  private readonly boundGate = deferred<void>();
  private readonly handlers = new Set<OmpBridgeEventHandler>();
  private readonly rpcHandler: OmpBridgeRpcHandler;
  private readonly openParams: Record<string, unknown>;
  /** Resolved at the next resync; an open or a dispose that lost the pipe waits on them. */
  private readonly resyncWaiters = new Set<() => void>();
  private pending = 0;
  /** The last delivery number taken. */
  private delivered = 0;
  private readySettled = false;
  private disposed = false;
  private disposing: Promise<void> | undefined;
  /** A dispose Rust has not answered: sent again at every resync until it is. */
  private disposePending = false;

  constructor(
    private readonly client: RustRpcClient,
    private readonly stubs: Map<string, OmpBridgeStub>,
    options: OmpBridgeOptions,
  ) {
    this.sessionId = options.sessionId;
    this.runEpoch = options.runEpoch;
    this.role = options.role;
    this.rpcHandler = options.rpcHandler;
    const rpcTimeoutMs = options.rpcTimeoutMs ?? OMP_BRIDGE_DEFAULT_RPC_TIMEOUT_MS;
    this.nonce = options.nonce ?? randomBytes(32).toString('hex');
    this.endpoint = resolveOmpBridgeEndpoint(options, this.nonce);
    this.childEnv = Object.freeze({
      [OMP_BRIDGE_ENV.socket]: this.endpoint,
      [OMP_BRIDGE_ENV.token]: this.nonce,
      [OMP_BRIDGE_ENV.session]: this.sessionId,
      [OMP_BRIDGE_ENV.epoch]: String(this.runEpoch),
      [OMP_BRIDGE_ENV.role]: this.role,
      [OMP_BRIDGE_ENV.rpcTimeoutMs]: String(rpcTimeoutMs),
    });
    this.ready = this.readyGate.promise;
    // Disposed before anyone awaits: not an unhandled rejection; awaiting callers still see it.
    void this.ready.catch(() => undefined);
    this.bound = this.boundGate.promise;
    void this.bound.catch(() => undefined);
    this.openParams = {
      id: this.id,
      endpoint: this.endpoint,
      nonce: this.nonce,
      sessionId: this.sessionId,
      runEpoch: this.runEpoch,
      role: this.role,
      rpcTimeoutMs,
      ...(options.handshakeTimeoutMs === undefined
        ? {}
        : { handshakeTimeoutMs: options.handshakeTimeoutMs }),
    };
    stubs.set(this.id, this);
    void this.open();
  }

  get pendingRpcs(): number {
    return this.pending;
  }

  sendPrompt(input: OmpBridgeSendPrompt): Promise<void> {
    const deadline = OMP_BRIDGE_PROMPT_ACK_TIMEOUT_MS + DEADLINE_MARGIN_MS;
    return this.command('sendPrompt', { input: JSON.stringify(input) }, deadline);
  }

  abort(): Promise<void> {
    return this.command('abort', {}, OMP_BRIDGE_ABORT_TIMEOUT_MS + DEADLINE_MARGIN_MS);
  }

  answerQuestion(input: OmpBridgeAnswerQuestion): Promise<void> {
    return this.command('answerQuestion', { input: JSON.stringify(input) }, WRITE_DEADLINE_MS);
  }

  cancelQuestion(input: OmpBridgeCancelQuestion): Promise<void> {
    return this.command('cancelQuestion', { input: JSON.stringify(input) }, WRITE_DEADLINE_MS);
  }

  onEvent(handler: OmpBridgeEventHandler): () => void {
    this.handlers.add(handler);
    return () => {
      this.handlers.delete(handler);
    };
  }

  async requestModelCatalog(): Promise<OmpBridgeModelCatalog> {
    const deadline = OMP_BRIDGE_CATALOG_TIMEOUT_MS + DEADLINE_MARGIN_MS;
    const text = await this.command<string>('requestModelCatalog', {}, deadline);
    return JSON.parse(text) as OmpBridgeModelCatalog;
  }

  async requestSessionInfo(): Promise<OmpBridgeSessionDescription> {
    const deadline = OMP_BRIDGE_INFO_TIMEOUT_MS + DEADLINE_MARGIN_MS;
    const text = await this.command<string>('requestSessionInfo', {}, deadline);
    return JSON.parse(text) as OmpBridgeSessionDescription;
  }

  /** Never rejects, as Node's never does; idempotent. */
  dispose(): Promise<void> {
    this.disposing ??= this.settleDispose();
    return this.disposing;
  }

  // ── Deliveries from Rust ─────────────────────────────────────

  /** Takes delivery `n`: false for a repeat, and a gap is reported as the channel lost. */
  private take(n: unknown): boolean {
    if (typeof n !== 'number' || n <= this.delivered) return false;
    const gap = n !== this.delivered + 1;
    this.delivered = n;
    if (gap) this.lose();
    return !gap;
  }

  readyFrom(n: unknown): void {
    if (!this.take(n) || this.readySettled) return;
    this.readySettled = true;
    this.readyGate.resolve();
  }

  eventFrom(n: unknown, text: unknown): void {
    if (!this.take(n) || this.disposed || typeof text !== 'string') return;
    this.emit(JSON.parse(text) as OmpBridgeEvent);
  }

  closedFrom(n: unknown): void {
    if (typeof n === 'number' && n > this.delivered) this.lose();
    this.close();
  }

  pendingFrom(count: unknown): void {
    if (!this.disposed && typeof count === 'number') this.pending = count;
  }

  /**
   * Rust's record at a resync. Every delivery queued on this connection before the answer has
   * been taken by now, so a higher number was lost with the previous connection.
   */
  statusFrom(status: BridgeStatus | null | undefined): void {
    if (this.disposed || !status) return;
    if (typeof status.n === 'number' && status.n > this.delivered) {
      this.lose();
      return;
    }
    if (status.closed === true) {
      this.close();
      return;
    }
    this.pendingFrom(status.pending);
  }

  /** Answers one extension request with Node's handler. */
  async serveRpc(requestText: unknown): Promise<RpcReply> {
    if (this.disposed || typeof requestText !== 'string') return { ok: false };
    try {
      const request = JSON.parse(requestText) as OmpBridgeRpcRequest;
      const result: unknown = await this.rpcHandler(request);
      return { ok: true, result: JSON.stringify(result ?? null) ?? 'null' };
    } catch (error) {
      // A typed refusal passes through; anything else is only "the host failed".
      if (error instanceof OmpBridgeRpcError || error instanceof CompanyError) {
        return { ok: false, code: error.code, message: error.message };
      }
      console.error('[OmpBridge] Company RPC threw unexpectedly.', error);
      return { ok: false };
    }
  }

  /** Called after a reconnect or `rpc.resync`: wakes waiters, re-sends a lost dispose. */
  resync(): void {
    const waiters = [...this.resyncWaiters];
    this.resyncWaiters.clear();
    for (const wake of waiters) wake();
    if (this.disposePending && this.disposing === undefined) {
      this.callDispose().then(
        () => this.forget(),
        () => undefined,
      );
      return;
    }
    if (this.disposed) return;
    // A failed read is retried at the next resync (a failed call means the pipe dropped again).
    this.client.call<BridgeStatus>(`${OMP_BRIDGE_SERVICE}.status`, { id: this.id }).then(
      (status) => this.statusFrom(status),
      () => undefined,
    );
  }

  // ── Internals ─────────────────────────────────────────────

  private async open(): Promise<void> {
    for (let attempt = 0; attempt < 2; attempt += 1) {
      if (attempt > 0 && !(await this.nextResync())) break;
      if (this.disposed) {
        this.boundGate.reject(disconnected());
        return;
      }
      try {
        await this.client.call(`${OMP_BRIDGE_SERVICE}.open`, this.openParams);
        this.boundGate.resolve();
        return;
      } catch (error) {
        if (!isTransportError(error)) break;
      }
    }
    // Node's net server reports a failed listen as the bridge being closed.
    this.emit({ k: 'error', code: DISCONNECTED, message: DISCONNECTED_TEXT });
    this.boundGate.reject(disconnected());
    this.close();
  }

  private async command<T = void>(
    method: string,
    params: Record<string, unknown>,
    deadlineMs: number,
  ): Promise<T> {
    if (this.disposed) throw disconnected();
    try {
      return await this.client.call<T>(
        `${OMP_BRIDGE_SERVICE}.${method}`,
        { id: this.id, ...params },
        deadlineMs,
      );
    } catch (error) {
      if (error instanceof RustRpcError) throw disconnected();
      throw error;
    }
  }

  private async settleDispose(): Promise<void> {
    this.close();
    for (let attempt = 0; attempt < 2; attempt += 1) {
      if (attempt > 0 && !(await this.nextResync())) break;
      try {
        await this.callDispose();
        this.forget();
        return;
      } catch (error) {
        if (!isTransportError(error)) {
          this.forget();
          return;
        }
      }
    }
    // Not answered: sent again at each resync until Rust answers.
    this.disposePending = true;
    this.disposing = undefined;
  }

  private callDispose(): Promise<unknown> {
    return this.client.call(`${OMP_BRIDGE_SERVICE}.dispose`, { id: this.id });
  }

  /** The bridge is over here: nothing more is emitted and `ready` can no longer resolve. */
  private close(): void {
    if (this.disposed) return;
    this.disposed = true;
    this.pending = 0;
    this.handlers.clear();
    if (!this.readySettled) {
      this.readySettled = true;
      this.readyGate.reject(new CompanyError('omp_bridge_disposed', DISPOSED_TEXT));
    }
  }

  /** Rust answered the dispose: nothing of this bridge is left to send. */
  private forget(): void {
    this.disposePending = false;
    this.stubs.delete(this.id);
  }

  /** Deliveries went missing: the owner learns the channel is gone, as a dropped socket says. */
  private lose(): void {
    this.emit({ k: 'error', code: DISCONNECTED, message: DISCONNECTED_TEXT });
    void this.dispose();
  }

  private emit(event: OmpBridgeEvent): void {
    for (const handler of [...this.handlers]) {
      try {
        handler(event);
      } catch {
        // A subscriber must never be able to take the bridge down.
      }
    }
  }

  /** Resolves true at the next resync (now when the pipe is already up), false after the wait. */
  private nextResync(): Promise<boolean> {
    if (this.client.connected) return Promise.resolve(true);
    return new Promise((resolve) => {
      const wake = () => {
        clearTimeout(timer);
        resolve(true);
      };
      const timer = setTimeout(() => {
        this.resyncWaiters.delete(wake);
        resolve(false);
      }, RECONNECT_WAIT_MS);
      timer.unref();
      this.resyncWaiters.add(wake);
    });
  }
}

interface Delivery {
  id?: unknown;
  n?: unknown;
  event?: unknown;
  count?: unknown;
}

/** The stub factory: one per client (`rustSlice` caches it); each call is one bridge. */
export const rustOmpBridge:
  ((client: RustRpcClient) => (options: OmpBridgeOptions) => OmpBridgeHandle) | undefined = (
  client,
) => {
  const stubs = new Map<string, OmpBridgeStub>();
  const of = (params: unknown) => {
    const { id } = (params ?? {}) as Delivery;
    return typeof id === 'string' ? stubs.get(id) : undefined;
  };
  client.onNotification(`${OMP_BRIDGE_SERVICE}.ready`, (params) =>
    of(params)?.readyFrom((params as Delivery).n),
  );
  client.onNotification(`${OMP_BRIDGE_SERVICE}.event`, (params) => {
    const { n, event } = params as Delivery;
    of(params)?.eventFrom(n, event);
  });
  client.onNotification(`${OMP_BRIDGE_SERVICE}.closed`, (params) =>
    of(params)?.closedFrom((params as Delivery).n),
  );
  client.onNotification(`${OMP_BRIDGE_SERVICE}.pending`, (params) =>
    of(params)?.pendingFrom((params as Delivery).count),
  );
  client.handle(`${OMP_BRIDGE_SERVICE}.rpc`, (params) => {
    const stub = of(params);
    const request = (params as { request?: unknown } | null)?.request;
    return stub ? stub.serveRpc(request) : { ok: false };
  });
  client.onResync(() => {
    for (const stub of [...stubs.values()]) stub.resync();
  });
  return (options) => new OmpBridgeStub(client, stubs, options);
};
