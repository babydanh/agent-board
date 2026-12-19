/**
 * Slice 3, runners (task 3.3, token `runners`, design §12b.3): the Rust stub factory.
 *
 * Seams: the work-items run ports (`workItemWiring.ts`) and the judge and leader runners
 * (`workspaceCompanyHost.ts`). Stub kinds (design §12b.2):
 * - runs are handles (H): Node mints the run id, so `start` answers at once with a local running
 *   view; Rust's views arrive as `runners.claudeView` / `runners.agyView` notifications (the pid in
 *   the first one) and the one that ends the run closes the handle; an ended run's view is final,
 *   as in Node, so no later view reopens it. `kill` and `forget` are void calls and never reject
 *   (§12b.1 rule 3): one the pipe lost is sent again after the reconnect, and each resync squares
 *   Rust's runs with Node's (Rust's running run that Node ended is killed, one Node does not know
 *   is forgotten);
 * - the auth probe is a call, the Claude MCP source a replica of the sanitized config;
 * - a leader turn is a call without a deadline plus a cancel (X) for its AbortSignal and a live
 *   notification per call id.
 *
 * Rust's runs are children of the host, not of Node: a Node generation's end kills them there.
 */
import { randomUUID } from 'node:crypto';

import type { ClaudeCodeStatus } from '../../../core/src/messages.js';
import type { AgyRuns, AgyRunStart, AgyRunView } from '../company/agyCode/agyRuns.js';
import type { AgyTurnRunnerOptions } from '../company/agyCode/agyTurnRunner.js';
import type { ClaudeAuthProbe } from '../company/claudeCode/claudeAuth.js';
import {
  CLAUDE_MCP_NAMES_MAX,
  claudeMcpConfigJson,
  claudeMcpServerNames,
} from '../company/claudeCode/claudeMcp.js';
import type { ClaudeMcpSource } from '../company/claudeCode/claudeMcpSource.js';
import type {
  ClaudeRuns,
  ClaudeRunStart,
  ClaudeRunView,
} from '../company/claudeCode/claudeRuns.js';
import type { ClaudeTurnRunnerOptions } from '../company/claudeCode/claudeTurnRunner.js';
import {
  type LeaderLive,
  type LeaderRunner,
  type OmpLeaderRunnerOptions,
  SquadLeaderError,
} from '../company/squad/squadRunner.js';
import { clip } from '../company/workItems/workItemModel.js';
import type { RustRpcClient } from './rpcClient.js';
import { createRustStub } from './stub.js';

/** Every runner the company starts; Node's are today's factories. */
export interface RunnersSeam {
  claudeRuns(): ClaudeRuns;
  agyRuns(): AgyRuns;
  claudeAuth(): ClaudeAuthProbe;
  claudeMcp(): ClaudeMcpSource;
  ompLeader(options: OmpLeaderRunnerOptions): LeaderRunner;
  claudeTurn(options: ClaudeTurnRunnerOptions): LeaderRunner;
  agyTurn(options: AgyTurnRunnerOptions): LeaderRunner;
}

/** Longest error detail kept on a run, in characters. */
const RUN_ERROR_DETAIL_MAX_CHARS = 300;
/** The squad leader's name in the errors the user reads, when the caller names none. */
const LEADER_LABEL = 'Đội trưởng';
/** Rust stops the probe at 15 s; this is only the pipe-loss backstop. */
const AUTH_CHECK_DEADLINE_MS = 30_000;

const warnedClients = new WeakSet<RustRpcClient>();

function warnOnce(client: RustRpcClient, method: string, error: unknown): void {
  if (warnedClients.has(client)) return;
  warnedClients.add(client);
  console.warn(`[Pixel Agents] rust ${method} failed: ${(error as Error).message}`);
}

/** A void call never rejects: a lost connection is warned once and ignored (§12b.1 rule 3). */
function voidCall(client: RustRpcClient, method: string, params: unknown): void {
  client.call(method, params).catch((error: unknown) => warnOnce(client, method, error));
}

interface RunView {
  readonly runId: string;
  readonly state: string;
}

/** What differs between the Claude Code runs and the agy runs. */
interface RunSpec<V extends RunView, S> {
  readonly viewMethod: string;
  readonly startMethod: string;
  readonly killMethod: string;
  readonly forgetMethod: string;
  /** Rust's `views` answer lists this kind under this key. */
  readonly listKey: 'claude' | 'agy';
  /** Claude's forget tells its listeners; agy's does not (as in Node). */
  readonly notifyOnForget: boolean;
  initial(runId: string, input: S): V;
  params(runId: string, input: S): Record<string, unknown>;
  failed(view: V, error: unknown): V;
  killed(view: V): V;
}

interface Entry<V extends RunView> {
  view: V;
  readonly listeners: Set<() => void>;
}

/**
 * One shared registry of runs per client; each `runs()` call makes a facade over it that sees and
 * notifies only its own runs, as each Node factory call had its own.
 */
function runStub<V extends RunView, S>(
  client: RustRpcClient,
  spec: RunSpec<V, S>,
): () => {
  start(input: S): { readonly runId: string };
  view(runId: string): V | undefined;
  kill(runId: string): void;
  forget(runId: string): void;
  onChange(listener: () => void): () => void;
} {
  const entries = new Map<string, Entry<V>>();
  /** Kills and forgets Rust has not answered, by run id; a forget covers a kill. */
  const unsent = new Map<string, string>();

  const fire = (entry: Entry<V>): void => {
    for (const listener of [...entry.listeners]) listener();
  };
  const hear = (view: V): void => {
    const entry = entries.get(view.runId);
    // An ended run stays as it ended (Node's `end` is final): a late view, such as a resync's
    // answer computed before the run ended, never reopens it, nor overrides a local kill.
    if (entry?.view.state !== 'running') return;
    entry.view = view;
    fire(entry);
  };
  /** A kill or forget: void, and kept to be sent again until Rust answered it. */
  const stop = (method: string, runId: string): void => {
    client.call(method, { runId }).then(
      () => {
        if (unsent.get(runId) === method) unsent.delete(runId);
      },
      (error: unknown) => {
        if (method === spec.forgetMethod || !unsent.has(runId)) unsent.set(runId, method);
        warnOnce(client, method, error);
      },
    );
  };
  /** Rust's runs squared with Node's: a run Node ended is stopped there, one Node forgot is dropped. */
  const reconcile = (views: readonly V[]): void => {
    for (const view of views) {
      const entry = entries.get(view.runId);
      if (entry === undefined) {
        if (!unsent.has(view.runId)) stop(spec.forgetMethod, view.runId);
      } else if (view.state === 'running' && entry.view.state !== 'running') {
        if (!unsent.has(view.runId)) stop(spec.killMethod, view.runId);
      }
    }
  };
  client.onNotification(spec.viewMethod, (params) => hear(params as V));
  client.onResync(() => {
    for (const [runId, method] of [...unsent]) {
      unsent.delete(runId);
      stop(method, runId);
    }
    client
      .call<Record<string, V[]>>('runners.views')
      .then((all) => {
        const views = all[spec.listKey] ?? [];
        for (const view of views) hear(view);
        reconcile(views);
      })
      .catch((error: unknown) => {
        console.warn(`[Pixel Agents] rust runners.views failed: ${(error as Error).message}`);
      });
  });

  return () => {
    const listeners = new Set<() => void>();
    const owned = (runId: string): Entry<V> | undefined => {
      const entry = entries.get(runId);
      return entry?.listeners === listeners ? entry : undefined;
    };
    return {
      start(input) {
        const runId = randomUUID();
        const entry: Entry<V> = { view: spec.initial(runId, input), listeners };
        entries.set(runId, entry);
        client.call(spec.startMethod, spec.params(runId, input)).catch((error: unknown) => {
          if (entry.view.state !== 'running') return;
          entry.view = spec.failed(entry.view, error);
          fire(entry);
        });
        return { runId };
      },
      view: (runId) => owned(runId)?.view,
      kill(runId) {
        const entry = owned(runId);
        if (entry?.view.state !== 'running') return;
        stop(spec.killMethod, runId);
        entry.view = spec.killed(entry.view);
        fire(entry);
      },
      forget(runId) {
        const entry = owned(runId);
        if (entry === undefined) return;
        stop(spec.forgetMethod, runId);
        entries.delete(runId);
        if (spec.notifyOnForget) fire(entry);
      },
      onChange(listener) {
        listeners.add(listener);
        return () => {
          listeners.delete(listener);
        };
      },
    };
  };
}

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

const CLAUDE_RUNS = (client: RustRpcClient) =>
  runStub<ClaudeRunView, ClaudeRunStart>(client, {
    viewMethod: 'runners.claudeView',
    startMethod: 'runners.claudeStart',
    killMethod: 'runners.claudeKill',
    forgetMethod: 'runners.claudeForget',
    listKey: 'claude',
    notifyOnForget: true,
    initial: (runId, input) => ({
      runId,
      state: 'running',
      sessionId: input.sessionId,
      started: false,
    }),
    params: (runId, input) => ({
      runId,
      cwd: input.cwd,
      prompt: input.prompt,
      mode: input.mode,
      permission: input.permission,
      allowedTools: input.allowedTools,
      sessionId: input.sessionId,
      resume: input.resume,
      ...(input.agent === undefined ? {} : { agent: input.agent }),
      maxTurns: String(input.maxTurns),
      maxBudgetUsd: String(input.maxBudgetUsd),
      mcpConfig: input.mcpConfig,
    }),
    failed: (view, error) => ({
      ...view,
      state: 'failed',
      error: `Claude Code không chạy được: ${clip(errorMessage(error), RUN_ERROR_DETAIL_MAX_CHARS)}`,
    }),
    killed: (view) => ({ ...view, state: 'killed', result: undefined, error: undefined }),
  });

const AGY_RUNS = (client: RustRpcClient) =>
  runStub<AgyRunView, AgyRunStart>(client, {
    viewMethod: 'runners.agyView',
    startMethod: 'runners.agyStart',
    killMethod: 'runners.agyKill',
    forgetMethod: 'runners.agyForget',
    listKey: 'agy',
    notifyOnForget: false,
    initial: (runId, input) => ({
      runId,
      state: 'running',
      started: false,
      ...(input.conversationId === undefined ? {} : { conversationId: input.conversationId }),
    }),
    params: (runId, input) => ({
      runId,
      cwd: input.cwd,
      prompt: input.prompt,
      ...(input.conversationId === undefined ? {} : { conversationId: input.conversationId }),
    }),
    failed: (view, error) => ({
      ...view,
      state: 'failed',
      error: clip(errorMessage(error), RUN_ERROR_DETAIL_MAX_CHARS),
    }),
    killed: (view) => ({ ...view, state: 'killed', result: undefined, error: undefined }),
  });

/** The auth probe: Rust keeps the one-minute cache and the shared probe; this keeps the last answer. */
function authStub(client: RustRpcClient): ClaudeAuthProbe {
  let status: ClaudeCodeStatus = { state: 'unknown' };
  return {
    async check(force = false) {
      try {
        status = await client.call<ClaudeCodeStatus>(
          'runners.claudeAuthCheck',
          { force },
          AUTH_CHECK_DEADLINE_MS,
        );
      } catch {
        // Never rejects, as Node's probe: a probe that cannot run reads as unknown.
        status = { state: 'unknown', checkedAt: new Date().toISOString() };
      }
      return status;
    },
    current: () => status,
  };
}

/** What the host replicates of the Claude config: the sanitized text, or null for no usable file. */
interface McpReplicaWire {
  mcpConfig(): string | null | undefined;
}

/** The names and configs Node's pure functions build from the replica of the sanitized config. */
function mcpStub(client: RustRpcClient): ClaudeMcpSource {
  const replica = createRustStub<McpReplicaWire>(
    'runners',
    { members: { mcpConfig: { kind: 'replica' } } },
    client,
  );
  let held: { readonly text: string; readonly config: unknown } | undefined;
  const config = (): unknown => {
    const text = replica.mcpConfig();
    if (typeof text !== 'string') return undefined;
    if (held?.text !== text) {
      try {
        held = { text, config: JSON.parse(text) as unknown };
      } catch {
        held = { text, config: undefined };
      }
    }
    return held.config;
  };
  return {
    names: (projectPaths) =>
      claudeMcpServerNames(config(), projectPaths).slice(0, CLAUDE_MCP_NAMES_MAX),
    configFor: (projectPath, names) => claudeMcpConfigJson(config(), projectPath, names),
  };
}

/** What a turn adds to the common request: who it is for and its engine's own parameters. */
interface TurnRequest {
  readonly kind: 'omp' | 'claude' | 'agy';
  readonly cwd: string;
  readonly label: string | undefined;
  readonly timeoutMs: number | undefined;
  readonly extra: () => Record<string, unknown>;
}

/** One turn: a call with no deadline; the AbortSignal becomes `runners.cancel` (stub kind X). */
function turnStub(client: RustRpcClient, request: TurnRequest): LeaderRunner {
  return {
    async run(prompt, signal, onLive) {
      const who = request.label ?? LEADER_LABEL;
      if (signal.aborted) throw new SquadLeaderError(`${who} đã dừng.`);
      const id = randomUUID();
      const cancel = (): void => voidCall(client, 'runners.cancel', { id });
      signal.addEventListener('abort', cancel, { once: true });
      const unsubscribe = onLive === undefined ? undefined : listenLive(client, id, onLive);
      try {
        const reply = await client.call<{ readonly text: string }>(
          'runners.turn',
          {
            id,
            kind: request.kind,
            cwd: request.cwd,
            prompt,
            ...(request.label === undefined ? {} : { label: request.label }),
            ...(request.timeoutMs === undefined ? {} : { timeoutMs: request.timeoutMs }),
            ...(onLive === undefined ? {} : { live: true }),
            ...request.extra(),
          },
          null,
        );
        return reply.text;
      } catch (error) {
        // A pipe lost while the user stopped the turn still reads as stopped.
        if (signal.aborted && !(error instanceof SquadLeaderError)) {
          throw new SquadLeaderError(`${who} đã dừng.`);
        }
        throw error;
      } finally {
        signal.removeEventListener('abort', cancel);
        unsubscribe?.();
      }
    },
  };
}

function listenLive(
  client: RustRpcClient,
  id: string,
  onLive: (live: LeaderLive) => void,
): () => void {
  return client.onNotification('runners.turnLive', (params) => {
    const note = params as { readonly id?: unknown; readonly live?: LeaderLive };
    if (note.id === id && note.live !== undefined) onLive(note.live);
  });
}

export const rustRunners: ((client: RustRpcClient) => RunnersSeam) | undefined = (client) => {
  client.registerErrors({ SquadLeaderError: (message) => new SquadLeaderError(message) });
  const claudeRuns = CLAUDE_RUNS(client);
  const agyRuns = AGY_RUNS(client);
  const auth = authStub(client);
  let mcp: ClaudeMcpSource | undefined;
  return {
    claudeRuns,
    agyRuns,
    claudeAuth: () => auth,
    claudeMcp: () => (mcp ??= mcpStub(client)),
    ompLeader: (options) =>
      turnStub(client, {
        kind: 'omp',
        cwd: options.cwd,
        label: options.label,
        timeoutMs: options.timeoutMs,
        extra: () => ({
          command: { file: options.command.file, args: options.command.args },
          model: options.model,
          ...(options.thinking === null ? {} : { thinking: options.thinking }),
        }),
      }),
    claudeTurn: (options) =>
      turnStub(client, {
        kind: 'claude',
        cwd: options.cwd,
        label: options.label,
        timeoutMs: options.timeoutMs,
        // The model is read on every turn, as Node reads it.
        extra: () => ({ model: options.model(), schema: JSON.stringify(options.schema) }),
      }),
    agyTurn: (options) =>
      turnStub(client, {
        kind: 'agy',
        cwd: options.cwd,
        label: options.label,
        timeoutMs: options.timeoutMs,
        extra: () => ({ schema: JSON.stringify(options.schema) }),
      }),
  };
};
