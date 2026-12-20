/**
 * Slice 9, squad (task 3.8, token `squad`, design §12b.3): the Rust stub factory.
 * Seam: `startSquad` (`workspaceCompanyHost.ts`).
 *
 * The folder's squad lives in Rust beside its work items, which it reaches in process; it owns
 * `squad-runs.json` and the turns. Node keeps the leader runner, which Rust reaches by a reverse
 * call keyed by the turn (sent again with the same key after a pipe drop). Scope: one folder per
 * `namespaceDir` per client, created by `start` and ended by `dispose`.
 */
import type { CompanySquadLiveMessage, CompanySquadMessage } from '../../../core/src/messages.js';
import { CompanyError } from '../company/companyError.js';
import { SquadLeaderError } from '../company/squad/squadRunner.js';
import type { SquadRequestCommand } from '../company/squad/squadService.js';
import type { SquadWiring, SquadWiringOptions } from '../company/squad/squadWiring.js';
import { type RustRpcClient, RustRpcError } from './rpcClient.js';
import { type Answer, once, workItemsReplica } from './workItems.js';

/** A command the board sent; the request id makes a resent command harmless. */
interface SquadCommand {
  readonly requestId: string;
}

/**
 * What the board reaches of one folder's squad (design §12b.4.9). Node's `SquadService` satisfies
 * it structurally; the Rust stub serves `snapshot` and `isCompactProposal` from a replica (R) and
 * every command as a call (C).
 */
export interface SquadServicePort {
  snapshot(): CompanySquadMessage;
  isCompactProposal(proposalId: string): boolean;
  request(command: SquadRequestCommand): Promise<string>;
  approve(
    command: SquadCommand & { runId: string; proposalId: string; rows: unknown },
  ): Promise<void>;
  dismiss(command: SquadCommand & { runId: string; proposalId: string }): Promise<void>;
  retry(command: SquadCommand & { runId: string }): Promise<void>;
  cancel(command: SquadCommand & { runId: string }): Promise<void>;
  remove(command: SquadCommand & { runId: string }): Promise<void>;
  reply(command: SquadCommand & { runId: string; text: string }): Promise<void>;
  close(command: SquadCommand & { runId: string }): Promise<void>;
}

/** Rust's state of one folder: what the board receives, numbered. */
interface FolderState {
  readonly version: number;
  readonly message: CompanySquadMessage;
  /** Set when the state was past Rust's frame bound and went out shortened (`squad/wire.rs`). */
  readonly truncated?: boolean;
}

/** Rust waits this long for a closing folder past `CLOSE_WAIT` before `squad_closing`. */
const START_MARGIN_MS = 5_000;
/** Used when the hello reply named no `CLOSE_WAIT`. */
const CLOSE_WAIT_FALLBACK_MS = 15_000;
/** Transport failures after which a `dispose` is sent again (never a service error). */
const TRANSPORT_CODES: ReadonlySet<string> = new Set(['disconnected', 'not_connected', 'timeout']);
/** Node's `MESSAGE.unknownError`: the detail of a turn that threw something not an Error. */
const UNKNOWN_ERROR = 'lỗi không rõ';

/** A leader turn Rust asked for, running in this process. */
interface Leader {
  readonly runId: string;
  readonly controller: AbortController;
}

/** One open folder of one client. */
interface Folder {
  readonly options: SquadWiringOptions;
  state: FolderState | undefined;
  /** Leader turns by the key Rust sent. */
  readonly leaders: Map<string, Leader>;
  /** Leader answers by key: a turn sent again after a pipe drop gets the first run's answer. */
  readonly answers: Map<string, Answer>;
  /** Runs whose live line the board shows: the resync clears the ones whose turn ended unseen. */
  readonly live: Set<string>;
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

/** Applies Rust's state when newer, then publishes it as `commit()` does. */
function applyState(folder: Folder, state: FolderState | undefined): void {
  if (
    state === undefined ||
    (folder.state !== undefined && state.version <= folder.state.version)
  ) {
    return;
  }
  if (state.truncated === true && folder.state?.truncated !== true) {
    console.warn(
      '[Pixel Agents] rust squad: the squad is too large for one frame; the board shows a shortened state (the file keeps every run)',
    );
  }
  folder.state = state;
  folder.options.publish(state.message);
}

/** Publishes a live line as Node's `sendLive` does, and remembers which runs show one. */
function publishLive(folder: Folder, live: CompanySquadLiveMessage): void {
  if (live.live === undefined) folder.live.delete(live.runId);
  else folder.live.add(live.runId);
  // The host's `publish` takes every server message; Node's service sends its live lines there too.
  (folder.options.publish as unknown as (message: CompanySquadLiveMessage) => void)(live);
}

/** B handlers: Node's leader runner, per folder. */
function reverse(shared: ClientState): Record<string, (params: unknown) => Promise<unknown>> {
  return {
    leader: async (params) => {
      const { namespaceDir, id, runId, startedAt, prompt, keepMs } = params as Record<
        string,
        unknown
      >;
      const folder =
        typeof namespaceDir === 'string' ? shared.folders.get(namespaceDir) : undefined;
      if (folder === undefined) throw new Error('squad folder is closed');
      return once(folder, id, keepMs, async () => {
        const controller = new AbortController();
        const key = String(id);
        folder.leaders.set(key, { runId: String(runId), controller });
        try {
          const output = await folder.options.leader.run(
            String(prompt),
            controller.signal,
            (live) => {
              // A closed folder shows nothing more, as Node's `sendLive` checks `disposed`.
              if (shared.folders.get(String(namespaceDir)) !== folder) return;
              publishLive(folder, {
                type: 'companySquadLive',
                workspacePath: folder.options.workspacePath,
                runId: String(runId),
                live: { ...live, startedAt: String(startedAt) },
              });
            },
          );
          return { result: { output } };
        } catch (error) {
          const shown = error instanceof SquadLeaderError;
          const detail = error instanceof Error ? error.message : UNKNOWN_ERROR;
          return { result: { error: { shown, message: detail } } };
        } finally {
          folder.leaders.delete(key);
        }
      });
    },
    leaderCancel: async (params) => {
      const { namespaceDir, id } = params as Record<string, string>;
      shared.folders.get(namespaceDir)?.leaders.get(id)?.controller.abort();
      return null;
    },
  };
}

function clientState(client: RustRpcClient): ClientState {
  const known = clients.get(client);
  if (known !== undefined) return known;
  const shared: ClientState = { folders: new Map(), closing: new Map() };
  clients.set(client, shared);
  for (const [method, handler] of Object.entries(reverse(shared))) {
    client.handle(`squad.${method}`, handler);
  }
  client.onNotification('squad.state', (params) => {
    const { namespaceDir, ...state } = params as FolderState & { namespaceDir: string };
    const folder = shared.folders.get(namespaceDir);
    if (folder !== undefined) applyState(folder, state);
  });
  client.onNotification('squad.live', (params) => {
    const { namespaceDir, message: live } = params as {
      namespaceDir: string;
      message: CompanySquadLiveMessage;
    };
    const folder = shared.folders.get(namespaceDir);
    if (folder !== undefined) publishLive(folder, live);
  });
  client.onResync(() => {
    for (const resend of [...shared.closing.values()]) resend();
    for (const [namespaceDir, folder] of shared.folders) resync(client, namespaceDir, folder);
  });
  return shared;
}

/**
 * At resync: Rust gets the work items' replica again and answers its state with the runs whose turn
 * is in flight. A live line whose turn ended while the pipe was down is cleared, and a leader run
 * Rust no longer waits for is stopped.
 */
function resync(client: RustRpcClient, namespaceDir: string, folder: Folder): void {
  const { replica, lost } = workItemsReplica(client, namespaceDir);
  client
    .call<(FolderState & { turns?: string[] }) | null>('squad.$nodeReplica', {
      namespaceDir,
      ...(replica ?? {}),
    })
    .then((answer) => {
      if (answer === null) return;
      const { turns, ...state } = answer;
      applyState(folder, state);
      const inTurn = new Set(turns ?? []);
      for (const leader of folder.leaders.values()) {
        if (!inTurn.has(leader.runId)) leader.controller.abort();
      }
      for (const runId of [...folder.live]) {
        if (inTurn.has(runId) || clients.get(client)?.folders.get(namespaceDir) !== folder)
          continue;
        publishLive(folder, {
          type: 'companySquadLive',
          workspacePath: folder.options.workspacePath,
          runId,
        });
      }
    })
    .catch((error: unknown) => {
      lost();
      console.warn(`[Pixel Agents] rust squad.$nodeReplica failed: ${message(error)}`);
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
    client.call<{ flushed?: boolean }>('squad.dispose', { namespaceDir }, null).then(
      (reply) => {
        if (done) return;
        done = true;
        shared.closing.delete(namespaceDir);
        if (reply?.flushed === false) {
          console.warn('[Pixel Agents] rust squad: the last save of a closed folder failed');
        }
        answered();
      },
      (error: unknown) => {
        if (done || isTransport(error)) return;
        done = true;
        shared.closing.delete(namespaceDir);
        console.warn(`[Pixel Agents] rust squad.dispose failed: ${message(error)}`);
        answered();
      },
    );
  };
  shared.closing.set(namespaceDir, send);
  send();
  const waitMs = client.closeWaitMs > 0 ? client.closeWaitMs : CLOSE_WAIT_FALLBACK_MS;
  return new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => {
      const error = new Error('the squad is still being saved') as Error & {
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

/** The port over one Rust folder: reads from the mirror, commands as calls carrying the replica. */
function port(client: RustRpcClient, namespaceDir: string, folder: Folder): SquadServicePort {
  const call = async <T>(member: string, command: unknown): Promise<T> => {
    const { replica, lost } = workItemsReplica(client, namespaceDir);
    try {
      // The answer carries the state the command left, so a read right after it is exact.
      const answer = await client.call<{ result: T; state: FolderState }>(
        `squad.${member}`,
        { namespaceDir, args: [command], ...(replica === undefined ? {} : { replica }) },
        null,
      );
      applyState(folder, answer.state);
      return answer.result;
    } catch (error) {
      lost();
      throw error;
    }
  };
  const state = (): FolderState => {
    if (folder.state === undefined) throw new Error('the squad is not loaded');
    return folder.state;
  };
  return {
    snapshot: () => state().message,
    isCompactProposal: (proposalId) =>
      folder.state?.message.runs.some(
        (run) => run.compact === true && (run.proposalIds ?? []).includes(proposalId),
      ) ?? false,
    request: (command) => call('request', command),
    approve: (command) => call('approve', command),
    dismiss: (command) => call('dismiss', command),
    retry: (command) => call('retry', command),
    cancel: (command) => call('cancel', command),
    remove: (command) => call('remove', command),
    reply: (command) => call('reply', command),
    close: (command) => call('close', command),
  };
}

/**
 * The stub of `startSquad` (Giao of task 3.8): the folder's squad lives in Rust; Node keeps the
 * leader runner. The folder's work items must be served by Rust too (the squad reaches them there).
 */
function startRustSquad(
  client: RustRpcClient,
): (options: SquadWiringOptions) => Promise<SquadWiring> {
  return async (options) => {
    const shared = clientState(client);
    const { namespaceDir } = options;
    if (shared.folders.has(namespaceDir)) {
      throw new CompanyError('squad_already_open', 'Đội của thư mục này đang mở.');
    }
    const folder: Folder = {
      options,
      state: undefined,
      leaders: new Map(),
      answers: new Map(),
      live: new Set(),
    };
    shared.folders.set(namespaceDir, folder);
    const { replica, lost } = workItemsReplica(client, namespaceDir);
    const waitMs = (client.closeWaitMs > 0 ? client.closeWaitMs : CLOSE_WAIT_FALLBACK_MS) * 2;
    try {
      const state = await client.call<FolderState>(
        'squad.start',
        {
          namespaceDir,
          workspacePath: options.workspacePath,
          herdr: options.herdr !== undefined,
          ...(replica === undefined ? {} : { replica }),
        },
        waitMs + START_MARGIN_MS,
      );
      applyState(folder, state);
    } catch (error) {
      lost();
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
        // Turns in flight are not saved, as Node's dispose aborts them.
        for (const leader of folder.leaders.values()) leader.controller.abort();
        return closeFolder(client, shared, namespaceDir);
      },
    };
  };
}

export const rustSquad:
  ((client: RustRpcClient) => (options: SquadWiringOptions) => Promise<SquadWiring>) | undefined =
  startRustSquad;
