/**
 * Stand-in for herdr's socket: newline-delimited JSON over a real named pipe
 * (Windows) or unix socket. Every request is recorded so tests can assert on
 * the wire parameters the board sends. Extracted from the FakeHerdr in
 * server/__tests__/herdrLink.test.ts so the contract suite (and later the Rust
 * suite) talk to the same fake; the behaviour is unchanged.
 */
import { randomUUID } from 'node:crypto';
import * as net from 'node:net';
import * as os from 'node:os';
import * as path from 'node:path';

/** herdr sends a pushed event under its wire name, which differs from its subscription name. */
const WIRE_EVENT_NAMES = { 'pane.updated': 'pane_updated' };

/** Fails a fake herdr call with a wire error code. */
export class ReplyError extends Error {
  constructor(code) {
    super(code);
    this.code = code;
  }
}

function encode(line) {
  return `${JSON.stringify(line)}\n`;
}

export class FakeHerdr {
  endpoint =
    process.platform === 'win32'
      ? `\\\\.\\pipe\\omp-herdr-test-${randomUUID()}`
      : // Kept short: macOS's tmpdir is ~48 bytes and a unix socket path holds 103; Node cuts a
        // longer one silently, the Rust client refuses it.
        path.join(os.tmpdir(), `omp-herdr-${randomUUID().slice(0, 8)}.sock`);
  requests = [];
  #replies = new Map();
  #open = new Set();
  /** Live `events.subscribe` streams, keyed by socket, holding the subscribed event types. */
  #subscribers = new Map();
  #waiters = new Set();
  #server = net.createServer((socket) => this.#accept(socket));

  constructor() {
    this.reply('ping', () => ({ type: 'pong', version: '0.9.5', protocol: 22, capabilities: [] }));
    this.reply('agent.list', () => ({ agents: [] }));
    this.reply('workspace.list', () => ({ type: 'workspace_list', workspaces: [] }));
    this.reply('agent.prompt', () => ({ type: 'ok' }));
    this.reply('agent.send_keys', () => ({ type: 'ok' }));
    this.reply('agent.focus', () => ({ type: 'ok' }));
  }

  get subscriberCount() {
    return this.#subscribers.size;
  }

  get openCount() {
    return this.#open.size;
  }

  listen() {
    return new Promise((resolve) => this.#server.listen(this.endpoint, () => resolve()));
  }

  close() {
    return new Promise((resolve) => {
      for (const socket of this.#open) socket.destroy();
      this.#server.close(() => resolve());
    });
  }

  /** Sets the handler of one method; it may return a promise or throw a ReplyError. */
  reply(method, handler) {
    this.#replies.set(method, handler);
  }

  requestsTo(method) {
    return this.requests.filter((request) => request.method === method);
  }

  /** Resolves once `predicate` holds; checked now and after every request or stream change. */
  until(predicate) {
    return new Promise((resolve) => {
      const check = () => {
        if (!predicate()) return;
        this.#waiters.delete(check);
        resolve();
      };
      this.#waiters.add(check);
      check();
    });
  }

  /** Pushes a `{event, data}` line to every stream subscribed to `event`. */
  push(event, data) {
    this.#write(event, { event, data });
  }

  /** Sends the `subscription_started` acknowledgement herdr emits when a stream starts. */
  startSubscription(event) {
    this.#write(event, { id: 'subscribe', result: { type: 'subscription_started' } });
  }

  /** Simulates herdr dropping every live subscription stream. */
  dropSubscribers() {
    for (const socket of this.#subscribers.keys()) socket.destroy();
  }

  #accept(socket) {
    this.#open.add(socket);
    let buffered = '';
    socket.on('error', () => undefined);
    socket.on('close', () => {
      this.#open.delete(socket);
      this.#subscribers.delete(socket);
      this.#notify();
    });
    socket.on('data', (chunk) => {
      buffered += chunk.toString('utf8');
      for (let newline = buffered.indexOf('\n'); newline !== -1; newline = buffered.indexOf('\n')) {
        const line = buffered.slice(0, newline);
        buffered = buffered.slice(newline + 1);
        this.#handle(socket, JSON.parse(line));
      }
    });
  }

  #handle(socket, request) {
    this.requests.push({ method: request.method, params: request.params });
    this.#notify();
    if (request.method === 'events.subscribe') {
      const subscriptions = request.params.subscriptions;
      this.#subscribers.set(
        socket,
        subscriptions.map((subscription) => subscription.type),
      );
      socket.write(encode({ id: request.id, result: { type: 'subscription_started' } }));
      this.#notify();
      return;
    }
    const handler = this.#replies.get(request.method);
    if (handler === undefined) {
      socket.end(
        encode({ id: request.id, error: { code: 'invalid_request', message: 'unknown method' } }),
      );
      return;
    }
    const fail = (error) => {
      const code = error instanceof ReplyError ? error.code : 'invalid_request';
      socket.end(encode({ id: request.id, error: { code, message: code } }));
    };
    try {
      // A handler may return a promise; its reply is sent once the promise settles.
      void Promise.resolve(handler(request.params)).then(
        (result) => socket.end(encode({ id: request.id, result })),
        fail,
      );
    } catch (error) {
      fail(error);
    }
  }

  #write(event, line) {
    for (const [socket, types] of this.#subscribers) {
      const delivered = types.some((type) => type === event || WIRE_EVENT_NAMES[type] === event);
      if (delivered) socket.write(encode(line));
    }
  }

  #notify() {
    for (const check of [...this.#waiters]) check();
  }
}
