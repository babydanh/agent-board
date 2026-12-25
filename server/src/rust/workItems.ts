/**
 * Slice 8, work items (task 3.7, token `workItems`, design §12b.3): the Rust stub factory.
 * Seam: `startWorkItems` (`workspaceCompanyHost.ts`).
 */
import type {
  CompanyRole,
  CompanyWorkItemsMessage,
  SquadSettings,
  WorkItem,
  WorkItemAssignee,
  WorkItemVerdict,
} from '../../../core/src/messages.js';
import { CompanyError } from '../company/companyError.js';
import { isFinished, type WorkItemDraft } from '../company/workItems/workItemModel.js';
import { squadWorkstreamKey } from '../company/workItems/workItemScheduler.js';
import type { WorkItemCommand } from '../company/workItems/workItemService.js';
import type { WorkItemWiring, WorkItemWiringOptions } from '../company/workItems/workItemWiring.js';
import { type RustRpcClient, RustRpcError } from './rpcClient.js';

/** The item fields a create or an assign may name. */
type ItemFields = Pick<WorkItemDraft, 'repo' | 'role' | 'areas' | 'agent'>;

/**
 * What the board reaches of one folder's work items (design §12b.4.8). Node's `WorkItemService`
 * satisfies it structurally; the Rust stub serves the reads from a replica (R), the listeners from
 * notifications (E) and every command as a call (C).
 */
export interface WorkItemServicePort {
  snapshot(): CompanyWorkItemsMessage;
  get(id: string): WorkItem | undefined;
  findOpen(sequence: number): WorkItem | undefined;
  archivedItems(): WorkItem[];
  currentSettings(): SquadSettings;
  onChange(listener: () => void): () => void;
  onItemSettled(listener: (item: WorkItem) => void): () => void;
  create(command: WorkItemCommand & Omit<WorkItemDraft, 'dependsOnDrafts'>): Promise<string>;
  createWorkItems(
    drafts: readonly WorkItemDraft[],
    options: { squadRunId: string },
  ): Promise<string[]>;
  assign(
    command: WorkItemCommand & { id: string; assignee: WorkItemAssignee } & ItemFields,
  ): Promise<void>;
  followUp(command: WorkItemCommand & { id: string; text: string }): Promise<void>;
  mark(command: WorkItemCommand & { id: string; verdict: WorkItemVerdict }): Promise<void>;
  pushToCloud(command: WorkItemCommand & { id: string }): Promise<void>;
  pullCloud(command: WorkItemCommand & { id: string }): Promise<void>;
  closeCloudIssue(command: WorkItemCommand & { issue: number }): Promise<void>;
  cancel(command: WorkItemCommand & { id: string; keepWorktree?: boolean }): Promise<void>;
  note(command: WorkItemCommand & { id: string; text: string }): Promise<void>;
  judgeAgain(command: WorkItemCommand & { id: string }): Promise<void>;
  cleanWorktree(command: WorkItemCommand & { id: string }): Promise<void>;
  setDependencies(
    command: WorkItemCommand & { id: string; dependsOn: readonly string[] },
  ): Promise<void>;
  setRole(
    command: WorkItemCommand & { agent: WorkItemAssignee; description: string },
  ): Promise<void>;
  setSettings(command: WorkItemCommand & { settings: SquadSettings }): Promise<void>;
  restore(id: string): Promise<void>;
  checkClaude(): Promise<void>;
  reconcileNow(): Promise<void>;
  refreshDeliveries(): Promise<void>;
  /** Void: it never rejects (design §12b.1 rule 3). */
  scheduleReconcile(): void;
}

/** What the stub sends Rust of the coordinator's state (design §12b.2 RR). */
export interface NodeReplica {
  readonly version: number;
  readonly sessions: readonly {
    readonly id: string;
    readonly code: string;
    readonly name: string;
    readonly status: string;
    readonly role: string;
    readonly cwd?: string;
    readonly sessionFile?: string;
  }[];
  readonly compactProposals: readonly string[];
}

/** Rust's state of one folder: what the board receives, the archived items and the settings. */
interface FolderState {
  readonly version: number;
  readonly message: CompanyWorkItemsMessage;
  readonly archived: WorkItem[];
  readonly settings: SquadSettings;
}

/** One RR version counter per Node process, never reset (design §12b.2 RR item 1). */
let replicaCounter = 0;

/** Rust waits this long for a closing folder past `CLOSE_WAIT` before `work_items_closing`. */
const START_MARGIN_MS = 5_000;
/** Used when the hello reply named no `CLOSE_WAIT`. */
const CLOSE_WAIT_FALLBACK_MS = 15_000;
/** Reverse-call answers kept per folder (running ones are never dropped for room). */
const ANSWER_MEMORY_MAX = 256;
/** How long an answer is kept when Rust named no `keepMs`. */
const ANSWER_TTL_MS = 10 * 60_000;
/** The longest `keepMs` honoured: Rust's longest reverse call (a judge turn, 6 h) and a margin. */
const ANSWER_KEEP_MAX_MS = 7 * 60 * 60_000;
/** Added to `keepMs`, and kept past the settle, for the resend's own time on the wire. */
const ANSWER_KEEP_MARGIN_MS = 60_000;
/** Settle seqs remembered above the contiguous mark before the oldest is let go. */
const SETTLE_MEMORY_MAX = 512;
/** Transport failures after which a `dispose` is sent again (never a service error). */
const TRANSPORT_CODES: ReadonlySet<string> = new Set(['disconnected', 'not_connected', 'timeout']);

/** One open folder of one client. */
interface Folder {
  readonly options: WorkItemWiringOptions;
  state: FolderState | undefined;
  /** The last replica sent, without its version; cleared when a call that carried one failed. */
  lastSent: string | undefined;
  readonly changeListeners: Set<() => void>;
  readonly settledListeners: Set<(item: WorkItem) => void>;
  readonly judges: Map<string, AbortController>;
  /** Reverse calls by the key Rust sent: a call sent again after a pipe drop gets that run's result. */
  readonly answers: Map<string, Answer>;
  /** A `scheduleReconcile` the pipe lost, sent again at the next resync. */
  reconcileLost: boolean;
  /** Every settle seq up to this one was heard; the resync asks Rust for the frames after it. */
  settledUpTo: number;
  /** Seqs heard above `settledUpTo` (frames may arrive out of order around a resync). */
  readonly settledHeard: Set<number>;
}

/** A reverse call Rust made, kept by its key: running, or settled at `settledAt`; kept until `keepUntil`. */
export interface Answer {
  readonly promise: Promise<unknown>;
  settledAt: number | undefined;
  keepUntil: number;
}

/** One `workItems.itemSettled` frame, as notified and as replayed in a resync answer. */
interface SettleFrame {
  readonly seq: number;
  readonly item: WorkItem;
}

/** What one client's stubs share: open folders by namespace dir and the disposes not answered yet. */
interface ClientState {
  readonly folders: Map<string, Folder>;
  readonly closing: Map<string, () => void>;
}

const clients = new WeakMap<RustRpcClient, ClientState>();

function isTransport(error: unknown): boolean {
  return error instanceof RustRpcError && TRANSPORT_CODES.has(error.code);
}

function message(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** The coordinator's sessions and the compact proposals of the folder's items, as Rust reads them. */
function readReplica(folder: Folder, extraProposal?: string): Omit<NodeReplica, 'version'> {
  const { coordinator, isCompactSquadProposal } = folder.options;
  const sessions = coordinator.snapshot().sessions.map((session) => {
    const sessionFile = coordinator.sessionFile?.(session.id);
    return {
      id: session.id,
      code: session.code,
      name: session.name,
      status: session.status,
      role: session.role,
      ...(session.cwd === undefined ? {} : { cwd: session.cwd }),
      ...(sessionFile === undefined ? {} : { sessionFile }),
    };
  });
  const runs = new Set<string>();
  for (const item of [...(folder.state?.message.items ?? []), ...(folder.state?.archived ?? [])]) {
    if (item.squadRunId !== undefined) runs.add(item.squadRunId);
  }
  if (extraProposal !== undefined) runs.add(extraProposal);
  const compactProposals = [...runs].filter((id) => isCompactSquadProposal?.(id) === true).sort();
  return { sessions, compactProposals };
}

function fresh(replica: Omit<NodeReplica, 'version'>): NodeReplica {
  replicaCounter += 1;
  return { version: replicaCounter, ...replica };
}

/** The replica when it differs from the last one sent (§12b.2 RR item 3), else undefined. */
function changedReplica(folder: Folder, extraProposal?: string): NodeReplica | undefined {
  const replica = readReplica(folder, extraProposal);
  const text = JSON.stringify(replica);
  if (text === folder.lastSent) return undefined;
  folder.lastSent = text;
  return fresh(replica);
}

/** Applies Rust's state when newer, then tells Node as `commit()` does: publish, then listeners. */
function applyState(folder: Folder, state: FolderState | undefined): void {
  if (
    state === undefined ||
    (folder.state !== undefined && state.version <= folder.state.version)
  ) {
    return;
  }
  folder.state = state;
  folder.options.publish(state.message);
  for (const listener of [...folder.changeListeners]) listener();
}

function folderOf(shared: ClientState, params: unknown): Folder {
  const namespaceDir = (params as { namespaceDir?: unknown } | null)?.namespaceDir;
  const folder = typeof namespaceDir === 'string' ? shared.folders.get(namespaceDir) : undefined;
  if (folder === undefined) throw new Error('work items folder is closed');
  return folder;
}

/**
 * Runs a reverse call once per key (§12b.2 B): a pipe drop leaves Rust without the answer, so Rust
 * sends the call again with the same key and gets the first run's result, or joins it while it
 * runs. Each send names `keepMs`, how long Rust may still send the key again: the answer is kept
 * that long (capped), so a resync after a long sleep never runs it twice.
 */
export function once(
  folder: { readonly answers: Map<string, Answer> },
  key: unknown,
  keepMs: unknown,
  run: () => Promise<unknown>,
): Promise<unknown> {
  if (typeof key !== 'string') return run();
  const now = Date.now();
  const keep =
    Math.min(
      typeof keepMs === 'number' && keepMs >= 0 ? keepMs : ANSWER_TTL_MS,
      ANSWER_KEEP_MAX_MS,
    ) + ANSWER_KEEP_MARGIN_MS;
  const known = folder.answers.get(key);
  if (known !== undefined) {
    known.keepUntil = Math.max(known.keepUntil, now + keep);
    return known.promise;
  }
  const answer: Answer = { promise: run(), settledAt: undefined, keepUntil: now + keep };
  const settled = (): void => {
    answer.settledAt = Date.now();
    answer.keepUntil = Math.max(answer.keepUntil, answer.settledAt + ANSWER_KEEP_MARGIN_MS);
  };
  answer.promise.then(settled, settled);
  folder.answers.set(key, answer);
  forgetAnswers(folder, now);
  return answer.promise;
}

/** Drops the expired answers, then, past the cap, the settled ones that expire first; never a running one. */
function forgetAnswers(folder: { readonly answers: Map<string, Answer> }, now: number): void {
  for (const [key, entry] of folder.answers) {
    if (entry.settledAt !== undefined && now > entry.keepUntil) folder.answers.delete(key);
  }
  if (folder.answers.size <= ANSWER_MEMORY_MAX) return;
  const settled = [...folder.answers]
    .filter(([, entry]) => entry.settledAt !== undefined)
    .sort(([, a], [, b]) => a.keepUntil - b.keepUntil);
  for (const [key] of settled) {
    if (folder.answers.size <= ANSWER_MEMORY_MAX) return;
    folder.answers.delete(key);
  }
}

/** `keepMs` of a reverse call's params. */
function keepOf(params: unknown): unknown {
  return (params as { keepMs?: unknown } | null)?.keepMs;
}

/** B handlers: what Rust reaches of Node's coordinator, judge and runtime, per folder. */
function reverse(shared: ClientState): Record<string, (params: unknown) => Promise<unknown>> {
  const withReplica = (
    folder: Folder,
    params: unknown,
    key: unknown,
    run: () => Promise<unknown>,
  ) =>
    once(folder, key, keepOf(params), async () => {
      const result = await run();
      return { result: result ?? null, replica: fresh(readReplica(folder)) };
    });
  return {
    submit: async (params) => {
      const folder = folderOf(shared, params);
      const { sessionId, text, mode, requestId, key } = params as Record<string, string>;
      return withReplica(folder, params, key, () =>
        folder.options.coordinator.submitPrompt({
          requestId,
          text,
          delivery: 'prompt',
          targetSessionId: sessionId,
          mode: mode as 'chat' | 'company',
        }),
      );
    },
    openChat: async (params) => {
      const folder = folderOf(shared, params);
      const { cwd, role, workstreamKey, key } = params as Record<string, string>;
      return withReplica(folder, params, key, () =>
        folder.options.coordinator.openNewChat({ cwd, role: role as CompanyRole, workstreamKey }),
      );
    },
    park: async (params) => {
      const folder = folderOf(shared, params);
      const { sessionId, key } = params as Record<string, string>;
      return withReplica(folder, params, key, () =>
        folder.options.coordinator.parkSquadSession(sessionId),
      );
    },
    wake: async (params) => {
      const folder = folderOf(shared, params);
      const { sessionId, key } = params as Record<string, string>;
      return withReplica(folder, params, key, () => wake(folder.options.coordinator, sessionId));
    },
    setLiveRunnerLimits: async (params) => {
      const folder = folderOf(shared, params);
      const { live, retained } = params as Record<string, number>;
      folder.options.setLiveRunnerLimits?.(live, retained);
      return null;
    },
    prepareWorktree: async (params) => {
      const folder = folderOf(shared, params);
      const { folder: root, repo, worktree, key } = params as Record<string, string>;
      return once(folder, key, keepOf(params), async () => {
        const prepare = folder.options.prepareWorktree;
        if (prepare !== undefined) await prepare({ folder: root, repo, worktree });
        return null;
      });
    },
    judge: async (params) => {
      const folder = folderOf(shared, params);
      const { id, prompt } = params as Record<string, string>;
      // The turn's id is its key: a turn sent again after a pipe drop joins this one.
      return once(folder, id, keepOf(params), async () => {
        const controller = new AbortController();
        folder.judges.set(id, controller);
        try {
          return { result: await folder.options.judge.run(prompt, controller.signal) };
        } finally {
          folder.judges.delete(id);
        }
      });
    },
    judgeCancel: async (params) => {
      const { namespaceDir, id } = params as Record<string, string>;
      shared.folders.get(namespaceDir)?.judges.get(id)?.abort();
      return null;
    },
  };
}

/** Wakes a parked session as Node's wiring does: the same chat reopened in its checkout. */
async function wake(coordinator: WorkItemWiringOptions['coordinator'], sessionId: string) {
  const session = coordinator.snapshot().sessions.find((entry) => entry.id === sessionId);
  if (session?.status !== 'parked' || session.cwd === undefined) return;
  const reopened = await coordinator.openNewChat({
    cwd: session.cwd,
    role: session.role,
    workstreamKey: squadWorkstreamKey(session.role, session.cwd),
  });
  if (reopened !== sessionId) throw new Error('Phiên đã đậu chưa mở lại được.');
}

function clientState(client: RustRpcClient): ClientState {
  const known = clients.get(client);
  if (known !== undefined) return known;
  const shared: ClientState = { folders: new Map(), closing: new Map() };
  clients.set(client, shared);
  for (const [method, handler] of Object.entries(reverse(shared))) {
    client.handle(`workItems.${method}`, handler);
  }
  client.onNotification('workItems.state', (params) => {
    const { namespaceDir, ...state } = params as FolderState & { namespaceDir: string };
    const folder = shared.folders.get(namespaceDir);
    // An unchanged archive is not sent again: the one held stays.
    if (folder !== undefined) {
      applyState(folder, { ...state, archived: state.archived ?? folder.state?.archived ?? [] });
    }
  });
  client.onNotification('workItems.itemSettled', (params) => {
    const { namespaceDir, ...frame } = params as SettleFrame & { namespaceDir: string };
    const folder = shared.folders.get(namespaceDir);
    if (folder !== undefined) settle(folder, frame);
  });
  client.onResync(() => {
    for (const resend of [...shared.closing.values()]) resend();
    for (const [namespaceDir, folder] of shared.folders) attach(client, namespaceDir, folder);
  });
  return shared;
}

/**
 * Tells the settle listeners of a frame not heard yet, whatever order frames come in (a direct
 * frame may overtake a resync answer). Node's squad counts a repeat once anyway.
 */
function settle(folder: Folder, frame: SettleFrame): void {
  if (frame.seq <= folder.settledUpTo || folder.settledHeard.has(frame.seq)) return;
  folder.settledHeard.add(frame.seq);
  while (folder.settledHeard.delete(folder.settledUpTo + 1)) folder.settledUpTo += 1;
  while (folder.settledHeard.size > SETTLE_MEMORY_MAX) {
    // A frame lost for good (older than what Rust keeps) must not hold the memory forever.
    const oldest = Math.min(...folder.settledHeard);
    folder.settledHeard.delete(oldest);
    folder.settledUpTo = oldest;
    while (folder.settledHeard.delete(folder.settledUpTo + 1)) folder.settledUpTo += 1;
  }
  for (const listener of [...folder.settledListeners]) listener(frame.item);
}

/**
 * Frames older than `oldest` (the oldest Rust still keeps) are gone for good: the mark moves past
 * them, so the resync no longer asks for them again and again.
 */
function skipLost(folder: Folder, oldest: number | null | undefined): void {
  if (typeof oldest !== 'number' || oldest <= folder.settledUpTo + 1) return;
  folder.settledUpTo = oldest - 1;
  for (const seq of folder.settledHeard) {
    if (seq <= folder.settledUpTo) folder.settledHeard.delete(seq);
  }
  while (folder.settledHeard.delete(folder.settledUpTo + 1)) folder.settledUpTo += 1;
}

/**
 * At resync: Rust gets the replica again and answers its state with the settle frames after
 * `settledAfter` (bounded in bytes), of which the ones the pipe lost are heard now; when Rust has
 * more it is asked again after the last one it sent. A lost reconcile is sent again.
 */
function attach(client: RustRpcClient, namespaceDir: string, folder: Folder): void {
  resyncFolder(client, namespaceDir, folder, folder.settledUpTo);
  if (!folder.reconcileLost) return;
  folder.reconcileLost = false;
  scheduleReconcile(client, namespaceDir, folder);
}

function resyncFolder(
  client: RustRpcClient,
  namespaceDir: string,
  folder: Folder,
  settledAfter: number,
): void {
  const replica = readReplica(folder);
  folder.lastSent = JSON.stringify(replica);
  client
    .call<
      | (FolderState & {
          settled?: SettleFrame[];
          settledMore?: boolean;
          settledOldest?: number | null;
        })
      | null
    >('workItems.$nodeReplica', { namespaceDir, ...fresh(replica), settledAfter })
    .then((answer) => {
      if (answer === null) return;
      const { settled, settledMore, settledOldest, ...state } = answer;
      applyState(folder, state);
      skipLost(folder, settledOldest);
      for (const frame of settled ?? []) settle(folder, frame);
      const last = settled?.at(-1);
      if (
        settledMore === true &&
        last !== undefined &&
        clients.get(client)?.folders.get(namespaceDir) === folder
      ) {
        resyncFolder(client, namespaceDir, folder, last.seq);
      }
    })
    .catch((error: unknown) => {
      folder.lastSent = undefined;
      console.warn(`[Pixel Agents] rust workItems.$nodeReplica failed: ${message(error)}`);
    });
}

/** Void (§12b.1 rule 3): always carries a fresh replica; one the pipe lost is sent at the next resync. */
function scheduleReconcile(client: RustRpcClient, namespaceDir: string, folder: Folder): void {
  const replica = readReplica(folder);
  folder.lastSent = JSON.stringify(replica);
  client
    .call('workItems.scheduleReconcile', { namespaceDir, replica: fresh(replica) })
    .catch((error: unknown) => {
      folder.lastSent = undefined;
      if (isTransport(error)) folder.reconcileLost = true;
      else
        console.warn(`[Pixel Agents] rust workItems.scheduleReconcile failed: ${message(error)}`);
    });
}

/**
 * Closes the folder in Rust (§12b.4.8 (4), (7)): resolves on a `{flushed}` answer; re-sends on a
 * transport error and at each resync; past `CLOSE_WAIT` rejects with an error carrying `settled`,
 * which resolves on the late answer.
 */
function closeFolder(
  client: RustRpcClient,
  shared: ClientState,
  namespaceDir: string,
): Promise<void> {
  let answered!: () => void;
  const settled = new Promise<void>((resolve) => {
    answered = resolve;
  });
  let done = false;
  const send = (): void => {
    if (done) return;
    client.call<{ flushed?: boolean }>('workItems.dispose', { namespaceDir }, null).then(
      (reply) => {
        if (done) return;
        done = true;
        shared.closing.delete(namespaceDir);
        if (reply?.flushed === false) {
          console.warn('[Pixel Agents] rust workItems: the last save of a closed folder failed');
        }
        answered();
      },
      (error: unknown) => {
        if (done || isTransport(error)) return;
        done = true;
        shared.closing.delete(namespaceDir);
        console.warn(`[Pixel Agents] rust workItems.dispose failed: ${message(error)}`);
        answered();
      },
    );
  };
  shared.closing.set(namespaceDir, send);
  send();
  const waitMs = client.closeWaitMs > 0 ? client.closeWaitMs : CLOSE_WAIT_FALLBACK_MS;
  return new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => {
      const error = new Error('work items are still being saved') as Error & {
        settled: Promise<void>;
      };
      error.settled = settled;
      reject(error);
    }, waitMs);
    void settled.then(() => {
      clearTimeout(timer);
      resolve();
    });
  });
}

/**
 * The folder's replica for a call of another slice of the same folder (the squad, task 3.8): one RR
 * per `namespaceDir` with one counter (§12b.2 RR). `replica` is undefined when unchanged since the
 * last send; `lost()` after a failed call makes the next one carry it again.
 */
export function workItemsReplica(
  client: RustRpcClient,
  namespaceDir: string,
): { readonly replica: NodeReplica | undefined; lost(): void } {
  const folder = clients.get(client)?.folders.get(namespaceDir);
  if (folder === undefined) return { replica: undefined, lost: () => undefined };
  const replica = changedReplica(folder);
  return {
    replica,
    lost: () => {
      if (replica !== undefined) folder.lastSent = undefined;
    },
  };
}

/** The port over one Rust folder: reads from the mirror, commands as calls carrying the replica. */
function port(client: RustRpcClient, namespaceDir: string, folder: Folder): WorkItemServicePort {
  const call = async <T>(member: string, args: unknown[], proposal?: string): Promise<T> => {
    const replica = changedReplica(folder, proposal);
    try {
      // The answer carries the state the command left, so a read right after it is exact.
      const answer = await client.call<{ result: T; state: FolderState }>(
        `workItems.${member}`,
        { namespaceDir, args, ...(replica === undefined ? {} : { replica }) },
        null,
      );
      applyState(folder, answer.state);
      return answer.result;
    } catch (error) {
      if (replica !== undefined) folder.lastSent = undefined;
      throw error;
    }
  };
  const state = (): FolderState => {
    if (folder.state === undefined) throw new Error('work items are not loaded');
    return folder.state;
  };
  const listen = <L>(set: Set<L>, listener: L) => {
    set.add(listener);
    return () => {
      set.delete(listener);
    };
  };
  return {
    snapshot: () => state().message,
    get: (id) =>
      state().message.items.find((item) => item.id === id) ??
      state().archived.find((item) => item.id === id),
    findOpen: (sequence) =>
      state().message.items.find((item) => item.sequence === sequence && !isFinished(item.status)),
    archivedItems: () => [...state().archived],
    currentSettings: () => ({ ...state().settings }),
    onChange: (listener) => listen(folder.changeListeners, listener),
    onItemSettled: (listener) => listen(folder.settledListeners, listener),
    create: (command) => call('create', [command]),
    createWorkItems: (drafts, options) =>
      call('createWorkItems', [drafts, options], options.squadRunId),
    assign: (command) => call('assign', [command]),
    followUp: (command) => call('followUp', [command]),
    mark: (command) => call('mark', [command]),
    pushToCloud: (command) => call('pushToCloud', [command]),
    pullCloud: (command) => call('pullCloud', [command]),
    closeCloudIssue: (command) => call('closeCloudIssue', [command]),
    cancel: (command) => call('cancel', [command]),
    note: (command) => call('note', [command]),
    judgeAgain: (command) => call('judgeAgain', [command]),
    cleanWorktree: (command) => call('cleanWorktree', [command]),
    setDependencies: (command) => call('setDependencies', [command]),
    setRole: (command) => call('setRole', [command]),
    setSettings: (command) => call('setSettings', [command]),
    restore: (id) => call('restore', [id]),
    checkClaude: () => call('checkClaude', []),
    reconcileNow: () => call('reconcileNow', []),
    refreshDeliveries: () => call('refreshDeliveries', []),
    scheduleReconcile: () => scheduleReconcile(client, namespaceDir, folder),
  };
}

/**
 * The stub of `startWorkItems` (Giao of task 3.7): the folder's instance lives in Rust, which owns
 * its `work-items.json`, timers, herdr roster, ledger reads and claude/agy runs; Node keeps the
 * coordinator, the judge runner and the runtime limits, which Rust reaches by reverse calls.
 */
function startRustWorkItems(
  client: RustRpcClient,
): (options: WorkItemWiringOptions) => Promise<WorkItemWiring> {
  return async (options) => {
    const shared = clientState(client);
    const { namespaceDir } = options;
    if (shared.folders.has(namespaceDir)) {
      throw new CompanyError('work_items_already_open', 'Việc của thư mục này đang mở.');
    }
    const folder: Folder = {
      options,
      state: undefined,
      lastSent: undefined,
      changeListeners: new Set(),
      settledListeners: new Set(),
      judges: new Map(),
      answers: new Map(),
      reconcileLost: false,
      settledUpTo: 0,
      settledHeard: new Set(),
    };
    shared.folders.set(namespaceDir, folder);
    const replica = readReplica(folder);
    folder.lastSent = JSON.stringify(replica);
    const waitMs = (client.closeWaitMs > 0 ? client.closeWaitMs : CLOSE_WAIT_FALLBACK_MS) * 2;
    try {
      const state = await client.call<FolderState>(
        'workItems.start',
        {
          namespaceDir,
          workspacePath: options.workspacePath,
          herdr: options.herdr !== undefined,
          prepareWorktree: options.prepareWorktree !== undefined,
          replica: fresh(replica),
        },
        waitMs + START_MARGIN_MS,
      );
      applyState(folder, state);
    } catch (error) {
      shared.folders.delete(namespaceDir);
      // A start that failed or timed out may still have built its instance (§12b.4.8 (7)).
      const closing = closeFolder(client, shared, namespaceDir);
      const failed = error as Error & { settled?: Promise<void> };
      failed.settled = closing.catch((late: { settled?: Promise<void> }) => late.settled);
      throw failed;
    }
    return {
      service: port(client, namespaceDir, folder),
      dispose: () => {
        shared.folders.delete(namespaceDir);
        for (const controller of folder.judges.values()) controller.abort();
        folder.changeListeners.clear();
        folder.settledListeners.clear();
        return closeFolder(client, shared, namespaceDir);
      },
    };
  };
}

export const rustWorkItems: (
  client: RustRpcClient,
) => (options: WorkItemWiringOptions) => Promise<WorkItemWiring> = startRustWorkItems;
