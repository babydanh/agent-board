/**
 * Slice 5, legacy terminal (task 3.5a, token `terminal`, design §12b.4.5): the Rust stub of
 * `PtySessionManager`. Kind H: `create` mints the handle (`id` = the agent id, `serial` = one per
 * create) and returns its proxy at once; Rust spawns the PTY (`pa_os::pty` + `term_mirror`) and
 * streams `terminal.data {id, serial, data, offset}` (offset = UTF-8 bytes so far) and one
 * `terminal.exit {id, serial, exitCode, error?}`.
 *
 * Snapshot-then-live across the pipe: every `onData` listener holds its chunks until a snapshot
 * requested after it registered comes back; that snapshot's offset becomes the listener's watermark
 * and only chunks past it are delivered, held or live. A gap in the offsets (output lost with a pipe
 * blink) or a reconnect puts every listener back to holding and re-fetches the snapshot, which
 * reaches already-live sockets through `onReplay`. Input typed while the pipe is down waits in a
 * 64 KiB buffer per terminal and goes out in order after the reconnect; `write`, `resize`,
 * `dispose` and `disposeAll` never reject. An exit is final: nothing later revives a proxy.
 */
import {
  TERMINAL_DEFAULT_COLS,
  TERMINAL_DEFAULT_ROWS,
  TERMINAL_KILL_GRACE_MS,
  TERMINAL_SHUTDOWN_SLACK_MS,
  TERMINAL_TERM_NAME,
} from '../constants.js';
import type { CreatePtySessionOptions, PtyExit } from '../terminal/ptySessionManager.js';
import { type RustRpcClient, RustRpcError } from './rpcClient.js';

/** A whole-screen redraw, as the `/terminal` `replay` frame carries it. */
export interface PtyReplay {
  data: string;
  cols: number;
  rows: number;
}

/**
 * A live (or just-exited) terminal. `onData` listeners get the output that follows the
 * `snapshot()` their consumer takes next (Node's in-process session never holds: its snapshot
 * already covers exactly the bytes before the next chunk); `onReplay` (Rust only) is a whole-screen
 * redraw after output was lost.
 */
export interface PtySessionPort {
  readonly agentId: number;
  /** 0 until the process is known (Rust: until the create reply). */
  readonly pid: number;
  readonly exitStatus: PtyExit | null;
  readonly hasExited: boolean;
  cols: number;
  rows: number;
  snapshot(): Promise<string>;
  onData(listener: (chunk: string) => void): () => void;
  onExit(listener: (exit: PtyExit) => void): () => void;
  onReplay?(listener: (snapshot: PtyReplay) => void): () => void;
  write(data: string): void;
  resize(cols: number, rows: number): void;
  dispose(): void;
}

/** The terminals of this server (`PtySessionManager`'s public surface). */
export interface PtySessionManagerPort {
  readonly enabled: boolean;
  readonly size: number;
  isAvailable(): boolean;
  unavailableReason(): string | null;
  moduleId(): string | null;
  create(options: CreatePtySessionOptions): PtySessionPort;
  get(agentId: number): PtySessionPort | undefined;
  has(agentId: number): boolean;
  dispose(agentId: number): void;
  disposeAll(): Promise<void>;
}

/** Input typed during a pipe blink that one terminal keeps (design §12b.4.5; starting value). */
export const TERMINAL_BLINK_BUFFER_BYTES = 64 * 1024;
/** What `moduleId()` reports when Rust serves the terminals. */
const RUST_MODULE_ID = 'pa-services';
/** A spawn that never answered, or failed: the process never ran. */
const SPAWN_FAILED_EXIT: PtyExit = { exitCode: 1 };
const CREATE_DEADLINE_MS = 30_000;
const DISPOSE_ALL_WAIT_MS = TERMINAL_KILL_GRACE_MS + TERMINAL_SHUTDOWN_SLACK_MS;
const DISPOSE_ALL_DEADLINE_MS = DISPOSE_ALL_WAIT_MS + 5_000;

function isValidDimension(value: number): boolean {
  return Number.isInteger(value) && value > 0 && value <= 1000;
}

function warn(message: string): void {
  console.warn(`[Pixel Agents] Terminal: ${message}`);
}

/** The environment `PtySessionManager` spawns with: the server's own, the options', `TERM`. */
function spawnEnv(options: CreatePtySessionOptions): Record<string, string> {
  const env: Record<string, string> = {};
  for (const [key, value] of Object.entries(process.env)) {
    if (value !== undefined) env[key] = value;
  }
  return Object.assign(env, options.env ?? {}, { TERM: TERMINAL_TERM_NAME });
}

interface Chunk {
  data: string;
  offset: number;
}

interface DataListener {
  fn: (chunk: string) => void;
  /** Registration order: a re-fetch releases the listeners registered before it was asked. */
  since: number;
  /** The first `snapshot()` asked after it registered: only that answer releases it. */
  boundTo?: number;
  /** Where the chunks `exited()` gave it while it held begin (none: unset). */
  flushedFrom?: number;
  holding: boolean;
  watermark: number;
  held: Chunk[];
}

/** Where a proxy's `terminal.create` is: unanswered, answered, or lost with the pipe. */
type CreateState = 'pending' | 'answered' | 'lost';

type Pending = { kind: 'write'; data: string } | { kind: 'resize'; cols: number; rows: number };

interface ExitFrame {
  exitCode?: unknown;
  error?: unknown;
  /** The terminal's final output offset (list and snapshot of an ended terminal). */
  offset?: unknown;
}

/** What the proxies share: the client and the registration counter. */
interface Wire {
  client: RustRpcClient;
  nextSeq(): number;
}

class RustPtySession implements PtySessionPort {
  cols: number;
  rows: number;
  #pid = 0;
  #exit: PtyExit | null = null;
  /** Offset of the last chunk received in sequence. */
  #stream = 0;
  #refetching = false;
  readonly #data = new Set<DataListener>();
  readonly #exits = new Set<(exit: PtyExit) => void>();
  readonly #replays = new Set<(snapshot: PtyReplay) => void>();
  /** Input typed while the pipe was down, sent in order on the next resync. */
  #pending: Pending[] = [];
  #pendingBytes = 0;
  #blinking = false;
  #overflowed = false;
  /** A dispose Rust has not confirmed yet; re-sent after a reconnect. */
  #disposeWanted = false;
  /** A resync's list speaks only for proxies whose create had settled when it was asked. */
  createState: CreateState = 'pending';

  constructor(
    readonly agentId: number,
    readonly serial: string,
    cols: number,
    rows: number,
    private readonly wire: Wire,
  ) {
    this.cols = cols;
    this.rows = rows;
  }

  get pid(): number {
    return this.#pid;
  }

  /** Takes the pid Rust reported once the process started. */
  learnPid(pid: number): void {
    if (this.#pid === 0 && Number.isInteger(pid) && pid > 0) this.#pid = pid;
  }

  get exitStatus(): PtyExit | null {
    return this.#exit;
  }

  get hasExited(): boolean {
    return this.#exit !== null;
  }

  get disposeWanted(): boolean {
    return this.#disposeWanted;
  }

  onData(listener: (chunk: string) => void): () => void {
    if (this.#exit) return () => undefined;
    const entry: DataListener = {
      fn: listener,
      since: this.wire.nextSeq(),
      holding: true,
      watermark: 0,
      held: [],
    };
    this.#data.add(entry);
    return () => this.#data.delete(entry);
  }

  onExit(listener: (exit: PtyExit) => void): () => void {
    const exit = this.#exit;
    if (exit) {
      queueMicrotask(() => listener(exit));
      return () => undefined;
    }
    this.#exits.add(listener);
    return () => this.#exits.delete(listener);
  }

  onReplay(listener: (snapshot: PtyReplay) => void): () => void {
    this.#replays.add(listener);
    return () => this.#replays.delete(listener);
  }

  snapshot(): Promise<string> {
    if (this.#exit) return Promise.resolve('');
    const asked = this.wire.nextSeq();
    for (const listener of this.#data) listener.boundTo ??= asked;
    const bound = [...this.#data].filter((listener) => listener.boundTo === asked);
    return this.#fetch().then((answer) => {
      // Ended while it waited: exited() already gave the waiting listeners the chunks they held;
      // a screen that covers any of them would show that output twice.
      if (this.#exit) {
        const doubled = bound.some(
          (listener) =>
            listener.flushedFrom !== undefined && (answer?.offset ?? 0) > listener.flushedFrom,
        );
        return doubled ? '' : (answer?.data ?? '');
      }
      if (answer === null) {
        this.#release((listener) => listener.boundTo === asked, this.#stream);
        return '';
      }
      this.#release((listener) => listener.boundTo === asked, answer.offset);
      return answer.data;
    });
  }

  write(data: string): void {
    if (this.#exit) return;
    if (this.#blinking || !this.wire.client.connected) return this.#buffer({ kind: 'write', data });
    this.#send('terminal.write', { id: this.agentId, serial: this.serial, data });
  }

  resize(cols: number, rows: number): void {
    if (this.#exit) return;
    if (!isValidDimension(cols) || !isValidDimension(rows)) return;
    this.cols = cols;
    this.rows = rows;
    if (this.#blinking || !this.wire.client.connected)
      return this.#buffer({ kind: 'resize', cols, rows });
    this.#send('terminal.resize', { id: this.agentId, serial: this.serial, cols, rows });
  }

  dispose(): void {
    if (this.#exit) return;
    this.#disposeWanted = true;
    this.#pending = [];
    this.#pendingBytes = 0;
    this.sendDispose();
  }

  /** Sends the dispose Rust has not confirmed; a lost pipe keeps it for the next resync. */
  sendDispose(): void {
    if (!this.#disposeWanted || this.#exit) return;
    this.wire.client
      .call('terminal.dispose', { id: this.agentId, serial: this.serial })
      .then(() => (this.#disposeWanted = false))
      .catch(() => undefined);
  }

  /** A chunk of output from Rust. */
  data(chunk: Chunk): void {
    if (this.#exit) return;
    const start = chunk.offset - Buffer.byteLength(chunk.data, 'utf8');
    if (chunk.offset <= this.#stream) return;
    const gap = start > this.#stream;
    this.#stream = chunk.offset;
    if (gap) this.refetch();
    for (const listener of this.#data) {
      if (listener.holding) listener.held.push(chunk);
      else if (chunk.offset > listener.watermark) listener.fn(chunk.data);
    }
  }

  /**
   * Output may have been lost (an offset gap, a reconnect): every listener holds again until the
   * re-fetched snapshot, which goes to the `onReplay` listeners before the chunks past it.
   */
  refetch(): void {
    if (this.#exit || this.#refetching) return;
    this.#refetching = true;
    for (const listener of this.#data) listener.holding = true;
    const asked = this.wire.nextSeq();
    const before = (listener: DataListener) => listener.since < asked;
    void this.#fetch().then((answer) => {
      this.#refetching = false;
      if (answer === null) return this.#release(before, this.#stream);
      if (answer.offset > this.#stream) this.#stream = answer.offset;
      this.#redraw(answer.data);
      this.#release(before, answer.offset);
    });
  }

  /**
   * The resync's list says the terminal ended. Output it sent just before may have been lost
   * with the pipe: then the snapshot of the ended terminal (its kept tail) is fetched first.
   */
  ended(frame: ExitFrame): void {
    if (typeof frame.offset === 'number' && frame.offset > this.#stream) return this.refetch();
    this.exited(exitOf(frame), errorOf(frame));
  }

  /** A create lost with the pipe that Rust does not list: refused there first, then ended. */
  abandon(): void {
    if (this.#exit) return;
    this.wire.client
      .call('terminal.dispose', { id: this.agentId, serial: this.serial })
      .then(() => this.exited(SPAWN_FAILED_EXIT))
      // Lost again: the next resync's list decides.
      .catch(() => undefined);
  }

  /** Ends the proxy once; later frames, snapshots and lists change nothing. */
  exited(exit: PtyExit, error?: string): void {
    if (this.#exit) return;
    if (error) warn(`agent ${this.agentId} ended: ${error}`);
    // A socket still attaching gets what it was holding before the exit.
    for (const listener of this.#data) {
      if (!listener.holding) continue;
      const first = listener.held[0];
      if (first) listener.flushedFrom = first.offset - Buffer.byteLength(first.data, 'utf8');
      for (const chunk of listener.held) listener.fn(chunk.data);
    }
    this.#exit = exit;
    this.#pending = [];
    this.#pendingBytes = 0;
    this.#data.clear();
    for (const listener of [...this.#exits]) listener(exit);
    this.#exits.clear();
    this.#replays.clear();
  }

  /** Sends the input kept during a blink, in order, before any newer input. */
  flush(): void {
    const pending = this.#pending;
    this.#pending = [];
    this.#pendingBytes = 0;
    this.#blinking = false;
    this.#overflowed = false;
    for (const entry of pending) {
      if (entry.kind === 'write')
        this.#send('terminal.write', { id: this.agentId, serial: this.serial, data: entry.data });
      else
        this.#send('terminal.resize', {
          id: this.agentId,
          serial: this.serial,
          cols: entry.cols,
          rows: entry.rows,
        });
    }
  }

  #buffer(entry: Pending): void {
    this.#blinking = true;
    if (this.#overflowed) return;
    if (entry.kind === 'resize') {
      // Only the latest size matters.
      this.#pending = this.#pending.filter((pending) => pending.kind !== 'resize');
      this.#pending.push(entry);
      return;
    }
    const bytes = Buffer.byteLength(entry.data, 'utf8');
    if (this.#pendingBytes + bytes > TERMINAL_BLINK_BUFFER_BYTES) {
      this.#overflowed = true;
      this.#pending = [];
      this.#pendingBytes = 0;
      warn(
        `agent ${this.agentId}: input typed while the board reconnects passed 64 KiB and was dropped`,
      );
      return;
    }
    this.#pending.push(entry);
    this.#pendingBytes += bytes;
  }

  /** A void call: a lost pipe, a deadline or an overflow never reaches the caller. */
  #send(method: string, params: Record<string, unknown>): void {
    this.wire.client.call(method, params, null).catch(() => undefined);
  }

  async #fetch(): Promise<{ data: string; offset: number } | null> {
    try {
      const answer = await this.wire.client.call<{
        data?: unknown;
        offset?: unknown;
        tail?: unknown;
        exited?: ExitFrame;
      } | null>('terminal.snapshot', { id: this.agentId, serial: this.serial });
      if (answer?.exited) {
        this.#catchUp(answer.offset, answer.tail);
        this.exited(exitOf(answer.exited), errorOf(answer.exited));
        return null;
      }
      if (typeof answer?.data !== 'string' || typeof answer.offset !== 'number') return null;
      return { data: answer.data, offset: answer.offset };
    } catch {
      return null;
    }
  }

  /**
   * The output of an ended terminal that never arrived (lost with the pipe): the missing bytes
   * from its kept tail when the tail covers them, else the whole tail as a redraw.
   */
  #catchUp(offset: unknown, tail: unknown): void {
    if (typeof offset !== 'number' || typeof tail !== 'string' || offset <= this.#stream) return;
    const bytes = Buffer.from(tail, 'utf8');
    const missing = offset - this.#stream;
    if (missing <= bytes.length) {
      return this.data({ data: bytes.subarray(bytes.length - missing).toString('utf8'), offset });
    }
    this.#stream = offset;
    this.#redraw(tail);
  }

  #redraw(data: string): void {
    const replay = { data, cols: this.cols, rows: this.rows };
    for (const listener of [...this.#replays]) listener(replay);
  }

  /** Releases the holding listeners `which` picks at the snapshot's `offset`. */
  #release(which: (listener: DataListener) => boolean, offset: number): void {
    for (const listener of this.#data) {
      if (!listener.holding || !which(listener)) continue;
      listener.holding = false;
      listener.watermark = Math.max(listener.watermark, offset);
      const held = listener.held;
      listener.held = [];
      for (const chunk of held) if (chunk.offset > listener.watermark) listener.fn(chunk.data);
    }
  }
}

function exitOf(frame: ExitFrame): PtyExit {
  return { exitCode: typeof frame.exitCode === 'number' ? frame.exitCode : 1 };
}

function errorOf(frame: ExitFrame): string | undefined {
  return typeof frame.error === 'string' ? frame.error : undefined;
}

interface Handle {
  id?: unknown;
  serial?: unknown;
}

/** Built once per client (`rustSlice`): the terminals this Node generation created. */
export const rustTerminal: ((client: RustRpcClient) => PtySessionManagerPort) | undefined = (
  client,
) => {
  let seq = 0;
  let serials = 0;
  const wire: Wire = { client, nextSeq: () => ++seq };
  /** The terminal each agent id names now (`has`/`get`). */
  const sessions = new Map<number, RustPtySession>();
  /** Every proxy not exited yet, by serial (a disposed one still gets its output and exit). */
  const handles = new Map<string, RustPtySession>();

  const handleOf = (params: unknown): RustPtySession | undefined => {
    const serial = (params as Handle | null)?.serial;
    return typeof serial === 'string' ? handles.get(serial) : undefined;
  };
  const track = (session: RustPtySession): void => {
    handles.set(session.serial, session);
    session.onExit(() => {
      handles.delete(session.serial);
      if (sessions.get(session.agentId) === session) sessions.delete(session.agentId);
    });
  };

  client.onNotification('terminal.data', (params) => {
    const { data, offset } = (params ?? {}) as { data?: unknown; offset?: unknown };
    if (typeof data !== 'string' || typeof offset !== 'number') return;
    handleOf(params)?.data({ data, offset });
  });
  client.onNotification('terminal.exit', (params) => {
    const frame = (params ?? {}) as ExitFrame;
    handleOf(params)?.exited(exitOf(frame), errorOf(frame));
  });
  // A terminal Rust opened itself (fleet, task 3.5b): announced before the reply that names it.
  client.onNotification('terminal.opened', (params) => {
    const { id, serial, pid, cols, rows } = (params ?? {}) as Record<string, unknown>;
    if (typeof id !== 'number' || typeof serial !== 'string' || handles.has(serial)) return;
    const session = new RustPtySession(
      id,
      serial,
      typeof cols === 'number' ? cols : TERMINAL_DEFAULT_COLS,
      typeof rows === 'number' ? rows : TERMINAL_DEFAULT_ROWS,
      wire,
    );
    if (typeof pid === 'number') session.learnPid(pid);
    session.createState = 'answered';
    sessions.get(id)?.dispose();
    sessions.set(id, session);
    track(session);
  });
  client.onNotification('terminal.log', (params) => {
    const message = (params as { message?: unknown } | null)?.message;
    if (typeof message === 'string') console.warn(message);
  });

  /** After a reconnect: input typed meanwhile, lost disposes, then what Rust says is alive. */
  client.onResync(() => {
    for (const session of handles.values()) session.flush();
    for (const session of handles.values()) session.sendDispose();
    // A create still unanswered may be queued in Rust behind other calls while the list is
    // answered at once: the list cannot speak for it (nor for later creates).
    const settled = [...handles.values()].filter((session) => session.createState !== 'pending');
    client
      .call<{ live?: Handle[]; exited?: (Handle & ExitFrame)[] }>('terminal.list', {})
      .then((answer) => reconcile(answer, settled))
      .catch((error: unknown) => warn(`resync failed: ${(error as Error).message}`));
  });
  const reconcile = (
    answer: { live?: Handle[]; exited?: (Handle & ExitFrame)[] },
    settled: RustPtySession[],
  ): void => {
    const live = new Map<string, Handle & { pid?: unknown }>();
    for (const entry of answer.live ?? [])
      if (typeof entry.serial === 'string') live.set(entry.serial, entry);
    const ended = new Map<string, ExitFrame>();
    for (const entry of answer.exited ?? [])
      if (typeof entry.serial === 'string') ended.set(entry.serial, entry);
    for (const session of settled) {
      if (session.hasExited) continue;
      const exit = ended.get(session.serial);
      if (exit) {
        session.ended(exit);
        continue;
      }
      const entry = live.get(session.serial);
      if (!entry) {
        // A lost create could still be booked by the old connection: refuse it in Rust first.
        if (session.createState === 'lost') session.abandon();
        else session.exited(SPAWN_FAILED_EXIT);
        continue;
      }
      session.createState = 'answered';
      if (typeof entry.pid === 'number') session.learnPid(entry.pid);
      session.refetch();
    }
  };

  const manager: PtySessionManagerPort = {
    enabled: true,
    get size() {
      return sessions.size;
    },
    isAvailable: () => true,
    unavailableReason: () => null,
    moduleId: () => RUST_MODULE_ID,
    get: (agentId) => sessions.get(agentId),
    has: (agentId) => sessions.has(agentId),
    create(options) {
      // Replacing an existing session would silently orphan its process.
      manager.dispose(options.agentId);
      const cols = options.cols ?? TERMINAL_DEFAULT_COLS;
      const rows = options.rows ?? TERMINAL_DEFAULT_ROWS;
      const serial = `n${++serials}`;
      const session = new RustPtySession(options.agentId, serial, cols, rows, wire);
      sessions.set(options.agentId, session);
      track(session);
      client
        .call<{ pid?: unknown } | null>(
          'terminal.create',
          {
            id: options.agentId,
            serial,
            file: options.command,
            args: options.args,
            cwd: options.cwd,
            env: spawnEnv(options),
            cols,
            rows,
          },
          CREATE_DEADLINE_MS,
        )
        .then((answer) => {
          session.createState = 'answered';
          // No pid: the create was dropped by a dispose that came first; nothing runs.
          if (typeof answer?.pid === 'number') session.learnPid(answer.pid);
          else session.exited(SPAWN_FAILED_EXIT);
        })
        .catch((error: unknown) => {
          // Lost with the pipe: Rust may have spawned it; the resync's list decides.
          if (error instanceof RustRpcError && error.code === 'disconnected') {
            session.createState = 'lost';
            return;
          }
          session.createState = 'answered';
          warn(`agent ${options.agentId} spawn failed: ${(error as Error).message}`);
          session.exited(SPAWN_FAILED_EXIT);
        });
      return session;
    },
    dispose(agentId) {
      const session = sessions.get(agentId);
      if (!session) return;
      sessions.delete(agentId);
      session.dispose();
    },
    async disposeAll() {
      const all = [...handles.values()];
      sessions.clear();
      if (all.length === 0) return;
      const exited = Promise.all(
        all.map((session) => new Promise<void>((resolve) => session.onExit(() => resolve()))),
      );
      await client.call('terminal.disposeAll', {}, DISPOSE_ALL_DEADLINE_MS).catch(() => {
        // Each one is then disposed on its own, which a reconnect re-sends.
        for (const session of all) session.dispose();
      });
      let backstop: NodeJS.Timeout | undefined;
      const timedOut = new Promise<void>((resolve) => {
        backstop = setTimeout(resolve, DISPOSE_ALL_WAIT_MS);
      });
      await Promise.race([exited, timedOut]).finally(() => clearTimeout(backstop));
    },
  };
  return manager;
};
