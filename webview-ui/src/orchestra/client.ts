import type {
  Orchestra,
  OrchestraAsk,
  OrchestraClientMessage,
  OrchestraLogLine,
  OrchestraRequests,
  OrchestraServerMessage,
  OrchestraTopics,
} from '../../../core/src/orchestra.js';
import {
  ACK_TIMEOUT_MS,
  FRAME_MAX_BYTES,
  LINK_FULL,
  LINK_OVER,
  LOG_MAX_LINES,
  NOT_SENT,
  RETRY_FIRST_MS,
  RETRY_MAX_MS,
  TOO_LONG,
  UPLOAD_CHUNK_BYTES,
} from './constants.js';

type WithoutCommandId<T> = T extends unknown ? Omit<T, 'commandId'> : never;
export type Command = WithoutCommandId<OrchestraClientMessage> | { type: 'close'; open: string };
export type Result<T> = { ok: true; data: T } | { ok: false; message: string };
/** `data` is what a feature's reply brought; a bare yes has none. */
export type CommandResult = { ok: true; data?: unknown } | { ok: false; message: string };

interface Topic {
  frame: { type: 'open'; topic: string; params: unknown; commandId: string };
  onPush: (data: unknown) => void;
  onClosed: (message?: string) => void;
}

export interface OpenLog {
  id: string;
  jobId: string;
  lines: OrchestraLogLine[];
}

/** A message being written, or on its way. */
export interface Draft {
  text: string;
  busy: boolean;
  error: string;
}

export interface OrchestraPageState {
  /** `ended` and `full` are the last word of a shared link: nothing connects again. */
  connection: 'connecting' | 'open' | 'lost' | 'ended' | 'full';
  /** The first snapshot has arrived. */
  ready: boolean;
  /** A shared link: the page shows no control. */
  readOnly: boolean;
  orchestras: Orchestra[];
  /** The job logs this page has open, by `draftKey`. */
  logs: Record<string, OpenLog>;
  /** By `answerKey`. `busy` stays on after the ack, until the question goes away. */
  answers: Record<string, { busy: boolean; error?: string }>;
  /** By `draftKey`; here and not in a form, so closing a panel loses no text and no failure. */
  drafts: Record<string, Draft>;
}

export const draftKey = (id: string, jobId?: string) => `${id}/${jobId ?? ''}`;
export const answerKey = (id: string, askId: string) => `${id}/${askId}`;

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

/** Keeps the old object of every list item that did not change, so its component does not render. */
function reuse<T extends { id: string }>(old: T[], next: T[]): T[] {
  const byId = new Map(old.map((item) => [item.id, item]));
  return next.map((item) => {
    const before = byId.get(item.id);
    return before && same(before, item) ? before : item;
  });
}

function applyUpdate(list: Orchestra[], next: Orchestra): Orchestra[] {
  const at = list.findIndex((o) => o.id === next.id);
  if (at < 0) return [...list, next];
  const old = list[at];
  const merged = { ...next, jobs: reuse(old.jobs, next.jobs), chat: reuse(old.chat, next.chat) };
  return list.map((o, i) => (i === at ? merged : o));
}

function appendLines(old: OrchestraLogLine[], lines: OrchestraLogLine[]): OrchestraLogLine[] {
  const last = old.at(-1)?.seq ?? -1;
  return [...old, ...lines.filter((line) => line.seq > last)].slice(-LOG_MAX_LINES);
}

const openAsks = (o: Orchestra): OrchestraAsk[] =>
  [o.ask, ...o.jobs.map((job) => job.ask)].filter((ask) => ask !== undefined);

/** The state after one server message. Acks and refusals belong to the sender, not here. */
function reduce(state: OrchestraPageState, message: OrchestraServerMessage): OrchestraPageState {
  switch (message.type) {
    case 'snapshot': {
      // Still asking after a reconnect means the answer did not get through.
      const failed = Object.entries(state.answers).filter(([, answer]) => !answer.busy);
      const answers = Object.fromEntries(failed);
      const readOnly = message.readOnly === true;
      const { orchestras } = message;
      return dropOldAnswers({ ...state, ready: true, readOnly, orchestras, answers });
    }
    case 'update':
      return dropOldAnswers({
        ...state,
        orchestras: applyUpdate(state.orchestras, message.orchestra),
      });
    case 'removed':
      return dropOldAnswers({
        ...state,
        orchestras: state.orchestras.filter((o) => o.id !== message.id),
      });
    case 'log': {
      const key = draftKey(message.id, message.jobId);
      const log = state.logs[key];
      if (!log) return state;
      const lines = appendLines(message.reset ? [] : log.lines, message.lines);
      return { ...state, logs: { ...state.logs, [key]: { ...log, lines } } };
    }
    default:
      return state;
  }
}

function dropOldAnswers(state: OrchestraPageState): OrchestraPageState {
  const keys = Object.keys(state.answers);
  if (keys.length === 0) return state;
  const open = new Set(
    state.orchestras.flatMap((o) => openAsks(o).map((ask) => answerKey(o.id, ask.id))),
  );
  if (keys.every((key) => open.has(key))) return state;
  const answers = Object.fromEntries(Object.entries(state.answers).filter(([k]) => open.has(k)));
  return { ...state, answers };
}

/** The socket and the page's state. A command is sent once or reported as not sent, never replayed. */
export class OrchestraClient {
  private state: OrchestraPageState = {
    connection: 'connecting',
    ready: false,
    readOnly: false,
    orchestras: [],
    logs: {},
    answers: {},
    drafts: {},
  };
  private readonly listeners = new Set<() => void>();
  private readonly waiting = new Map<string, (result: CommandResult) => void>();
  private readonly openSocket: () => WebSocket;
  /** The topics that are open, by the `commandId` that opened them. */
  private readonly topics = new Map<string, Topic>();
  /** How many parts of the page follow each open log. */
  private readonly followers = new Map<string, number>();
  private socket: WebSocket | null = null;
  private failures = 0;

  constructor(openSocket: () => WebSocket) {
    this.openSocket = openSocket;
  }

  readonly getState = (): OrchestraPageState => this.state;

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  private set(next: OrchestraPageState): void {
    if (next === this.state) return;
    this.state = next;
    for (const listener of this.listeners) listener();
  }

  connect(): void {
    const socket = this.openSocket();
    this.socket = socket;
    socket.onopen = () => {
      this.set({ ...this.state, connection: 'open' });
      // A subscription, not a command: asking again changes nothing on the server.
      for (const { id, jobId } of Object.values(this.state.logs)) {
        void this.send({ type: 'openLog', id, jobId });
      }
      for (const { frame } of this.topics.values()) socket.send(JSON.stringify(frame));
    };
    socket.onmessage = (event: MessageEvent<string>) => this.receive(event.data);
    socket.onclose = ({ code }) => this.lose(code);
  }

  private receive(text: string): void {
    let message: OrchestraServerMessage;
    try {
      message = JSON.parse(text) as OrchestraServerMessage;
    } catch {
      return;
    }
    if (message.type === 'snapshot') this.failures = 0;
    if (message.type === 'ack') return this.settle(message.commandId, { ok: true });
    if (message.type === 'reply') {
      return this.settle(message.commandId, { ok: true, data: message.data });
    }
    if (message.type === 'push') return this.topics.get(message.open)?.onPush(message.data);
    if (message.type === 'closed') return this.endTopic(message.open, message.message);
    if (message.type === 'refused') {
      this.endTopic(message.commandId, message.message);
      return this.settle(message.commandId, { ok: false, message: message.message });
    }
    this.set(reduce(this.state, message));
  }

  private lose(code: number): void {
    this.socket = null;
    const last = LINK_OVER.includes(code) ? 'ended' : code === LINK_FULL ? 'full' : undefined;
    this.set({ ...this.state, connection: last ?? 'lost' });
    for (const commandId of [...this.waiting.keys()]) {
      this.settle(commandId, { ok: false, message: NOT_SENT });
    }
    if (last) return;
    setTimeout(() => this.connect(), Math.min(RETRY_FIRST_MS * 2 ** this.failures, RETRY_MAX_MS));
    this.failures += 1;
  }

  private settle(commandId: string, result: CommandResult): void {
    this.waiting.get(commandId)?.(result);
    this.waiting.delete(commandId);
  }

  private endTopic(open: string, message?: string): void {
    const topic = this.topics.get(open);
    this.topics.delete(open);
    topic?.onClosed(message);
  }

  send(command: Command): Promise<CommandResult> {
    return this.transmit(command, ACK_TIMEOUT_MS);
  }

  /** Without `timeoutMs`, waits for as long as the connection lasts. */
  private transmit(command: object, timeoutMs?: number): Promise<CommandResult> {
    const { socket } = this;
    if (socket?.readyState !== WebSocket.OPEN) {
      return Promise.resolve({ ok: false, message: NOT_SENT });
    }
    const commandId = crypto.randomUUID();
    const frame = JSON.stringify({ ...command, commandId });
    if (new TextEncoder().encode(frame).length > FRAME_MAX_BYTES) {
      return Promise.resolve({ ok: false, message: TOO_LONG });
    }
    socket.send(frame);
    return new Promise((resolve) => {
      const late = () => this.settle(commandId, { ok: false, message: NOT_SENT });
      const timer = timeoutMs === undefined ? undefined : setTimeout(late, timeoutMs);
      this.waiting.set(commandId, (result) => {
        clearTimeout(timer);
        resolve(result);
      });
    });
  }

  /**
   * A request of a feature. Sent once, like a command; a folder dialog or a cloud machine may
   * take minutes, so only a lost connection ends the wait.
   */
  async request<K extends keyof OrchestraRequests>(
    type: K,
    params: OrchestraRequests[K]['params'],
  ): Promise<Result<OrchestraRequests[K]['reply']>> {
    const result = await this.transmit({ type, params });
    if (!result.ok) return result;
    return { ok: true, data: (result.data ?? null) as OrchestraRequests[K]['reply'] };
  }

  /**
   * Follows a topic until the returned function is called. A lost connection opens it again;
   * `onClosed` means the server ended or refused it.
   */
  open<K extends keyof OrchestraTopics>(
    topic: K,
    params: OrchestraTopics[K]['params'],
    onPush: (data: OrchestraTopics[K]['push']) => void,
    onClosed: (message?: string) => void,
  ): () => void {
    const commandId = crypto.randomUUID();
    const frame = { type: 'open', topic, params, commandId } as const;
    this.topics.set(commandId, { frame, onPush: onPush as Topic['onPush'], onClosed });
    if (this.socket?.readyState === WebSocket.OPEN) this.socket.send(JSON.stringify(frame));
    return () => {
      if (!this.topics.delete(commandId)) return;
      void this.send({ type: 'close', open: commandId });
    };
  }

  /** Sends bytes; `data` is the `upload` a request then names. */
  async upload(bytes: Uint8Array): Promise<Result<string>> {
    const uploadId = crypto.randomUUID();
    let at = 0;
    do {
      const part = bytes.subarray(at, at + UPLOAD_CHUNK_BYTES);
      const data = btoa(Array.from(part, (byte) => String.fromCharCode(byte)).join(''));
      const result = await this.transmit({ type: 'upload', uploadId, data }, ACK_TIMEOUT_MS);
      if (!result.ok) return result;
      at += UPLOAD_CHUNK_BYTES;
    } while (at < bytes.length);
    return { ok: true, data: uploadId };
  }

  /** The same question shows in several places; the first press closes it in all of them. */
  answer(id: string, askId: string, values: string[]): void {
    const key = answerKey(id, askId);
    if (this.state.answers[key]?.busy) return;
    this.setAnswer(key, { busy: true });
    void this.send({ type: 'answer', id, askId, values }).then((result) => {
      if (!result.ok) this.setAnswer(key, { busy: false, error: result.message });
    });
  }

  private setAnswer(key: string, answer: { busy: boolean; error?: string }): void {
    this.set(dropOldAnswers({ ...this.state, answers: { ...this.state.answers, [key]: answer } }));
  }

  setDraft(id: string, jobId: string | undefined, text: string): void {
    this.putDraft(draftKey(id, jobId), { text, busy: false, error: '' });
  }

  /** The text goes away only once the server has it; what was typed on meanwhile stays. */
  sendDraft(id: string, jobId: string | undefined): void {
    const key = draftKey(id, jobId);
    const draft = this.state.drafts[key];
    const text = draft?.text.trim();
    if (!text || draft.busy) return;
    this.putDraft(key, { ...draft, busy: true, error: '' });
    void this.send({ type: 'send', id, text, jobId }).then((result) => {
      const now = this.state.drafts[key] ?? draft;
      const typedOn = now.text !== draft.text;
      if (result.ok) return typedOn || this.putDraft(key, null);
      this.putDraft(key, { ...now, busy: false, error: result.message });
    });
  }

  private putDraft(key: string, draft: Draft | null): void {
    const drafts = { ...this.state.drafts };
    if (draft) drafts[key] = draft;
    else delete drafts[key];
    this.set({ ...this.state, drafts });
  }

  /** Each call is paired with a `closeLog`: a panel and the page of all children may share one. */
  openLog(id: string, jobId: string): void {
    const key = draftKey(id, jobId);
    const followers = this.followers.get(key) ?? 0;
    this.followers.set(key, followers + 1);
    if (followers > 0) return;
    const logs = { ...this.state.logs, [key]: { id, jobId, lines: [] } };
    this.set({ ...this.state, logs });
    void this.send({ type: 'openLog', id, jobId });
  }

  closeLog(id: string, jobId: string): void {
    const key = draftKey(id, jobId);
    const followers = this.followers.get(key);
    if (followers === undefined) return;
    if (followers > 1) {
      this.followers.set(key, followers - 1);
      return;
    }
    this.followers.delete(key);
    const logs = { ...this.state.logs };
    delete logs[key];
    this.set({ ...this.state, logs });
    void this.send({ type: 'closeLog', id, jobId });
  }
}
