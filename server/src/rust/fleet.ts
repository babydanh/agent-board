/**
 * Slice 6, fleet (task 3.5b, token `fleet`, design §12b.3): the Rust stub factory. An F family plus
 * the agent-route counts, the board's one cloud control and the local git guard.
 *
 * F: Node keeps the socket, the privilege decision and the synchronous claim; each request gets a
 * call id and `fleet.handle` is admitted at once. Rust's replies come back as the lossless
 * `fleet.reply {callId, socketId, index, message, final}` and go out through the socket's own
 * `send` in index order, each once. At every resync a handle the pipe lost is sent again (Rust runs
 * a call id once) and `fleet.status` returns what Rust answered for the admitted ones (a re-sent
 * one too, once Rust admits it again), page by page from the next undelivered index, so a reply
 * lost with the pipe is delivered late, never dropped; a request Rust no longer knows gets the
 * generic error. Nothing is concluded about a handle still in flight: it has no deadline.
 *
 * What lives where: the requests are per socket (forgotten when it closes); the replica of the
 * local guard report and the stub itself are per Node generation (one per client, `rustSlice`).
 */
import { randomUUID } from 'node:crypto';

import type { GitGuardReport, ServerMessage } from '../../../core/src/messages.js';
import type { FleetBranchAnalysisSnapshot } from '../fleet/branchAnalysis.js';
import { CloudControlError } from '../fleet/cloudControl.js';
import { FLEET_REASON_COMMAND_FAILED, FLEET_REASON_READ_ONLY } from '../fleet/constants.js';
import type { FleetCommandContext } from '../fleet/handler.js';
import type { FleetHubResponse } from '../fleet/hubClient.js';
import { localGuardRoots } from '../fleet/localGuard.js';
import type { GitRunner } from '../ledger/git.js';
import { type RustRpcClient, RustRpcError } from './rpcClient.js';
import type { MessageFamily } from './slices.js';
import type { PtySessionManagerPort } from './terminal.js';

/** The board's cloud control: `CloudControl` in Node, the Rust host's when `fleet` is listed. */
export interface CloudControlPort {
  openTerminal(
    ptyManager: PtySessionManagerPort,
    machine: string,
    session: string,
  ): Promise<number>;
  createTask(
    machine: string,
    repo: unknown,
    slug: string,
    prompt: string,
    engine?: unknown,
  ): Promise<string>;
  cleanTask(machine: string, slug: string, pushFirst?: boolean): Promise<void>;
  uploadImage(machine: string, fileName: string, dataBase64: string): Promise<string>;
  restartSession(machine: string, slug: string): Promise<void>;
  deleteLavish(machine: string, key: string): Promise<void>;
  openLavish(machine: string, key: string): Promise<string>;
  dispose(): void;
  readDiff(machine: string, repoPath: string): Promise<{ text: string; truncated: boolean }>;
  readHistory(machine: string, session: string): Promise<{ text: string; truncated: boolean }>;
  gitRunner(machine: string): Promise<GitRunner>;
  sendDiffComment(
    machine: string,
    session: string,
    comment: {
      readonly file: string;
      readonly line: number;
      readonly snippet: string;
      readonly content: string;
    },
  ): Promise<void>;
  peekAsking(machine: string, sessions: readonly string[]): Promise<Map<string, string>>;
  peekPrompts(machine: string): Promise<Map<string, string[]>>;
  readRunningTmux(): Promise<FleetHubResponse>;
  wakeMachine(machine: string): Promise<void>;
}

/** The local git guard (`LocalGuardScanner`'s public face). */
export interface LocalGuardScannerPort {
  start(): void;
  stop(): void;
  snapshot(): GitGuardReport | null;
}

export interface FleetSeam extends MessageFamily<FleetCommandContext> {
  guardRiskCounts(): Promise<{ red: number; yellow: number }>;
  branchCollisions(): Promise<FleetBranchAnalysisSnapshot>;
  cloud(): CloudControlPort;
  localGuard(): GitGuardReport | null;
  /** The local guard scanner, run by the Rust host (design §12b.4.6). */
  localGuardScanner(scriptPath: string, roots?: readonly string[]): LocalGuardScannerPort;
}

const FLEET_TYPES = new Set([
  'fleetRequest',
  'fleetTerminalOpen',
  'fleetTaskCreate',
  'fleetTaskClean',
  'fleetMachineWake',
  'fleetLavishOpen',
  'fleetLavishDelete',
  'fleetSessionRestart',
  'fleetDiffRequest',
  'fleetHistoryRequest',
  'fleetCloudCommentSend',
  'fleetBranchAction',
  'fleetCommandQueue',
  'fleetCommandHistoryRequest',
  'fleetCleanupPlanRequest',
  'fleetCleanupStart',
]);
const FALLBACK_REQUEST_ID = '00000000-0000-4000-8000-000000000000';
const EMPTY_ANALYSIS: FleetBranchAnalysisSnapshot = {
  analyses: [],
  pending: false,
  pairs: 0,
  conflicts: 0,
};

interface Frame {
  readonly callId: string;
  readonly index: number;
  readonly message: ServerMessage;
  readonly final: boolean;
}

interface Call {
  readonly callId: string;
  readonly socketId: string;
  readonly requestId: string;
  readonly params: Record<string, unknown>;
  /** The `fleet.handle` call: in flight, admitted by Rust, or lost with the pipe. */
  handle: 'pending' | 'answered' | 'lost';
  next: number;
  readonly early: Map<number, Frame>;
}

interface Status {
  readonly calls: readonly {
    readonly callId: string;
    readonly state: 'running' | 'done' | 'unknown';
    readonly replies?: readonly Frame[];
    /** More replies past this page: asked for at once. */
    readonly more?: boolean;
  }[];
}

function isFrame(params: unknown): params is Frame {
  const value = params as Partial<Frame> | null;
  return (
    typeof value?.callId === 'string' &&
    typeof value.index === 'number' &&
    typeof value.message === 'object' &&
    value.message !== null &&
    typeof value.final === 'boolean'
  );
}

function commandFailed(requestId: string): ServerMessage {
  return {
    type: 'fleetCommandResult',
    requestId,
    ok: false,
    code: 'failed',
    reason: FLEET_REASON_COMMAND_FAILED,
  };
}

function countRisks(report: GitGuardReport | null): { red: number; yellow: number } {
  const counts = { red: 0, yellow: 0 };
  for (const risk of report?.risks ?? []) counts[risk.level] += 1;
  return counts;
}

/** Built once per client (`rustSlice`). */
export const rustFleet: ((client: RustRpcClient) => FleetSeam) | undefined = (client) => {
  const calls = new Map<string, Call>();
  const sockets = new Map<string, (message: ServerMessage) => void>();
  /** Socket closes the pipe lost: void, sent again at the next resync. */
  const unsentClosed = new Set<string>();
  let guardReport: GitGuardReport | null = null;
  let guardStart: Record<string, unknown> | null = null;
  /** A guard stop the pipe lost: void, sent again at the next resync. */
  let guardStopUnsent = false;

  client.registerErrors({
    CloudControlError: (message, code) =>
      new CloudControlError(
        code === 'bad_input' || code === 'no_machine' ? code : 'failed',
        message,
      ),
  });

  const deliver = (call: Call, frame: Frame): void => {
    if (frame.index < call.next) return;
    call.early.set(frame.index, frame);
    for (let ready = call.early.get(call.next); ready; ready = call.early.get(call.next)) {
      call.early.delete(call.next);
      call.next += 1;
      if (ready.final) calls.delete(call.callId);
      send(call, ready.message);
      if (ready.final) return;
    }
  };
  const send = (call: Call, message: ServerMessage): void => {
    const to = sockets.get(call.socketId);
    if (to === undefined) return;
    try {
      to(message);
    } catch (error) {
      console.warn(`[Pixel Agents] fleet reply failed: ${(error as Error).message}`);
    }
  };
  /** The one generic error a request gets when Rust cannot answer it (design §12b.2). */
  const fail = (call: Call): void => {
    if (calls.get(call.callId) !== call) return;
    calls.delete(call.callId);
    send(call, commandFailed(call.requestId));
  };
  /** Reads back what Rust answered past what each call delivered; a page with more asks again. */
  const readStatus = (admitted: readonly Call[]): void => {
    if (admitted.length === 0) return;
    const asked = admitted.map((call) => ({ callId: call.callId, from: call.next }));
    client.call<Status>('fleet.status', { calls: asked }).then(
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
  const admit = (call: Call, resent = false): void => {
    call.handle = 'pending';
    // No deadline: a handle in flight is never concluded about; only a lost pipe fails it.
    client.call('fleet.handle', call.params, null).then(
      () => {
        if (call.handle !== 'pending') return;
        call.handle = 'answered';
        // Sent again after the pipe lost it: Rust may have run it already, and what it sent while
        // the pipe was down comes back only through fleet.status.
        if (resent) readStatus([call]);
      },
      (error: unknown) => {
        if (calls.get(call.callId) !== call) return;
        // Lost with the pipe: Rust may or may not have it; the resync sends it again.
        if (error instanceof RustRpcError && error.code === 'disconnected') call.handle = 'lost';
        else fail(call);
      },
    );
  };
  const closeSocket = (socketId: string): void => {
    client.call('fleet.socketClosed', { socketId }).then(
      () => unsentClosed.delete(socketId),
      () => unsentClosed.add(socketId),
    );
  };
  const stopGuard = (): void => {
    guardStopUnsent = true;
    client.call('fleet.localGuardStop').then(
      () => {
        if (guardStart === null) guardStopUnsent = false;
      },
      () => undefined,
    );
  };
  const startGuard = (): void => {
    if (guardStart === null) {
      if (guardStopUnsent) stopGuard();
      return;
    }
    guardStopUnsent = false;
    client.call<{ report: GitGuardReport | null }>('fleet.localGuardStart', guardStart).then(
      (answer) => {
        if (guardStart !== null && answer?.report) guardReport = answer.report;
      },
      () => undefined,
    );
  };

  client.onNotification('fleet.reply', (params) => {
    if (!isFrame(params)) return;
    const call = calls.get(params.callId);
    if (call !== undefined) deliver(call, params);
  });
  client.onNotification('fleet.localGuard', (params) => {
    const report = (params as { report?: GitGuardReport } | null)?.report;
    if (guardStart !== null && report) guardReport = report;
  });
  client.onResync(() => {
    for (const socketId of [...unsentClosed]) closeSocket(socketId);
    startGuard();
    const admitted: Call[] = [];
    for (const call of calls.values()) {
      if (call.handle === 'lost') admit(call, true);
      else if (call.handle === 'answered') admitted.push(call);
    }
    readStatus(admitted);
  });

  const cloudCall = <T>(method: string, ...args: unknown[]): Promise<T> =>
    client.call<T>('fleet.cloud', { method, args }, null);
  const cloud: CloudControlPort = {
    openTerminal: (_ptyManager, machine, session) =>
      cloudCall<number>('openTerminal', machine, session),
    createTask: (machine, repo, slug, prompt, engine = 'claude') =>
      cloudCall<string>('createTask', machine, repo, slug, prompt, engine),
    cleanTask: (machine, slug, pushFirst = false) =>
      cloudCall<void>('cleanTask', machine, slug, pushFirst),
    uploadImage: (machine, fileName, dataBase64) =>
      cloudCall<string>('uploadImage', machine, fileName, dataBase64),
    restartSession: (machine, slug) => cloudCall<void>('restartSession', machine, slug),
    deleteLavish: (machine, key) => cloudCall<void>('deleteLavish', machine, key),
    openLavish: (machine, key) => cloudCall<string>('openLavish', machine, key),
    // Rust's forwards close with this Node's generation.
    dispose: () => undefined,
    readDiff: (machine, repoPath) => cloudCall('readDiff', machine, repoPath),
    readHistory: (machine, session) => cloudCall('readHistory', machine, session),
    gitRunner: async (machine) => {
      await cloudCall<null>('gitRunner', machine);
      return {
        run: (cwd, args, options) => cloudCall('gitRun', machine, cwd, args, options),
      };
    },
    sendDiffComment: (machine, session, comment) =>
      cloudCall<void>('sendDiffComment', machine, session, comment),
    peekAsking: async (machine, sessions) =>
      new Map(
        Object.entries(await cloudCall<Record<string, string>>('peekAsking', machine, sessions)),
      ),
    peekPrompts: async (machine) =>
      new Map(Object.entries(await cloudCall<Record<string, string[]>>('peekPrompts', machine))),
    readRunningTmux: () => cloudCall<FleetHubResponse>('readRunningTmux'),
    wakeMachine: (machine) => cloudCall<void>('wakeMachine', machine),
  };

  return {
    handle(msg, sendTo, context) {
      if (typeof msg.type !== 'string' || !FLEET_TYPES.has(msg.type)) return false;
      const requestId = typeof msg.requestId === 'string' ? msg.requestId : FALLBACK_REQUEST_ID;
      if (!context.privileged) {
        sendTo({
          type: 'fleetCommandResult',
          requestId,
          ok: false,
          code: 'forbidden',
          reason: FLEET_REASON_READ_ONLY,
        });
        return true;
      }
      sockets.set(context.socketId, sendTo);
      const callId = randomUUID();
      const call: Call = {
        callId,
        socketId: context.socketId,
        requestId,
        params: {
          callId,
          socketId: context.socketId,
          msg,
          terminal: context.ptyManager?.isAvailable() === true,
        },
        handle: 'pending',
        next: 0,
        early: new Map(),
      };
      calls.set(callId, call);
      admit(call);
      return true;
    },
    socketClosed(socketId) {
      if (!sockets.delete(socketId)) return;
      for (const call of [...calls.values()])
        if (call.socketId === socketId) calls.delete(call.callId);
      closeSocket(socketId);
    },
    // As in Node: the hub being away still leaves the local counts.
    guardRiskCounts: () =>
      client
        .call<{ red: number; yellow: number }>('fleet.guardRiskCounts')
        .catch(() => countRisks(guardReport)),
    branchCollisions: () =>
      client
        .call<FleetBranchAnalysisSnapshot>('fleet.branchCollisions', null, null)
        .catch(() => EMPTY_ANALYSIS),
    cloud: () => cloud,
    localGuard: () => guardReport,
    localGuardScanner: (scriptPath, roots = localGuardRoots()) => ({
      start() {
        if (guardStart !== null) return;
        guardStart = { scriptPath, roots: [...roots], node: process.execPath };
        startGuard();
      },
      stop() {
        if (guardStart === null) return;
        guardStart = null;
        stopGuard();
      },
      snapshot: () => guardReport,
    }),
  };
};
