/**
 * Drives a running board over /ws and HTTP. Replies are matched per requestId
 * (or, for commands without one, by an explicitly awaited reply type), so the
 * periodic broadcasts a board sends on its own never enter a comparison
 * unless a test waits for one.
 */
import WebSocket from 'ws';

import type { Board } from './launch.js';
import { type Diff, diff, normalize, type NormalizeContext } from './normalize.js';

export type Message = Record<string, unknown>;

export interface CloseInfo {
  code: number;
  reason: string;
}

export interface ConnectOptions {
  /** The ?token= query: the board's token by default, null for none. */
  token?: string | null;
  origin?: string;
  host?: string;
  /** Default /ws. */
  path?: string;
}

/** One exchange of a golden file: what was sent, and the replies it got. */
export interface GoldenLine {
  send: Message;
  /** Reply types without a requestId that this command is answered with. */
  await?: string[];
  replies: unknown[];
}

const WAIT_MS = 5_000;
/** After the expected replies arrived: how long extra correlated replies may still come. */
const SETTLE_MS = 200;
const POLL_MS = 20;

export class WsConn {
  readonly messages: Message[] = [];
  readonly closed: Promise<CloseInfo>;
  private closeInfo: CloseInfo | null = null;

  constructor(private readonly socket: WebSocket) {
    socket.on('message', (data) => {
      try {
        this.messages.push(JSON.parse(String(data)) as Message);
      } catch {
        // Not a JSON frame: not part of the /ws protocol, ignored.
      }
    });
    this.closed = new Promise((resolve) =>
      socket.on('close', (code, reason) => {
        this.closeInfo = { code, reason: reason.toString() };
        resolve(this.closeInfo);
      }),
    );
  }

  isOpen(): boolean {
    return this.closeInfo === null && this.socket.readyState === WebSocket.OPEN;
  }

  send(message: Message): void {
    this.socket.send(JSON.stringify(message));
  }

  /** The first message of this type at or after index `from`. */
  async waitFor(type: string, from = 0, timeoutMs = WAIT_MS): Promise<Message> {
    const deadline = Date.now() + timeoutMs;
    for (;;) {
      const found = this.messages.slice(from).find((m) => m.type === type);
      if (found) return found;
      if (Date.now() > deadline) throw new Error(`no ${type} within ${timeoutMs} ms`);
      await sleep(POLL_MS);
    }
  }

  close(): void {
    this.socket.close();
  }
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function wsUrl(board: Board, options: ConnectOptions): string {
  const token = options.token === undefined ? board.token : options.token;
  const query = token === null ? '' : `?token=${encodeURIComponent(token)}`;
  return `ws://127.0.0.1:${board.port}${options.path ?? '/ws'}${query}`;
}

/** Opens a socket; resolves once the handshake completed (the board may still close it at once). */
export function connect(board: Board, options: ConnectOptions = {}): Promise<WsConn> {
  const headers: Record<string, string> = {};
  if (options.origin !== undefined) headers.Origin = options.origin;
  if (options.host !== undefined) headers.Host = options.host;
  const socket = new WebSocket(wsUrl(board, options), { headers });
  const conn = new WsConn(socket);
  return new Promise((resolve, reject) => {
    socket.once('open', () => resolve(conn));
    socket.once('error', reject);
  });
}

/** Connects and returns how the board closed the socket; rejects if it stays open. */
export async function closeOf(board: Board, options: ConnectOptions = {}): Promise<CloseInfo> {
  const conn = await connect(board, options);
  const timeout = sleep(WAIT_MS).then(() => {
    conn.close();
    throw new Error('the board kept the socket open');
  });
  return Promise.race([conn.closed, timeout]);
}

/** Replies to one exchange: those carrying its requestId plus the first of each awaited type. */
function repliesSince(
  conn: WsConn,
  from: number,
  line: Pick<GoldenLine, 'send' | 'await'>,
): Message[] {
  const requestId = line.send.requestId;
  const awaited = new Set(line.await ?? []);
  return conn.messages.slice(from).filter((m) => {
    if (requestId !== undefined && m.requestId === requestId) return true;
    if (typeof m.type !== 'string' || !awaited.has(m.type)) return false;
    awaited.delete(m.type);
    return true;
  });
}

/**
 * Sends one exchange and collects its replies: waits until every awaited type
 * and `expected` correlated replies (at least one when the command has a
 * requestId) arrived, then a short settle so extra replies show up as diffs.
 */
export async function collectReplies(
  conn: WsConn,
  line: Pick<GoldenLine, 'send' | 'await'>,
  expected?: number,
): Promise<Message[]> {
  const from = conn.messages.length;
  conn.send(line.send);
  const awaitedCount = line.await?.length ?? 0;
  const minimum = Math.max(
    expected ?? 0,
    awaitedCount + (line.send.requestId === undefined ? 0 : 1),
  );
  const deadline = Date.now() + WAIT_MS;
  while (repliesSince(conn, from, line).length < minimum && Date.now() < deadline)
    await sleep(POLL_MS);
  await sleep(SETTLE_MS);
  return repliesSince(conn, from, line);
}

function contextFor(ctx: NormalizeContext, send: Message): NormalizeContext {
  return typeof send.requestId === 'string' ? { ...ctx, keep: [send.requestId] } : ctx;
}

/** Replays a golden file on a connection; every normalized difference is returned. */
export async function expectReplies(
  conn: WsConn,
  golden: GoldenLine[],
  ctx: NormalizeContext = {},
): Promise<Diff[]> {
  const diffs: Diff[] = [];
  for (const [index, line] of golden.entries()) {
    const actual = normalize(
      await collectReplies(conn, line, line.replies.length),
      contextFor(ctx, line.send),
    );
    diffs.push(...diff(line.replies, actual, `$[${index}]`));
  }
  return diffs;
}

export interface HttpResponse {
  status: number;
  contentType: string;
  headers: Record<string, string>;
  text: string;
  /** The raw body. */
  bytes: Uint8Array;
  /** Parsed body when it is JSON, else undefined. */
  json: unknown;
}

export interface HttpOptions {
  authorization?: string;
  json?: unknown;
  /** A raw body; give its content-type in headers. */
  body?: Uint8Array;
  headers?: Record<string, string>;
}

export async function httpRequest(
  board: Board,
  method: string,
  route: string,
  options: HttpOptions = {},
): Promise<HttpResponse> {
  const headers: Record<string, string> = { ...options.headers };
  if (options.authorization !== undefined) headers.authorization = options.authorization;
  if (options.json !== undefined) headers['content-type'] = 'application/json';
  const response = await fetch(board.url + route, {
    method,
    headers,
    ...(options.json === undefined ? {} : { body: JSON.stringify(options.json) }),
    ...(options.body === undefined ? {} : { body: options.body }),
  });
  const bytes = new Uint8Array(await response.arrayBuffer());
  const text = new TextDecoder().decode(bytes);
  const contentType = response.headers.get('content-type') ?? '';
  let json: unknown;
  if (contentType.includes('application/json')) json = JSON.parse(text) as unknown;
  return {
    status: response.status,
    contentType,
    headers: Object.fromEntries(response.headers),
    text,
    bytes,
    json,
  };
}
