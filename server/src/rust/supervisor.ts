/**
 * Slice 1, process supervisor (task 3.1(b), token `supervisor`, design §12b.4.1): the stub of
 * `CompanySupervisorPort` served by `pa-services/src/supervisor`.
 * Seam: `CompanyRuntimeDeps.createSupervisor` (`companyRuntime.ts`).
 *
 * One Rust supervisor per Node `CompanyRuntime` (each call of the returned factory mints a
 * `supervisorId` that every call carries), so closing one folder never touches another's runs.
 * `registerRun` builds its record here exactly as `ProcessSupervisor.registerRun` does and sends a
 * void call; `getRun` reads that local record; `notifyExit` updates it, then sends a void call
 * (Rust applies it in the call's synchronous part, so a pause already waiting sees it). `pause`,
 * `kill`, `verifyRunOwnership` and `dispose` are calls; a run's `ports` stay in Node and Rust
 * reaches them as `supervisor.port {supervisorId, runId, port, runEpoch, run?}`.
 *
 * Nothing a lost pipe drops is lost for good (design §12b.2): after each reconnect or
 * `rpc.resync` the stub sends again the `notifyExit`s that failed, then `registerRun` for every
 * live run (with the start time Rust recorded, so a reused pid is never adopted; Rust refuses a
 * run it already has), then a `dispose` Rust has not answered. `dispose` never rejects, as
 * Node's: when Rust stays unreachable it reports the runs blocked.
 */
import { randomUUID } from 'node:crypto';
import * as path from 'node:path';

import { CompanyError } from '../company/companyError.js';
import type { CompanySupervisorPort } from '../company/companyRuntime.js';
import {
  type OwnershipVerdict,
  PROCESS_SUPERVISOR_COMMAND_TIMEOUT_MS,
  PROCESS_SUPERVISOR_QUIESCE_TIMEOUT_MS,
  type RegisterRunInput,
  type ShutdownReport,
  type SupervisedRunPorts,
  type SupervisedRunRecord,
  type SupervisedRunState,
} from '../company/processSupervisor.js';
import { type RustRpcClient, RustRpcError } from './rpcClient.js';

/** RPC prefix and `PIXEL_AGENTS_RUST_SERVICES` token. */
export const SUPERVISOR_SERVICE = 'supervisor';

/** Slack over Node's own bounds, for the pipe, the OS probes and the port round trips. */
const DEADLINE_MARGIN_MS = 30_000;
/** Kill: an ownership probe, the PTY close in Node and the tree kill. */
const KILL_DEADLINE_MS = 2 * PROCESS_SUPERVISOR_COMMAND_TIMEOUT_MS + DEADLINE_MARGIN_MS;
const VERIFY_DEADLINE_MS = PROCESS_SUPERVISOR_COMMAND_TIMEOUT_MS + DEADLINE_MARGIN_MS;
/** How long a `dispose` that lost the pipe waits for the reconnect (backoff tops at 5 s). */
const DISPOSE_RECONNECT_WAIT_MS = 10_000;
/** Blocked code of a run whose dispose never reached Rust. */
const UNREACHABLE_CODE = 'supervisor_unreachable';

type PortName = 'persist' | 'shutdownBridge' | 'abort' | 'closePty' | 'isQuiescent';

interface PortRequest {
  supervisorId: string;
  runId: string;
  port: PortName;
  runEpoch: number;
  run?: SupervisedRunRecord;
}

/** What `registerRun` sends; kept while the run lives, to send it again after a reconnect. */
interface Registration {
  readonly runId: string;
  readonly sessionId: string;
  readonly runEpoch: number;
  readonly pid: number;
  readonly imageName: string;
  /** The caller's, else the one Rust recorded once it answered. */
  startTime: number | null;
  readonly ports: boolean;
}

type ExitDetail = { exitCode?: number; signal?: number; expected?: boolean };

/** A lost pipe or no peer: the call may be sent again once the pipe is back. */
function isTransportError(error: unknown): boolean {
  return (
    error instanceof RustRpcError &&
    (error.code === 'disconnected' || error.code === 'not_connected')
  );
}

function isAlreadyRegistered(error: unknown): boolean {
  return error instanceof CompanyError && error.code === 'company_run_already_registered';
}

/** A run's Node ports, kept while Rust may still call them. */
interface PortsEntry {
  readonly ports: SupervisedRunPorts;
  /** Calls in flight that may reach these ports. */
  holds: number;
  /** The run was released (`notifyExit`); drop the ports once nothing holds them. */
  released: boolean;
}

function transitioned(record: SupervisedRunRecord, state: SupervisedRunState): SupervisedRunRecord {
  return Object.freeze({
    ...record,
    state,
    updatedAt: new Date().toISOString(),
    blockedReason: null,
  });
}

class SupervisorStub implements CompanySupervisorPort {
  readonly id = randomUUID();
  private readonly runs = new Map<string, SupervisedRunRecord>();
  private readonly portsByRun = new Map<string, PortsEntry>();
  private readonly registrations = new Map<string, Registration>();
  /** `notifyExit`s the pipe lost, by run id. */
  private readonly lostExits = new Map<string, ExitDetail>();
  /** Resolved at the next resync; a dispose that lost the pipe waits on them. */
  private readonly resyncWaiters = new Set<() => void>();
  private disposing: Promise<ShutdownReport> | undefined;
  /** A dispose Rust has not answered: sent again at every resync until it is. */
  private disposePending: { shutdownGraceMs?: number } | undefined;
  private warned = false;

  constructor(
    private readonly client: RustRpcClient,
    private readonly stubs: Map<string, SupervisorStub>,
  ) {
    stubs.set(this.id, this);
    this.send('create', {});
  }

  registerRun(input: RegisterRunInput): SupervisedRunRecord {
    if (this.runs.has(input.runId)) {
      throw new CompanyError(
        'company_run_already_registered',
        `Run ${input.runId} is already supervised`,
      );
    }
    const now = new Date().toISOString();
    const record: SupervisedRunRecord = Object.freeze({
      runId: input.runId,
      sessionId: input.sessionId,
      runEpoch: input.runEpoch,
      state: 'starting',
      pid: input.pid,
      imageName: path.basename(input.imageName),
      startedAt: now,
      updatedAt: now,
      blockedReason: null,
      interrupted: false,
      interruptionReason: null,
    });
    this.runs.set(input.runId, record);
    if (input.ports)
      this.portsByRun.set(input.runId, { ports: input.ports, holds: 0, released: false });
    const registration: Registration = {
      runId: input.runId,
      sessionId: input.sessionId,
      runEpoch: input.runEpoch,
      pid: input.pid,
      imageName: input.imageName,
      startTime: input.startTime ?? null,
      ports: input.ports !== undefined,
    };
    this.registrations.set(input.runId, registration);
    this.sendRegistration(registration);
    return record;
  }

  notifyExit(
    runId: string,
    detail: { exitCode?: number; signal?: number; expected?: boolean } = {},
  ): SupervisedRunRecord | undefined {
    const record = this.runs.get(runId);
    if (record === undefined) return undefined;
    const reason =
      detail.signal !== undefined
        ? `signal ${detail.signal}`
        : `exit ${String(detail.exitCode ?? 'unknown')}`;
    const released: SupervisedRunRecord = Object.freeze({
      ...record,
      state: 'stopped',
      pid: null,
      updatedAt: new Date().toISOString(),
      interrupted: record.interrupted || detail.expected !== true,
      interruptionReason: record.interruptionReason ?? reason,
    });
    this.runs.delete(runId);
    this.registrations.delete(runId);
    const entry = this.portsByRun.get(runId);
    if (entry) {
      entry.released = true;
      this.dropIdlePorts(runId, entry);
    }
    this.sendExit(runId, detail);
    return released;
  }

  pause(
    runId: string,
    runEpoch: number,
    options: { quiesceTimeoutMs?: number } = {},
  ): Promise<SupervisedRunRecord> {
    this.mirrorTransition(runId, runEpoch, 'pausing');
    const deadline =
      (options.quiesceTimeoutMs ?? PROCESS_SUPERVISOR_QUIESCE_TIMEOUT_MS) + DEADLINE_MARGIN_MS;
    return this.recordCall(runId, 'pause', { runId, runEpoch, ...options }, deadline);
  }

  kill(runId: string, runEpoch: number): Promise<SupervisedRunRecord> {
    this.mirrorTransition(runId, runEpoch, 'stopping');
    return this.recordCall(runId, 'kill', { runId, runEpoch }, KILL_DEADLINE_MS);
  }

  getRun(runId: string): SupervisedRunRecord | undefined {
    return this.runs.get(runId);
  }

  verifyRunOwnership(runId: string, runEpoch: number): Promise<OwnershipVerdict> {
    return this.client.call<OwnershipVerdict>(
      `${SUPERVISOR_SERVICE}.verifyRunOwnership`,
      { supervisorId: this.id, runId, runEpoch },
      VERIFY_DEADLINE_MS,
    );
  }

  /**
   * Ends this supervisor's runs only. No deadline, as Node's has none. Never rejects, as Node's
   * never does: a pipe lost on the way is waited for once (at most
   * `DISPOSE_RECONNECT_WAIT_MS`) and the dispose sent again after the resync; when Rust still
   * cannot be reached the runs come back `blocked` (so the PTY helper is left alone) and the
   * dispose is sent again at every later resync. Idempotent like Node's once Rust answered.
   */
  dispose(options: { shutdownGraceMs?: number } = {}): Promise<ShutdownReport> {
    this.disposePending = options;
    this.disposing ??= this.settleDispose(options);
    return this.disposing;
  }

  /** Called after a reconnect or `rpc.resync`: sends again what the pipe may have dropped. */
  resync(): void {
    this.warned = false;
    // Exits first: a run id registered again after its exit was lost must end up registered.
    for (const [runId, detail] of [...this.lostExits]) {
      this.lostExits.delete(runId);
      this.sendExit(runId, detail);
    }
    for (const registration of this.registrations.values()) {
      // A run Rust killed has no process left to register.
      if (this.runs.get(registration.runId)?.pid !== null) this.sendRegistration(registration);
    }
    const waiters = [...this.resyncWaiters];
    this.resyncWaiters.clear();
    for (const wake of waiters) wake();
    // A dispose() in flight sends its own retry once woken.
    if (this.disposePending !== undefined && this.disposing === undefined) {
      this.callDispose(this.disposePending).then(
        () => this.disposed(),
        (error: unknown) => this.warn('dispose', error),
      );
    }
  }

  private async settleDispose(options: { shutdownGraceMs?: number }): Promise<ShutdownReport> {
    let failure: unknown;
    for (let attempt = 0; attempt < 2; attempt += 1) {
      if (attempt > 0 && !(await this.nextResync())) break;
      try {
        const report = await this.callDispose(options);
        this.disposed();
        return report;
      } catch (error) {
        failure = error;
        if (!isTransportError(error)) break;
      }
    }
    // Not answered: a later dispose() tries again; disposePending is re-sent at each resync.
    this.disposing = undefined;
    return this.unreachableReport(failure);
  }

  private callDispose(options: { shutdownGraceMs?: number }): Promise<ShutdownReport> {
    return this.client.call<ShutdownReport>(
      `${SUPERVISOR_SERVICE}.dispose`,
      { supervisorId: this.id, ...options },
      null,
    );
  }

  /** Rust answered a dispose: nothing of this supervisor is left to send. */
  private disposed(): void {
    this.disposePending = undefined;
    this.runs.clear();
    this.portsByRun.clear();
    this.registrations.clear();
    this.lostExits.clear();
    this.stubs.delete(this.id);
  }

  /** Resolves true at the next resync (now when the pipe is already up), false after the wait. */
  private nextResync(): Promise<boolean> {
    if (this.client.connected) return Promise.resolve(true);
    return new Promise((resolve) => {
      const wake = () => {
        clearTimeout(timer);
        resolve(true);
      };
      const timer = setTimeout(() => {
        this.resyncWaiters.delete(wake);
        resolve(false);
      }, DISPOSE_RECONNECT_WAIT_MS);
      timer.unref();
      this.resyncWaiters.add(wake);
    });
  }

  /** Node's report shape for runs Rust could not be asked to stop; they keep running. */
  private unreachableReport(failure: unknown): ShutdownReport {
    const reason = failure instanceof Error ? failure.message : String(failure);
    console.error(`[Pixel Agents] rust ${SUPERVISOR_SERVICE}.dispose failed: ${reason}`);
    return {
      role: 'owner',
      runsInspected: this.runs.size,
      terminated: [],
      blocked: [...this.runs.keys()].map((runId) => ({
        runId,
        code: UNREACHABLE_CODE,
        message: `The Rust supervisor could not be reached (${reason}); the run was left running and is stopped once the connection is back.`,
      })),
      skipped: [],
      handlesReleased: 0,
    };
  }

  private sendRegistration(registration: Registration): void {
    const { runId } = registration;
    this.client
      .call<{ startTime?: unknown } | null>(`${SUPERVISOR_SERVICE}.registerRun`, {
        supervisorId: this.id,
        ...registration,
      })
      .then(
        (answer) => {
          const startTime = answer?.startTime;
          if (registration.startTime === null && typeof startTime === 'number')
            registration.startTime = startTime;
        },
        (error: unknown) => {
          // Sent again after a reply the pipe lost: Rust already has the run.
          if (!isAlreadyRegistered(error)) this.warn(`registerRun ${runId}`, error);
        },
      );
  }

  private sendExit(runId: string, detail: ExitDetail): void {
    this.client
      .call(`${SUPERVISOR_SERVICE}.notifyExit`, { supervisorId: this.id, runId, ...detail })
      .catch((error: unknown) => {
        if (isTransportError(error)) this.lostExits.set(runId, detail);
        this.warn('notifyExit', error);
      });
  }

  /** The ports Rust asks for, or undefined once the run is gone. */
  portsOf(runId: string): SupervisedRunPorts | undefined {
    return this.portsByRun.get(runId)?.ports;
  }

  /** Node's synchronous transition, mirrored so `getRun` reads what Node's would. */
  private mirrorTransition(runId: string, runEpoch: number, state: SupervisedRunState): void {
    const record = this.runs.get(runId);
    if (record?.runEpoch === runEpoch) this.runs.set(runId, transitioned(record, state));
  }

  /** A call answering the run's record, which replaces the local one while the run is known. */
  private async recordCall(
    runId: string,
    method: 'pause' | 'kill',
    params: Record<string, unknown>,
    deadlineMs: number,
  ): Promise<SupervisedRunRecord> {
    const entry = this.portsByRun.get(runId);
    if (entry) entry.holds += 1;
    try {
      const record = Object.freeze(
        await this.client.call<SupervisedRunRecord>(
          `${SUPERVISOR_SERVICE}.${method}`,
          { supervisorId: this.id, ...params },
          deadlineMs,
        ),
      );
      // A run released meanwhile stays released, as Node's `runs` map no longer holds it.
      if (this.runs.has(runId)) this.runs.set(runId, record);
      return record;
    } catch (error) {
      // A refusal still changed the run (`blocked`); read it before the caller sees the error.
      await this.refresh(runId);
      throw error;
    } finally {
      if (entry) {
        entry.holds -= 1;
        this.dropIdlePorts(runId, entry);
      }
    }
  }

  /** Re-reads a run's record from Rust while the run is known here; a failed read changes nothing. */
  private async refresh(runId: string): Promise<void> {
    try {
      const record = await this.client.call<SupervisedRunRecord | null>(
        `${SUPERVISOR_SERVICE}.getRun`,
        { supervisorId: this.id, runId },
      );
      if (record !== null && this.runs.has(runId)) this.runs.set(runId, Object.freeze(record));
    } catch {
      // The local record stays; the caller still gets the original error.
    }
  }

  private dropIdlePorts(runId: string, entry: PortsEntry): void {
    if (entry.released && entry.holds === 0 && this.portsByRun.get(runId) === entry) {
      this.portsByRun.delete(runId);
    }
  }

  /** A void call: Node's member never threw, so a lost pipe is warned, never thrown. */
  private send(method: string, params: Record<string, unknown>): void {
    this.client
      .call(`${SUPERVISOR_SERVICE}.${method}`, { supervisorId: this.id, ...params })
      .catch((error: unknown) => this.warn(method, error));
  }

  /** Warns once per outage (a resync re-arms it). */
  private warn(what: string, error: unknown): void {
    if (this.warned) return;
    this.warned = true;
    console.error(
      `[Pixel Agents] rust ${SUPERVISOR_SERVICE}.${what} failed: ${(error as Error).message}`,
    );
  }
}

/** Serves `supervisor.port`: Rust reaching a run's Node ports. */
async function servePort(
  stubs: Map<string, SupervisorStub>,
  request: PortRequest,
): Promise<unknown> {
  const ports = stubs.get(request.supervisorId)?.portsOf(request.runId);
  if (ports === undefined) {
    throw new CompanyError('company_run_not_found', `Unknown company run: ${request.runId}`);
  }
  switch (request.port) {
    case 'persist':
      if (request.run !== undefined) await ports.persist?.(request.run);
      return null;
    case 'shutdownBridge':
      await ports.shutdownBridge(request.runEpoch);
      return null;
    case 'abort':
      await ports.abort(request.runEpoch);
      return null;
    case 'closePty':
      await ports.closePty(request.runEpoch);
      return null;
    case 'isQuiescent':
      return ports.isQuiescent(request.runEpoch);
  }
}

/** The stub factory: one per client (`rustSlice` caches it); each call is one supervisor. */
export const rustSupervisor:
  ((client: RustRpcClient) => () => CompanySupervisorPort) | undefined = (client) => {
  const stubs = new Map<string, SupervisorStub>();
  client.handle(`${SUPERVISOR_SERVICE}.port`, (params) => servePort(stubs, params as PortRequest));
  client.onResync(() => {
    for (const stub of [...stubs.values()]) stub.resync();
  });
  return () => new SupervisorStub(client, stubs);
};
