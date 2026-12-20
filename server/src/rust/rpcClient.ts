/**
 * Node end of the host RPC (design §5.6): JSON-RPC 2.0 over NDJSON on the
 * named pipe / unix socket the Rust host opened. One connection carries calls
 * to Rust, notifications from Rust and reverse calls from Rust, and lines are
 * handled strictly in arrival order, so a notification sent before a reply is
 * applied before that reply's promise settles.
 */
import { createHmac, randomBytes, timingSafeEqual } from 'node:crypto';
import * as net from 'node:net';

import { CompanyError } from '../company/companyError.js';

const HELLO_METHOD = 'rpc.hello';
const RESYNC_METHOD = 'rpc.resync';
const PROTOCOL_VERSION = 1;
const HELLO_ID = 0;
const DEFAULT_CALL_TIMEOUT_MS = 10_000;
const HELLO_TIMEOUT_MS = 5_000;
/** Bytes of the hello nonce the server must sign with the secret. */
const HELLO_NONCE_BYTES = 32;
const RECONNECT_INITIAL_MS = 100;
const RECONNECT_MAX_MS = 5_000;
/** Longest line accepted from Rust (mirrors the Rust side's frame limit). */
const MAX_FRAME_CHARS = 16 * 1024 * 1024;
/**
 * Longest line sent to Rust, in UTF-8 bytes (pa-rpc `max_frame_bytes`): Rust closes the pipe on a
 * longer one, so such a frame is refused here, before it is written, for every call and answer.
 */
const MAX_FRAME_BYTES = 16 * 1024 * 1024;
/** Code of a rehydrated CompanyError whose Rust side sent none. */
const COMPANY_ERROR_FALLBACK_CODE = 'rust_error';
/** Rust class that tells "no peer at all" apart from "the peer went away" under `closed`. */
const NOT_CONNECTED_CLASS = 'RpcNotConnected';

/** JSON-RPC error codes shared with `rust/crates/pa-rpc/src/error.rs`. */
const WIRE_CODES = {
  parse: -32700,
  invalidRequest: -32600,
  methodNotFound: -32601,
  invalidParams: -32602,
  service: -32000,
  timeout: -32001,
  unauthorized: -32002,
  busy: -32003,
  closed: -32004,
} as const;

export type RustRpcErrorCode =
  | 'timeout'
  | 'disconnected'
  | 'not_connected'
  | 'unauthorized'
  | 'method_not_found'
  | 'invalid_params'
  | 'busy'
  | 'protocol'
  | 'service'
  /** Not sent: Rust would refuse the frame (past its limit in UTF-8 bytes) and close the pipe. */
  | 'frame_too_large';

/** A transport or protocol failure, or a service error with no registered TS class. */
export class RustRpcError extends Error {
  constructor(
    readonly code: RustRpcErrorCode,
    message: string,
    /** Rust-side error class (service errors only). */
    readonly errorClass?: string,
    /** Rust-side machine-readable code (service errors only). */
    readonly detail?: string,
  ) {
    super(message);
    this.name = 'RustRpcError';
  }
}

/** Rebuilds a TS error class from a Rust service error. */
export type RustErrorFactory = (message: string, code: string | undefined) => Error;

export interface RustRpcClientOptions {
  endpoint: string;
  /** Never log it. */
  secret: string;
  /** Default deadline per call. */
  callTimeoutMs?: number;
  /** Reconnect with backoff after the connection drops (default true). */
  reconnect?: boolean;
  /** This Node child's generation (`PIXEL_AGENTS_RPC_GENERATION`), sent in the hello. */
  generation?: number;
}

interface Pending {
  resolve(value: unknown): void;
  reject(error: Error): void;
  /** Absent for a call without a deadline. */
  timer?: NodeJS.Timeout;
}

interface WireError {
  code?: unknown;
  message?: unknown;
  data?: { class?: unknown; code?: unknown };
}

interface Frame {
  id?: unknown;
  method?: unknown;
  params?: unknown;
  result?: unknown;
  error?: WireError;
}

type Listener = (params: unknown) => void;
type ReverseHandler = (params: unknown) => unknown;

export class RustRpcClient {
  private socket: net.Socket | null = null;
  private nextId = HELLO_ID + 1;
  private closed = false;
  private reconnectDelay = RECONNECT_INITIAL_MS;
  private reconnectTimer: NodeJS.Timeout | undefined;
  private readonly pending = new Map<number, Pending>();
  private readonly listeners = new Map<string, Set<Listener>>();
  private readonly resyncListeners = new Set<() => void>();
  private readonly handlers = new Map<string, ReverseHandler>();
  private helloCloseWaitMs = 0;
  /** CompanyError is shared by several services (usage, folder picker, PTY host). */
  private readonly errorFactories = new Map<string, RustErrorFactory>([
    [
      'CompanyError',
      (message, code) => new CompanyError(code ?? COMPANY_ERROR_FALLBACK_CODE, message),
    ],
  ]);

  private constructor(private readonly options: RustRpcClientOptions) {}

  /** Connects and authenticates; rejects with a RustRpcError ('unauthorized', 'not_connected', 'timeout'). */
  static async connect(options: RustRpcClientOptions): Promise<RustRpcClient> {
    const client = new RustRpcClient(options);
    await client.open();
    return client;
  }

  /** Whether an authenticated connection is open now (a call made while false rejects `disconnected`). */
  get connected(): boolean {
    return this.socket !== null;
  }

  /** How long Rust waits for a folder's close (`CLOSE_WAIT`, from the hello reply); 0 when not sent. */
  get closeWaitMs(): number {
    return this.helloCloseWaitMs;
  }

  /**
   * Calls `<service>.<method>` in Rust. `deadlineMs` omitted: the client
   * default; null: no deadline, the call only fails when the pipe is lost.
   */
  call<T = unknown>(
    method: string,
    params: unknown = null,
    deadlineMs?: number | null,
  ): Promise<T> {
    const socket = this.socket;
    if (!socket)
      return Promise.reject(new RustRpcError('disconnected', 'rust rpc is not connected'));
    const id = this.nextId++;
    const deadline =
      deadlineMs === undefined
        ? (this.options.callTimeoutMs ?? DEFAULT_CALL_TIMEOUT_MS)
        : deadlineMs;
    return new Promise<T>((resolve, reject) => {
      if (!write(socket, { jsonrpc: '2.0', id, method, params })) {
        reject(tooLarge(method));
        return;
      }
      const timer =
        deadline === null
          ? undefined
          : setTimeout(() => {
              this.pending.delete(id);
              reject(
                new RustRpcError('timeout', `rust rpc ${method} timed out after ${deadline} ms`),
              );
            }, deadline);
      this.pending.set(id, { resolve: resolve as (value: unknown) => void, reject, timer });
    });
  }

  /** Subscribes to a notification; returns the unsubscribe function. */
  onNotification(method: string, listener: Listener): () => void {
    const set = this.listeners.get(method) ?? new Set<Listener>();
    this.listeners.set(method, set);
    set.add(listener);
    return () => set.delete(listener);
  }

  /** Fires after notifications were dropped (rpc.resync) and after each reconnect. */
  onResync(listener: () => void): () => void {
    this.resyncListeners.add(listener);
    return () => this.resyncListeners.delete(listener);
  }

  /** Serves a reverse call `<service>.<method>` from Rust. */
  handle(method: string, handler: ReverseHandler): () => void {
    this.handlers.set(method, handler);
    return () => this.handlers.delete(method);
  }

  /** Registers TS classes that service errors are rebuilt into, keyed by Rust class name. */
  registerErrors(factories: Readonly<Record<string, RustErrorFactory>>): void {
    for (const [name, factory] of Object.entries(factories)) this.errorFactories.set(name, factory);
  }

  close(): void {
    this.closed = true;
    clearTimeout(this.reconnectTimer);
    const socket = this.socket;
    this.socket = null;
    socket?.destroy();
    this.failPending();
  }

  private open(): Promise<void> {
    return new Promise((resolve, reject) => {
      const socket = net.connect(this.options.endpoint);
      socket.setEncoding('utf8');
      let authenticated = false;
      let buffer = '';
      const fail = (error: RustRpcError) => {
        clearTimeout(timer);
        socket.destroy();
        reject(error);
      };
      const timer = setTimeout(
        () => fail(new RustRpcError('timeout', 'rust rpc handshake timed out')),
        HELLO_TIMEOUT_MS,
      );
      const nonce = randomBytes(HELLO_NONCE_BYTES).toString('hex');
      socket.once('connect', () =>
        write(socket, {
          jsonrpc: '2.0',
          id: HELLO_ID,
          method: HELLO_METHOD,
          params: {
            secret: this.options.secret,
            protocol: PROTOCOL_VERSION,
            nonce,
            ...(this.options.generation === undefined
              ? {}
              : { generation: this.options.generation }),
          },
        }),
      );
      socket.on('data', (chunk: string) => {
        const lines = (buffer + chunk).split('\n');
        buffer = lines.pop() ?? '';
        for (const line of lines) {
          if (authenticated) {
            this.handleLine(socket, line);
            continue;
          }
          const refusal = helloRefusal(line, serverProof(this.options.secret, nonce));
          if (refusal) return fail(refusal);
          // close() may have run while this (re)connect was in its handshake.
          if (this.closed) return fail(new RustRpcError('disconnected', 'rust rpc client closed'));
          authenticated = true;
          this.helloCloseWaitMs = helloCloseWait(line);
          clearTimeout(timer);
          this.socket = socket;
          this.reconnectDelay = RECONNECT_INITIAL_MS;
          resolve();
        }
        if (buffer.length > MAX_FRAME_CHARS) socket.destroy();
      });
      socket.on('error', (error) => {
        if (!authenticated) fail(new RustRpcError('not_connected', error.message));
      });
      socket.on('close', () => {
        if (!authenticated)
          return fail(new RustRpcError('disconnected', 'rust rpc closed during the handshake'));
        this.onDisconnected(socket);
      });
    });
  }

  private onDisconnected(socket: net.Socket): void {
    if (this.socket !== socket) return;
    this.socket = null;
    this.failPending();
    if (!this.closed && this.options.reconnect !== false) this.scheduleReconnect();
  }

  private scheduleReconnect(): void {
    this.reconnectTimer = setTimeout(() => {
      this.open().then(
        () => this.emitResync(),
        () => {
          this.reconnectDelay = Math.min(this.reconnectDelay * 2, RECONNECT_MAX_MS);
          if (!this.closed) this.scheduleReconnect();
        },
      );
    }, this.reconnectDelay);
    this.reconnectTimer.unref();
  }

  private failPending(): void {
    for (const [id, pending] of this.pending) {
      clearTimeout(pending.timer);
      this.pending.delete(id);
      pending.reject(new RustRpcError('disconnected', 'rust rpc connection closed'));
    }
  }

  private emitResync(): void {
    for (const listener of [...this.resyncListeners]) listener();
  }

  private handleLine(socket: net.Socket, line: string): void {
    let frame: Frame;
    try {
      frame = JSON.parse(line) as Frame;
    } catch {
      console.error('[Pixel Agents] rust rpc: dropped a malformed frame');
      return;
    }
    if (typeof frame.method !== 'string') return this.settle(frame);
    if (frame.id === undefined || frame.id === null)
      return this.dispatchNotification(frame.method, frame.params);
    this.serveReverse(socket, frame.id, frame.method, frame.params);
  }

  private settle(frame: Frame): void {
    const pending = typeof frame.id === 'number' ? this.pending.get(frame.id) : undefined;
    if (!pending || typeof frame.id !== 'number') return;
    this.pending.delete(frame.id);
    clearTimeout(pending.timer);
    if (frame.error) pending.reject(this.rehydrate(frame.error));
    else pending.resolve(frame.result ?? null);
  }

  private dispatchNotification(method: string, params: unknown): void {
    if (method === RESYNC_METHOD) return this.emitResync();
    for (const listener of [...(this.listeners.get(method) ?? [])]) listener(params);
  }

  private serveReverse(socket: net.Socket, id: unknown, method: string, params: unknown): void {
    const handler = this.handlers.get(method);
    if (!handler) {
      write(socket, {
        jsonrpc: '2.0',
        id,
        error: { code: WIRE_CODES.methodNotFound, message: method },
      });
      return;
    }
    Promise.resolve()
      .then(() => handler(params))
      .then(
        (result) => write(socket, { jsonrpc: '2.0', id, result: result ?? null }),
        (error: unknown) => write(socket, { jsonrpc: '2.0', id, error: toWireError(error) }),
      )
      .then((sent) => {
        // An answer Rust would refuse: it gets a small error in its place.
        if (!sent) write(socket, { jsonrpc: '2.0', id, error: toWireError(tooLarge(method)) });
      });
  }

  private rehydrate(error: WireError): Error {
    const message = typeof error.message === 'string' ? error.message : 'rust rpc error';
    switch (error.code) {
      case WIRE_CODES.timeout:
        return new RustRpcError('timeout', message);
      case WIRE_CODES.closed:
        return new RustRpcError(
          error.data?.class === NOT_CONNECTED_CLASS ? 'not_connected' : 'disconnected',
          message,
        );
      case WIRE_CODES.methodNotFound:
        return new RustRpcError('method_not_found', message);
      case WIRE_CODES.invalidParams:
        return new RustRpcError('invalid_params', message);
      case WIRE_CODES.unauthorized:
        return new RustRpcError('unauthorized', message);
      case WIRE_CODES.busy:
        return new RustRpcError('busy', message);
      case WIRE_CODES.parse:
      case WIRE_CODES.invalidRequest:
        return new RustRpcError('protocol', message);
    }
    const errorClass = typeof error.data?.class === 'string' ? error.data.class : 'RpcError';
    const code = typeof error.data?.code === 'string' ? error.data.code : undefined;
    const factory = this.errorFactories.get(errorClass);
    return factory
      ? factory(message, code)
      : new RustRpcError('service', message, errorClass, code);
  }
}

/** Writes one frame; false (nothing written) when it is past Rust's frame limit in bytes. */
function write(socket: net.Socket, frame: Record<string, unknown>): boolean {
  const line = JSON.stringify(frame);
  if (Buffer.byteLength(line, 'utf8') > MAX_FRAME_BYTES) return false;
  if (!socket.destroyed) socket.write(`${line}\n`);
  return true;
}

function tooLarge(method: string): RustRpcError {
  return new RustRpcError(
    'frame_too_large',
    `rust rpc ${method}: frame past ${MAX_FRAME_BYTES} bytes, not sent`,
  );
}

/** What a server that knows the secret answers to `nonce`: hex HMAC-SHA256. */
function serverProof(secret: string, nonce: string): string {
  return createHmac('sha256', secret).update(nonce).digest('hex');
}

/** Constant-time equality of two strings (only the length can leak). */
function sameSecretText(a: string, b: string): boolean {
  const left = Buffer.from(a);
  const right = Buffer.from(b);
  return left.length === right.length && timingSafeEqual(left, right);
}

/**
 * The refusal carried by the hello reply, or null when it was accepted and
 * the server proved it knows the secret (so nothing from an impostor is trusted).
 */
function helloRefusal(line: string, expectedProof: string): RustRpcError | null {
  try {
    const frame = JSON.parse(line) as Frame;
    if (frame.id === HELLO_ID && !frame.error) {
      const proof = (frame.result as { proof?: unknown } | null)?.proof;
      if (typeof proof === 'string' && sameSecretText(proof, expectedProof)) return null;
      return new RustRpcError('unauthorized', 'rust rpc server did not prove the secret');
    }
    if (frame.error?.code === WIRE_CODES.unauthorized) {
      return new RustRpcError('unauthorized', 'rust rpc refused the secret');
    }
    if (frame.error?.code === WIRE_CODES.busy) {
      return new RustRpcError('busy', 'rust rpc already serves another connection');
    }
  } catch {
    // Falls through to a protocol error.
  }
  return new RustRpcError('protocol', 'unexpected rust rpc hello reply');
}

/** `closeWaitMs` of an accepted hello reply; 0 when absent. */
function helloCloseWait(line: string): number {
  const result = (JSON.parse(line) as Frame).result as { closeWaitMs?: unknown } | null;
  const value = result?.closeWaitMs;
  return typeof value === 'number' && Number.isFinite(value) && value > 0 ? value : 0;
}

/** A thrown TS error as a JSON-RPC service error carrying its class and code. */
function toWireError(error: unknown): WireError {
  const name = error instanceof Error ? error.name : 'Error';
  const message = error instanceof Error ? error.message : String(error);
  const code = (error as { code?: unknown } | null)?.code;
  return {
    code: WIRE_CODES.service,
    message,
    data: { class: name, code: typeof code === 'string' ? code : null },
  };
}
