/**
 * Slice 7, projects (task 3.6, token `projects`, design §12b.3, §12b.4.7): the Rust stub factory.
 * Rust owns projects.json and project-settings.json, reads the tree (activity.db, git, herdr) and
 * answers the `project*` family; Node keeps the sockets, the privilege decision and the company.
 *
 * F: each privileged request gets a call id and `projects.handle` is admitted at once; Rust's
 * replies come back as the lossless `projects.reply {callId, index, message}` and go out through
 * the socket's own `send` in index order, each once; a last frame `{final: true}` without a
 * message ends the request. At every resync a handle the pipe lost is sent again (Rust runs a
 * call id once) and `projects.status` reads back what Rust
 * answered meanwhile, page by page from the next undelivered index; a request Rust no longer
 * knows gets the type's generic failure. Nothing is concluded about a handle still in flight.
 * Unprivileged sockets are refused here, by Node's own handler, before anything is sent.
 *
 * RR (design §12b.2): the open folders, the board agents (the fields the tree reads) and the
 * native → board session pairs of every open folder. Version issued at each read
 * (one counter per Node process); carried by every call to Rust when it changed since the last
 * one sent, by every reverse-call answer, and sent alone at attach and at every resync.
 *
 * B: `openChat`, `reopenBoardChat` and `sendBoardPrompt` run on the folder's coordinator, and
 * `folderSettings`/`applySettings` on its work items; each changing call carries Rust's key and
 * runs once per key (a call Rust sends again after a pipe drop gets the first run's result).
 *
 * What lives where: requests per socket (forgotten when it closes); the replica, the keyed answers
 * and the stub itself per Node generation (one per client, `rustSlice`).
 */
import { randomUUID } from 'node:crypto';

import type { ProjectTreeNode, ServerMessage, SquadSettings } from '../../../core/src/messages.js';
import { LibraryUserError } from '../library/libraryError.js';
import {
  handleProjectMessage,
  PROJECT_REQUEST_TYPES,
  type ProjectCommandContext,
  projectRequestFailure,
} from '../projects/handler.js';
import { createProjectSessionRuntime } from '../projects/newSessionRuntime.js';
import type { ProjectRuntime, ProjectRuntimeInput } from '../projects/projectRuntime.js';
import type { ProjectStore } from '../projects/projectStore.js';
import type { AgentState } from '../types.js';
import { type RustRpcClient, RustRpcError } from './rpcClient.js';
import type { MessageFamily } from './slices.js';

/**
 * The project runtime `cli.ts` wires (design §12b.4.7): Node's `ProjectRuntime` structurally, or
 * the Rust stub, which has no `store` (no `ProjectStore` is built in Node when `projects` is
 * listed, TC-CONF-PROJ-OWNER-01) and reads the session tree through `sessionNodes`.
 */
export interface ProjectRuntimePort {
  readonly store?: ProjectStore;
  readonly services: ProjectRuntime['services'];
  readonly prepareWorktree: ProjectRuntime['prepareWorktree'];
  refreshSettings(): Promise<void>;
  warm(): Promise<void>;
  boardSessionFor(nativeSessionId: string): string | undefined;
  /** The tree's session nodes without its git scan (`board status`); absent = built by the caller. */
  sessionNodes?(): Promise<readonly ProjectTreeNode[]>;
}

/** What Rust asks Node for: the open folders and the live agents. */
export interface ProjectsNodeSide {
  readonly company: ProjectRuntimeInput['company'];
  agents(): Iterable<AgentState>;
}

export interface ProjectsSeam extends MessageFamily<ProjectCommandContext> {
  runtime(node: ProjectsNodeSide): ProjectRuntimePort;
}

/** The fields of a board agent the tree reads (`sessionsForCheckout` in `projectTree.ts`). */
interface AgentReplica {
  readonly sessionId: string;
  readonly projectDir: string;
  readonly isWaiting: boolean;
  readonly permissionSent: boolean;
  readonly activeToolNames: readonly string[];
  readonly agentName?: string;
  readonly teamName?: string;
}

interface ReplicaBody {
  readonly folders: readonly { readonly path: string; readonly open: boolean }[];
  readonly agents: readonly AgentReplica[];
  /** [native session id, board session id], open folders in order, sessions in state order. */
  readonly natives: readonly (readonly [string, string])[];
  /** This Node process: a session stop never kills it (`selfPid` of `sessionStop.ts`). */
  readonly nodePid: number;
}

type Replica = ReplicaBody & { readonly version: number };

/** One reply of a request; the final frame carries no message (the request answered all). */
interface Frame {
  readonly callId: string;
  readonly index: number;
  readonly message?: ServerMessage;
  readonly final: boolean;
}

interface Call {
  readonly callId: string;
  readonly socketId: string;
  readonly requestId: string;
  readonly msg: Record<string, unknown>;
  /** The `projects.handle` call: in flight, admitted by Rust, or lost with the pipe. */
  handle: 'pending' | 'answered' | 'lost';
  next: number;
  readonly early: Map<number, Frame>;
}

interface Status {
  readonly calls: readonly {
    readonly callId: string;
    readonly state: 'running' | 'done' | 'unknown';
    readonly replies?: readonly Frame[];
    readonly more?: boolean;
  }[];
}

/** A call to Rust sent again after a pipe drop, under the same id, until it is answered. */
interface Resent {
  readonly method: string;
  readonly params: Record<string, unknown>;
  readonly resolve: (value: unknown) => void;
  readonly reject: (error: unknown) => void;
  lost: boolean;
}

const FALLBACK_REQUEST_ID = '00000000-0000-4000-8000-000000000000';
/**
 * How long a settled reverse-call answer is kept: past Rust's longest resend window
 * (`SESSION_CALL`, 15 min in service.rs), so a resend never runs twice.
 */
const ANSWER_TTL_MS = 20 * 60_000;
/**
 * At most this many keyed answers (well past Rust's own 256): the oldest settled go first, a
 * running one never does (Rust may still ask for it).
 */
const ANSWERS_KEPT = 1024;
/**
 * The largest request sent to Rust, as UTF-8 JSON: the pipe frame limit is 16 MiB in bytes; the
 * rest is room for the call id, socket id, replica and envelope. A bigger request gets its generic
 * failure here; a whole frame still past the limit is refused by the client (`frame_too_large`),
 * which fails the request too, never a resend.
 */
const MAX_REQUEST_BYTES = 15 * 1024 * 1024;

/** One counter per Node process, never reset (design §12b.2 RR item 1). */
let replicaVersion = 0;

function isFrame(params: unknown): params is Frame {
  const value = params as Partial<Frame> | null;
  if (typeof value?.callId !== 'string' || typeof value.index !== 'number') return false;
  if (value.final === true) return value.message === undefined;
  return value.final === false && typeof value.message === 'object' && value.message !== null;
}

function lostWithPipe(error: unknown): boolean {
  return error instanceof RustRpcError && error.code === 'disconnected';
}

function readReplica(node: ProjectsNodeSide): ReplicaBody {
  const entries = node.company.entries();
  const natives: [string, string][] = [];
  for (const entry of entries) {
    if (!entry.open) continue;
    const pairs = node.company.servicesFor(entry.path)?.coordinator.nativeSessions?.() ?? [];
    for (const [nativeSessionId, sessionId] of pairs) natives.push([nativeSessionId, sessionId]);
  }
  return {
    folders: entries.map((entry) => ({ path: entry.path, open: entry.open })),
    agents: [...node.agents()].map((agent) => ({
      sessionId: agent.sessionId,
      projectDir: agent.projectDir,
      isWaiting: agent.isWaiting,
      permissionSent: agent.permissionSent,
      activeToolNames: [...agent.activeToolNames.values()],
      ...(agent.agentName === undefined ? {} : { agentName: agent.agentName }),
      ...(agent.teamName === undefined ? {} : { teamName: agent.teamName }),
    })),
    natives,
    nodePid: process.pid,
  };
}

/** Node's own lookup (`projectRuntime.ts`), for callers that still ask Node synchronously. */
function boardSessionForNode(node: ProjectsNodeSide, nativeSessionId: string): string | undefined {
  for (const entry of node.company.entries()) {
    if (!entry.open) continue;
    const found = node.company
      .servicesFor(entry.path)
      ?.coordinator.sessionForNative?.(nativeSessionId);
    if (found !== null && found !== undefined) return found;
  }
  return undefined;
}

/** Built once per client (`rustSlice`). */
export const rustProjects: ((client: RustRpcClient) => ProjectsSeam) | undefined = (client) => {
  const calls = new Map<string, Call>();
  const sockets = new Map<string, (message: ServerMessage) => void>();
  /** Socket closes the pipe lost: void, sent again at the next resync. */
  const unsentClosed = new Set<string>();
  const resent = new Map<string, Resent>();
  /** Keyed reverse calls: running, or settled (then also in `settledAt`, oldest first). */
  const answers = new Map<string, Promise<unknown>>();
  const settledAt = new Map<string, number>();
  let node: ProjectsNodeSide | null = null;
  /** The replica body last carried to Rust, as JSON; null = send it with the next call. */
  let lastSent: string | null = null;

  /** A fresh replica, or null before `runtime` named the Node side. */
  const fresh = (): Replica | null => {
    if (node === null) return null;
    const body = readReplica(node);
    const replica = { version: ++replicaVersion, ...body };
    lastSent = JSON.stringify(body);
    return replica;
  };
  /** The replica when it changed since the last one carried (design §12b.2 RR item 3). */
  const carried = (): { replica?: Replica } => {
    if (node === null) return {};
    const body = readReplica(node);
    const text = JSON.stringify(body);
    if (text === lastSent) return {};
    lastSent = text;
    return { replica: { version: ++replicaVersion, ...body } };
  };
  /** A call that carried a replica failed: the next one carries it again. */
  const carryFailed = (sent: { replica?: Replica }): void => {
    if (sent.replica !== undefined) lastSent = null;
  };
  const pushReplica = (): void => {
    const replica = fresh();
    if (replica === null) return;
    client.call('projects.$nodeReplica', replica).catch(() => {
      lastSent = null;
    });
  };

  const send = (call: Call, message: ServerMessage): void => {
    const to = sockets.get(call.socketId);
    if (to === undefined) return;
    try {
      to(message);
    } catch (error) {
      console.warn(`[Pixel Agents] project reply failed: ${(error as Error).message}`);
    }
  };
  const deliver = (call: Call, frame: Frame): void => {
    if (frame.index < call.next) return;
    call.early.set(frame.index, frame);
    for (let ready = call.early.get(call.next); ready; ready = call.early.get(call.next)) {
      call.early.delete(call.next);
      call.next += 1;
      if (ready.final) {
        calls.delete(call.callId);
        return;
      }
      if (ready.message !== undefined) send(call, ready.message);
    }
  };
  /** The one generic failure a request gets when Rust cannot answer it (design §12b.2). */
  const fail = (call: Call): void => {
    if (calls.get(call.callId) !== call) return;
    calls.delete(call.callId);
    send(call, projectRequestFailure(call.msg, call.requestId));
  };
  /** Reads back what Rust answered past what each call delivered; a page with more asks again. */
  const readStatus = (admitted: readonly Call[]): void => {
    if (admitted.length === 0) return;
    const asked = admitted.map((call) => ({ callId: call.callId, from: call.next }));
    client.call<Status>('projects.status', { calls: asked }).then(
      (status) => {
        const more: Call[] = [];
        for (const entry of status.calls) {
          const call = calls.get(entry.callId);
          if (call === undefined) continue;
          if (entry.state === 'unknown') {
            fail(call);
            continue;
          }
          for (const frame of entry.replies ?? []) deliver(call, frame);
          if (entry.more === true && calls.get(call.callId) === call) more.push(call);
        }
        readStatus(more);
      },
      // Lost again: the next resync asks again.
      () => undefined,
    );
  };
  const admit = (call: Call, again = false): void => {
    call.handle = 'pending';
    const sent = carried();
    const params = { callId: call.callId, socketId: call.socketId, msg: call.msg, ...sent };
    // No deadline: a handle in flight is never concluded about; only a lost pipe fails it.
    client.call('projects.handle', params, null).then(
      () => {
        if (call.handle !== 'pending') return;
        call.handle = 'answered';
        // Sent again after the pipe lost it: Rust may have run it already, and what it sent while
        // the pipe was down comes back only through projects.status.
        if (again) readStatus([call]);
      },
      (error: unknown) => {
        carryFailed(sent);
        if (calls.get(call.callId) !== call) return;
        // Lost with the pipe: Rust may or may not have it; the resync sends it again.
        if (lostWithPipe(error)) call.handle = 'lost';
        else fail(call);
      },
    );
  };
  const closeSocket = (socketId: string): void => {
    client.call('projects.socketClosed', { socketId }).then(
      () => unsentClosed.delete(socketId),
      () => unsentClosed.add(socketId),
    );
  };

  /** Sends a call that must not be lost with the pipe: again at each resync, same id, until answered. */
  const sendResent = (callId: string, entry: Resent): void => {
    entry.lost = false;
    const sent = carried();
    client.call(`projects.${entry.method}`, { ...entry.params, callId, ...sent }, null).then(
      (value) => {
        resent.delete(callId);
        entry.resolve(value);
      },
      (error: unknown) => {
        carryFailed(sent);
        if (lostWithPipe(error)) {
          entry.lost = true;
          return;
        }
        resent.delete(callId);
        entry.reject(error);
      },
    );
  };
  const callResent = (method: string, params: Record<string, unknown>): Promise<unknown> =>
    new Promise((resolve, reject) => {
      const callId = randomUUID();
      const entry: Resent = { method, params, resolve, reject, lost: false };
      resent.set(callId, entry);
      sendResent(callId, entry);
    });
  /** A plain call to Rust that carries the replica. */
  const callCarrying = async <T>(method: string): Promise<T> => {
    const sent = carried();
    try {
      return await client.call<T>(`projects.${method}`, sent, null);
    } catch (error) {
      carryFailed(sent);
      throw error;
    }
  };

  /** Runs a reverse call once per key; a call Rust sends again joins or reads the first run. */
  const once = (key: unknown, run: () => Promise<unknown>): Promise<unknown> => {
    if (typeof key !== 'string') return run();
    const known = answers.get(key);
    if (known !== undefined) return known;
    const answer = run();
    const settled = (): void => {
      settledAt.set(key, Date.now());
    };
    answer.then(settled, settled);
    answers.set(key, answer);
    // Oldest settled first; a running answer is never in `settledAt`, so never let go.
    const now = Date.now();
    for (const [old, at] of settledAt) {
      if (now - at <= ANSWER_TTL_MS && answers.size <= ANSWERS_KEPT) break;
      settledAt.delete(old);
      answers.delete(old);
    }
    return answer;
  };
  /** A reverse call's answer with the replica read after it (design §12b.2 RR item 2). */
  const withReplica = async (run: () => Promise<unknown>): Promise<unknown> => {
    const result = await run();
    return { result: result ?? null, replica: fresh() };
  };
  const nodeSide = (): ProjectsNodeSide => {
    if (node === null) throw new LibraryUserError('Chức năng chưa được kết nối.');
    return node;
  };
  const sessions = (): ReturnType<typeof createProjectSessionRuntime> => {
    const side = nodeSide();
    return createProjectSessionRuntime({
      coordinatorFor: async (folder) => (await side.company.ensure(folder)).coordinator,
      boardFolders: () => side.company.entries().map((entry) => entry.path),
      // The chat calls below reach only the coordinators; the rest runs in Rust.
      herdr: {
        startAgent: () => Promise.reject(new Error('projects: herdr runs in Rust')),
        startCli: () => Promise.reject(new Error('projects: herdr runs in Rust')),
        snapshot: () => ({ agents: [], sleeping: [] }) as never,
      },
      runProcess: () => Promise.reject(new Error('projects: processes run in Rust')),
      effectiveSettings: () => Promise.reject(new Error('projects: settings run in Rust')),
    });
  };
  const text = (params: unknown, key: string): string => {
    const value = (params as Record<string, unknown> | null)?.[key];
    return typeof value === 'string' ? value : '';
  };
  const key = (params: unknown): unknown => (params as Record<string, unknown> | null)?.key;

  client.handle('projects.openChat', (params) =>
    once(key(params), () =>
      withReplica(() =>
        sessions().openChat({
          folder: text(params, 'folder'),
          cwd: text(params, 'cwd'),
          prompt: text(params, 'prompt'),
        }),
      ),
    ),
  );
  client.handle('projects.reopenBoardChat', (params) =>
    once(key(params), () =>
      withReplica(async () => {
        const reopen = sessions().reopenBoardChat;
        if (reopen === undefined) return null;
        return (
          (await reopen({
            nativeSessionId: text(params, 'nativeSessionId'),
            cwd: text(params, 'cwd'),
            prompt: text(params, 'prompt'),
          })) ?? null
        );
      }),
    ),
  );
  client.handle('projects.sendBoardPrompt', (params) =>
    once(key(params), () =>
      withReplica(async () => {
        const sessionId = text(params, 'sessionId');
        const services = nodeSide().company.servicesHolding(sessionId);
        if (services === null) throw new LibraryUserError('Phiên này không còn trên board.');
        await services.coordinator.submitPrompt({
          requestId: randomUUID(),
          text: text(params, 'text'),
          targetSessionId: sessionId,
          delivery: 'prompt',
        });
        return null;
      }),
    ),
  );
  client.handle('projects.folderSettings', async () => {
    const side = nodeSide();
    return side.company.entries().flatMap((entry) => {
      if (!entry.open) return [];
      const service = side.company.servicesFor(entry.path)?.workItems;
      return service === undefined
        ? []
        : [{ folder: entry.path, settings: service.currentSettings() }];
    });
  });
  client.handle('projects.applySettings', (params) =>
    once(key(params), async () => {
      const folder = text(params, 'folder');
      const settings = (params as { settings?: SquadSettings } | null)?.settings;
      const service = nodeSide().company.servicesFor(folder)?.workItems;
      if (service === undefined || settings === undefined) return null;
      await service.setSettings({ requestId: text(params, 'key') || randomUUID(), settings });
      return null;
    }),
  );

  client.onNotification('projects.reply', (params) => {
    if (!isFrame(params)) return;
    const call = calls.get(params.callId);
    if (call !== undefined) deliver(call, params);
  });
  client.onNotification('projects.log', (params) => {
    const { level, message } = (params ?? {}) as { level?: string; message?: string };
    if (typeof message !== 'string') return;
    if (level === 'warn' || level === 'error') console.warn(message);
    else console.log(message);
  });
  client.onResync(() => {
    pushReplica();
    for (const socketId of [...unsentClosed]) closeSocket(socketId);
    for (const [callId, entry] of resent) if (entry.lost) sendResent(callId, entry);
    const admitted: Call[] = [];
    for (const call of calls.values()) {
      if (call.handle === 'lost') admit(call, true);
      else if (call.handle === 'answered') admitted.push(call);
    }
    readStatus(admitted);
  });

  const port: ProjectRuntimePort = {
    // Node's project services run in Rust; nothing in Node reads these when `projects` is listed.
    services: {},
    prepareWorktree: async (args) => {
      await callResent('prepareWorktree', {
        folder: args.folder,
        repo: args.repo,
        worktree: args.worktree,
      });
    },
    refreshSettings: async () => {
      await callResent('refreshSettings', {});
    },
    warm: async () => {
      await callCarrying('warm');
    },
    boardSessionFor: (nativeSessionId) =>
      node === null ? undefined : boardSessionForNode(node, nativeSessionId),
    sessionNodes: async () =>
      (await callCarrying<{ nodes: readonly ProjectTreeNode[] }>('sessionNodes')).nodes,
  };

  return {
    handle(msg, sendTo, context) {
      // Refusals stay in Node: its own handler answers them before anything reaches Rust.
      if (!context.privileged) return handleProjectMessage(msg, sendTo, { privileged: false });
      if (typeof msg.type !== 'string' || PROJECT_REQUEST_TYPES[msg.type] !== true) return false;
      const requestId = typeof msg.requestId === 'string' ? msg.requestId : FALLBACK_REQUEST_ID;
      if (Buffer.byteLength(JSON.stringify(msg), 'utf8') > MAX_REQUEST_BYTES) {
        sendTo(projectRequestFailure(msg, requestId));
        return true;
      }
      sockets.set(context.socketId, sendTo);
      const call: Call = {
        callId: randomUUID(),
        socketId: context.socketId,
        requestId,
        msg,
        handle: 'pending',
        next: 0,
        early: new Map(),
      };
      calls.set(call.callId, call);
      admit(call);
      return true;
    },
    socketClosed(socketId) {
      if (!sockets.delete(socketId)) return;
      for (const call of [...calls.values()])
        if (call.socketId === socketId) calls.delete(call.callId);
      closeSocket(socketId);
    },
    runtime(side) {
      node = side;
      pushReplica();
      return port;
    },
  };
};
