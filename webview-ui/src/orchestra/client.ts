import type {
  Orchestra,
  OrchestraAsk,
  OrchestraClientMessage,
  OrchestraLogLine,
  OrchestraServerMessage,
} from '../../../core/src/orchestra.js';
import {
  ACK_TIMEOUT_MS,
  FRAME_MAX_BYTES,
  LOG_MAX_LINES,
  NOT_SENT,
  RETRY_FIRST_MS,
  RETRY_MAX_MS,
  TOO_LONG,
} from './constants.js';

type WithoutCommandId<T> = T extends unknown ? Omit<T, 'commandId'> : never;
export type Command = WithoutCommandId<OrchestraClientMessage>;
export type CommandResult = { ok: true } | { ok: false; message: string };

/** A message being written, or on its way. */
export interface Draft {
  text: string;
  busy: boolean;
  error: string;
}

export interface OrchestraPageState {
  connection: 'connecting' | 'open' | 'lost';
  /** The first snapshot has arrived. */
  ready: boolean;
  orchestras: Orchestra[];
  /** The one job log this page has open. */
  log: { id: string; jobId: string; lines: OrchestraLogLine[] } | null;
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
      return dropOldAnswers({ ...state, ready: true, orchestras: message.orchestras, answers });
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
      const { log } = state;
      if (!log || log.id !== message.id || log.jobId !== message.jobId) return state;
      const lines = appendLines(message.reset ? [] : log.lines, message.lines);
      return { ...state, log: { ...log, lines } };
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
    orchestras: [],
    log: null,
    answers: {},
    drafts: {},
  };
  private readonly listeners = new Set<() => void>();
  private readonly waiting = new Map<string, (result: CommandResult) => void>();
  private readonly openSocket: () => WebSocket;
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
      const { log } = this.state;
      // A subscription, not a command: asking again changes nothing on the server.
      if (log) void this.send({ type: 'openLog', id: log.id, jobId: log.jobId });
    };
    socket.onmessage = (event: MessageEvent<string>) => this.receive(event.data);
    socket.onclose = () => this.lose();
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
    if (message.type === 'refused') {
      return this.settle(message.commandId, { ok: false, message: message.message });
    }
    this.set(reduce(this.state, message));
  }

  private lose(): void {
    this.socket = null;
    this.set({ ...this.state, connection: 'lost' });
    for (const commandId of [...this.waiting.keys()]) {
      this.settle(commandId, { ok: false, message: NOT_SENT });
    }
    setTimeout(() => this.connect(), Math.min(RETRY_FIRST_MS * 2 ** this.failures, RETRY_MAX_MS));
    this.failures += 1;
  }

  private settle(commandId: string, result: CommandResult): void {
    this.waiting.get(commandId)?.(result);
    this.waiting.delete(commandId);
  }

  send(command: Command): Promise<CommandResult> {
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
      const timer = setTimeout(
        () => this.settle(commandId, { ok: false, message: NOT_SENT }),
        ACK_TIMEOUT_MS,
      );
      this.waiting.set(commandId, (result) => {
        clearTimeout(timer);
        resolve(result);
      });
    });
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

  /** The text goes away only once the server has it. */
  sendDraft(id: string, jobId: string | undefined): void {
    const key = draftKey(id, jobId);
    const draft = this.state.drafts[key];
    const text = draft?.text.trim();
    if (!text || draft.busy) return;
    this.putDraft(key, { ...draft, busy: true, error: '' });
    void this.send({ type: 'send', id, text, jobId }).then((result) =>
      this.putDraft(key, result.ok ? null : { ...draft, busy: false, error: result.message }),
    );
  }

  private putDraft(key: string, draft: Draft | null): void {
    const drafts = { ...this.state.drafts };
    if (draft) drafts[key] = draft;
    else delete drafts[key];
    this.set({ ...this.state, drafts });
  }

  openLog(id: string, jobId: string): void {
    const { log } = this.state;
    if (log?.id === id && log.jobId === jobId) return;
    this.closeLog();
    this.set({ ...this.state, log: { id, jobId, lines: [] } });
    void this.send({ type: 'openLog', id, jobId });
  }

  closeLog(): void {
    const { log } = this.state;
    if (!log) return;
    this.set({ ...this.state, log: null });
    void this.send({ type: 'closeLog', id: log.id, jobId: log.jobId });
  }
}
