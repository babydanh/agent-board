/**
 * Environment the Rust host hands to Node (design §5.1, §5.7): the RPC
 * endpoint and secret, and which services run in Rust; and the stubs of the
 * services Rust serves.
 *
 * How a service moves to Rust (the folder picker set the pattern):
 * 1. One name is the service's token in `PIXEL_AGENTS_RUST_SERVICES`
 *    (case-insensitive) and its RPC prefix (`<name>.<member>`); the Rust side
 *    uses the same constant (`pa-services`, registered by the host only when
 *    listed).
 * 2. Here: the interface Rust serves, its `StubSpec` (a kind and, for rpc,
 *    a deadline per member, design §5.5, §5.8.5) and a factory that returns
 *    the interface Node's consumers already use, doing in Node whatever must
 *    stay in Node (for the picker: `resolveFolderPath`, §5.8.9).
 * 3. `cli.ts` connects once when any service is listed and, for each listed
 *    one, hands the factory's object to the consumer instead of constructing
 *    the Node implementation, which then never runs (a test asserts it).
 * 4. One conformance suite (`server/__tests__/conformance/<service>.test.ts`)
 *    runs against the Node implementation and against stub + Rust.
 */
import { randomUUID } from 'node:crypto';
import { readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

import type {
  BrowserReaperStatusMessage,
  LedgerCoordinationMessage,
  LedgerOverlapScan,
  LedgerSnapshotMessage,
  LedgerTimeline,
  LedgerToolUsageMessage,
  LedgerView,
} from '../../../core/src/messages.js';
import type { BrowserReaper } from '../company/browserReaper.js';
import type { FolderPicker } from '../company/clientCommands.js';
import { resolveFolderPath } from '../company/folderPicker.js';
import type { OmpRunnerCommand } from '../company/ompRunner.js';
import type { UsageControl } from '../company/usagePage.js';
import {
  createHerdrLink,
  HerdrError,
  type HerdrErrorCode,
  type HerdrLink,
  type HerdrLinkOptions,
  isHerdrPaneId,
} from '../herdr/herdrLink.js';
import type { FileDiffOutcome, SendOutcome } from '../ledger/commands.js';
import { LEDGER_ACTIVITY_WINDOW_MS } from '../ledger/constants.js';
import type { GitRepoScan } from '../ledger/git.js';
import type {
  LedgerFileHistoryOutcome,
  LedgerService,
  LedgerSnapshotListener,
} from '../ledger/ledgerService.js';
import { spokenText, type VoiceService } from '../voice/voiceRoutes.js';
import type { RustRpcClient } from './rpcClient.js';
import { createRustStub, type StubSpec } from './stub.js';

export const RUST_RPC_ENV = 'PIXEL_AGENTS_RPC';
export const RUST_RPC_SECRET_ENV = 'PIXEL_AGENTS_RPC_SECRET';
export const RUST_SERVICES_ENV = 'PIXEL_AGENTS_RUST_SERVICES';
/** The Rust host's spawn counter for this Node child; sent back in the RPC hello. */
export const RUST_RPC_GENERATION_ENV = 'PIXEL_AGENTS_RPC_GENERATION';
/** The Rust host's own pid (Node's parent pid can be a shim such as `node.cmd`). */
export const RUST_RPC_HOST_PID_ENV = 'PIXEL_AGENTS_RPC_HOST_PID';

export interface RustRpcEnv {
  endpoint: string;
  /** Never log it. */
  secret: string;
  services: ReadonlySet<string>;
  /** This child's generation, absent when the host did not set one. */
  generation?: number;
  /** The host's pid, absent when the host did not set one. */
  hostPid?: number;
}

/** `PIXEL_AGENTS_RUST_SERVICES`: comma-separated service names, trimmed, lowercased, deduplicated. */
export function parseRustServices(raw: string | undefined): ReadonlySet<string> {
  const names = (raw ?? '')
    .split(',')
    .map((name) => name.trim().toLowerCase())
    .filter(Boolean);
  return new Set(names);
}

/**
 * Reads the RPC settings and deletes every `PIXEL_AGENTS_RPC*` variable from
 * `env`: Node passes `process.env` to agent children, which must never see
 * the secret. Returns null when the host did not provide an endpoint and secret.
 */
export function takeRustRpcEnv(env: NodeJS.ProcessEnv = process.env): RustRpcEnv | null {
  const endpoint = env[RUST_RPC_ENV];
  const secret = env[RUST_RPC_SECRET_ENV];
  const generation = Number(env[RUST_RPC_GENERATION_ENV]);
  const hostPid = Number(env[RUST_RPC_HOST_PID_ENV]);
  for (const key of Object.keys(env)) if (key.startsWith(RUST_RPC_ENV)) delete env[key];
  if (!endpoint || !secret) return null;
  return {
    endpoint,
    secret,
    services: parseRustServices(env[RUST_SERVICES_ENV]),
    ...(Number.isSafeInteger(generation) && generation > 0 ? { generation } : {}),
    ...(Number.isSafeInteger(hostPid) && hostPid > 0 ? { hostPid } : {}),
  };
}

/** A replica of Node state that travels inside calls (RR kind, design §12b.2). */
export interface NodeReplica {
  version: number;
}

/** A B reply that may carry the replica it changed. */
export interface WithReplica<R, S extends NodeReplica> {
  result: R;
  replica?: S;
}

let replicaCounter = 0;

/** One process-wide, monotonic replica version, issued when the replica's source is read. */
export function nextReplicaVersion(): number {
  replicaCounter += 1;
  return replicaCounter;
}

/** Wraps a B reply with the replica read now, versioned at read time. */
export function withReplica<R, S extends NodeReplica>(
  result: R,
  read: () => Omit<S, 'version'>,
): WithReplica<R, S> {
  const version = nextReplicaVersion();
  return { result, replica: { ...read(), version } as S };
}

/** Whether the host serves `name` in Rust (`PIXEL_AGENTS_RUST_SERVICES`). */
export function isRustService(rust: RustRpcEnv | null, name: string): boolean {
  return rust?.services.has(name.toLowerCase()) ?? false;
}

/** The folder picker (`pa-services` `folder_picker`). */
export const FOLDER_PICKER_SERVICE = 'folderPicker';

/** What Rust serves: the raw path chosen, empty on cancel; Rust keeps the busy flag. */
interface RustFolderPicker {
  pickFolder(): Promise<string>;
}

const FOLDER_PICKER_SPEC: StubSpec<RustFolderPicker> = {
  // No deadline: the dialog may stay open 15 min; only a lost pipe ends the call (§5.8.5).
  members: { pickFolder: { kind: 'rpc', deadlineMs: null } },
};

/** The picker the client commands use when Rust serves it; Node checks and canonicalizes the path. */
export function rustFolderPicker(client: RustRpcClient): FolderPicker {
  const stub = createRustStub(FOLDER_PICKER_SERVICE, FOLDER_PICKER_SPEC, client);
  return {
    pickFolder: async () => {
      const raw = await stub.pickFolder();
      return raw === '' ? null : resolveFolderPath(raw);
    },
  };
}

/** Voice (`pa-services` `voice`). */
export const VOICE_SERVICE = 'voice';

/**
 * What Rust serves. Bytes move through temp files, never the RPC stream (design §5.8.6); the
 * Groq key is read and used inside `transcribe`, so it never reaches Node.
 */
interface RustVoice {
  /** Groq's reply body for the audio in `path`, or null when no Groq key is set. */
  transcribe(path: string, contentType: string): Promise<string | null>;
  /** Writes a PNG of the screen to `path` (named by Node, which reads and removes it). */
  captureScreen(path: string): Promise<null>;
}

const VOICE_SPEC: StubSpec<RustVoice> = {
  members: {
    // Rust's limits (5 s registry read + 60 s Groq; 20 s capture) plus a margin (§5.8.5).
    transcribe: { kind: 'rpc', deadlineMs: 70_000 },
    captureScreen: { kind: 'rpc', deadlineMs: 25_000 },
  },
};

/** The voice the routes use when Rust serves it; Node keeps `spokenText` and the temp files' lifetime. */
export function rustVoice(client: RustRpcClient): VoiceService {
  const stub = createRustStub(VOICE_SERVICE, VOICE_SPEC, client);
  return {
    transcribe: async (audio, contentType) => {
      const file = join(tmpdir(), `board-voice-${randomUUID()}`);
      // Owner-only and never an existing file: the recording is the user's voice.
      await writeFile(file, audio, { mode: 0o600, flag: 'wx' });
      try {
        const body = await stub.transcribe(file, contentType);
        return body === null ? undefined : spokenText(JSON.parse(body));
      } finally {
        await rm(file, { force: true });
      }
    },
    captureScreen: async () => {
      // Node names the file, so it is removed even when Rust's reply never arrives.
      const file = join(tmpdir(), `board-capture-${randomUUID()}.png`);
      try {
        await stub.captureScreen(file);
        return await readFile(file);
      } finally {
        await rm(file, { force: true });
      }
    },
  };
}

/** Usage reader (`pa-services` `usage`); `quotaService.ts` stays a TS library for the company code. */
export const USAGE_SERVICE = 'usage';

/** Node's answer to Rust's reverse call `usage.command`: the OMP command and the workspace it runs in. */
interface UsageCommand {
  file: string;
  args: string[];
  cwd: string;
}

const USAGE_MEMBERS: StubSpec<UsageControl>['members'] = {
  // Rust's limits plus a margin (§5.8.5): one 20 s `omp usage`, two parallel 30 s history
  // reads, one stats.db read, a Claude scan that may queue behind another.
  limits: { kind: 'rpc', deadlineMs: 30_000 },
  history: { kind: 'rpc', deadlineMs: 40_000 },
  stats: { kind: 'rpc', deadlineMs: 30_000 },
  claude: { kind: 'rpc', deadlineMs: 300_000 },
};

/**
 * The usage reader the client commands use when Rust serves it. Rust asks Node for the OMP
 * command on every read (`resolveNativeLaunch` stays in Node until 3.2); a throw here reaches
 * Rust as an error it answers with `usage_unavailable` (§5.8.7).
 */
export function rustUsage(
  client: RustRpcClient,
  options: { command: () => OmpRunnerCommand; cwd: string },
): UsageControl {
  return createRustStub<UsageControl>(
    USAGE_SERVICE,
    {
      members: USAGE_MEMBERS,
      reverse: {
        command: (): UsageCommand => {
          const { file, args } = options.command();
          return { file, args: [...args], cwd: options.cwd };
        },
      },
    },
    client,
  );
}

/** Browser reaper (`pa-services` `reaper`, task 2.8b). */
export const REAPER_SERVICE = 'reaper';

/** A browser in Rust's replica: `startedAtMs` instead of `uptimeMs`, computed on read (§5.8.3). */
interface ReplicaBrowser {
  projectDir: string;
  pages: number;
  idleSince: string | null;
  startedAtMs: number;
}

type ReplicaStatus = Omit<BrowserReaperStatusMessage, 'browsers'> & { browsers: ReplicaBrowser[] };

/** What Rust serves. `stop` only detaches this connection; the Rust reaper outlives it (§5.8.1). */
interface ReaperWire {
  status(): ReplicaStatus | undefined;
  start(enabled: boolean): Promise<void>;
  stop(): void;
  check(): Promise<void>;
  reapNow(): Promise<void>;
  onStatus(listener: () => void): () => void;
  onLog(listener: (line: unknown) => void): () => void;
}

const REAPER_MEMBERS: StubSpec<ReaperWire>['members'] = {
  status: { kind: 'replica' },
  start: { kind: 'rpc', deadlineMs: 30_000 },
  stop: { kind: 'detach' },
  // A check runs omp (30 s each), DevTools probes (3 s) and a memory read (15 s) per browser,
  // and one queued behind a running check waits for it (§5.8.5).
  check: { kind: 'rpc', deadlineMs: 600_000 },
  reapNow: { kind: 'rpc', deadlineMs: 600_000 },
  onStatus: { kind: 'event', notification: 'status' },
  // Rust's log lines; the host's stderr never reaches the board log, Node's console does.
  onLog: { kind: 'event', notification: 'log' },
};

export interface RustReaperOptions {
  /** The off switch, decided in Node (`browserReaperEnabled`) and sent with `start`. */
  enabled: boolean;
  /** Rust's reverse call `reaper.resolveCommand`; a throw makes Rust skip that check (§5.8.7). */
  resolveCommand: () => OmpRunnerCommand;
  /** The workspace: the working directory for omp and the memory probe. */
  cwd: string;
  publish: (message: BrowserReaperStatusMessage) => void;
  log: (message: string) => void;
  warn: (message: string) => void;
}

/**
 * The reaper `cli.ts` starts when Rust serves it. Rust checks, probes and stops browsers;
 * `snapshot()` reads the replica and computes `uptimeMs` now, and each status Rust publishes
 * is re-published from it.
 */
export function rustBrowserReaper(
  client: RustRpcClient,
  options: RustReaperOptions,
): BrowserReaper {
  const wire = createRustStub<ReaperWire>(
    REAPER_SERVICE,
    {
      members: REAPER_MEMBERS,
      reverse: {
        resolveCommand: (): UsageCommand => {
          const { file, args } = options.resolveCommand();
          return { file, args: [...args], cwd: options.cwd };
        },
      },
    },
    client,
  );
  const snapshot = (): BrowserReaperStatusMessage => {
    const status = wire.status();
    const now = Date.now();
    return {
      type: 'browserReaperStatus',
      // Node owns the switch (Rust gets it with `start`), as the Node reaper's is fixed at construction.
      enabled: options.enabled,
      browsers: (status?.browsers ?? []).map((browser) => ({
        projectDir: browser.projectDir,
        pages: browser.pages,
        idleSince: browser.idleSince,
        uptimeMs: Math.max(0, now - browser.startedAtMs),
      })),
      reapedCount: status?.reapedCount ?? 0,
      freedMb: status?.freedMb ?? 0,
    };
  };
  let listening = false;
  // Node's start takes effect at once; a check sent right after must not overtake it.
  let started: Promise<void> = Promise.resolve();
  let warned = false;
  let stopResync: (() => void) | undefined;
  const sendStart = (): void => {
    started = wire.start(options.enabled).catch((error: unknown) => {
      console.error(`[Pixel Agents] rust reaper.start failed: ${(error as Error).message}`);
    });
  };
  // As the Node reaper, a check never rejects: callers fire it with `void` (clientMessageHandler).
  const settle = (call: Promise<void>): Promise<void> =>
    call.catch((error: unknown) => {
      if (warned) return;
      warned = true;
      options.warn(`Browser reaper check failed: ${(error as Error).message}`);
    });
  return {
    snapshot,
    start: () => {
      if (!listening) {
        wire.onStatus(() => options.publish(snapshot()));
        wire.onLog((line) => {
          const { level, message } = (line ?? {}) as { level?: unknown; message?: unknown };
          if (typeof message !== 'string') return;
          (level === 'warn' ? options.warn : options.log)(message);
        });
      }
      listening = true;
      sendStart();
      // Rust's periodic check ends when it finds no Node; this client reconnecting restarts it.
      stopResync ??= client.onResync(sendStart);
      if (!options.enabled) {
        options.log('Browser reaper is off; idle omp headless browsers are left running.');
      }
    },
    stop: () => {
      stopResync?.();
      stopResync = undefined;
      wire.stop();
    },
    check: () => settle(started.then(() => wire.check())),
    reapNow: () => settle(started.then(() => wire.reapNow())),
  };
}

/** herdr link with its sleep registry (`pa-services` `herdr`, task 2.3). */
export const HERDR_SERVICE = 'herdr';

/** `HerdrLink.watch`'s refusal of a malformed pane id, as `herdrLink.ts` words it. */
const INVALID_PANE_MESSAGE = 'Mã pane không hợp lệ.';

const HERDR_MEMBERS: StubSpec<HerdrLink>['members'] = {
  // HerdrLink.stop is not final (start after stop reconnects), so both reach Rust.
  start: { kind: 'rpc', fireAndForget: true },
  stop: { kind: 'rpc', fireAndForget: true },
  snapshot: { kind: 'replica' },
  onAgents: { kind: 'event', notification: 'agents' },
  onScreen: { kind: 'event', notification: 'screen' },
  watch: { kind: 'rpc', fireAndForget: true },
  // Rust's own limits plus a margin (§5.8.5): 5 s per herdr call, 15 s for agent.read,
  // up to 90 s of agent_not_ready retries for a prompt, 65 s for agent.start.
  rescope: { kind: 'rpc', deadlineMs: 15_000 },
  read: { kind: 'rpc', deadlineMs: 20_000 },
  prompt: { kind: 'rpc', deadlineMs: 105_000 },
  keys: { kind: 'rpc', deadlineMs: 10_000 },
  focus: { kind: 'rpc', deadlineMs: 10_000 },
  rename: { kind: 'rpc', deadlineMs: 10_000 },
  info: { kind: 'rpc', deadlineMs: 20_000 },
  wake: { kind: 'rpc', deadlineMs: 35_000 },
  close: { kind: 'rpc', deadlineMs: 15_000 },
  startAgent: { kind: 'rpc', deadlineMs: 190_000 },
  startCli: { kind: 'rpc', deadlineMs: 35_000 },
};

/**
 * The herdr link when Rust serves it. `snapshot()` reads the replica Rust keeps current (await
 * `stubReady` before the first read); `workspaceFor` is a reverse call Rust makes into Node, and
 * Rust reads a failed one as "no folder" (§5.8.7). `watch` checks the pane id here first, so a
 * malformed one still throws synchronously (§5.8.4). `rescope` never rejects, as Node's does not:
 * `cli.ts` calls it with `void`, so a lost pipe is logged instead of crashing Node.
 */
export function rustHerdr(
  client: RustRpcClient,
  options: { workspaceFor: (cwd: string) => Promise<string | undefined> },
): HerdrLink {
  const link = createRustStub<HerdrLink>(
    HERDR_SERVICE,
    {
      members: HERDR_MEMBERS,
      reverse: {
        workspaceFor: async (cwd: string) => (await options.workspaceFor(cwd)) ?? null,
      },
      errors: {
        HerdrError: (message, code) =>
          new HerdrError((code ?? 'herdr_rejected') as HerdrErrorCode, message),
      },
    },
    client,
  );
  const watch = link.watch;
  link.watch = (paneId, watching) => {
    if (!isHerdrPaneId(paneId)) throw new HerdrError('invalid_request', INVALID_PANE_MESSAGE);
    watch(paneId, watching);
  };
  const rescope = link.rescope;
  link.rescope = () =>
    rescope().catch((error: unknown) =>
      console.error(`[Pixel Agents] rust herdr.rescope failed: ${(error as Error).message}`),
    );
  return link;
}

/**
 * The herdr link `cli.ts` uses: the Rust stub when `herdr` is listed and the host is connected,
 * otherwise Node's own link, which is then the only one built (design §5.3).
 */
export function herdrLinkFor(
  client: RustRpcClient | null,
  listed: boolean,
  options: HerdrLinkOptions & { workspaceFor: (cwd: string) => Promise<string | undefined> },
): HerdrLink {
  return client && listed ? rustHerdr(client, options) : createHerdrLink(options);
}

/** Ledger board service (`pa-services` `ledger`, task 2.4). */
export const LEDGER_SERVICE = 'ledger';

/** What Rust serves. `detach` drops this Node's listeners and reverse handlers only (§5.8.1). */
interface LedgerWire {
  getView(): Promise<LedgerView>;
  overlapScans(): Promise<readonly LedgerOverlapScan[]>;
  currentOverlapScans(): Promise<readonly LedgerOverlapScan[]>;
  repoScan(repo: string): Promise<GitRepoScan>;
  timeline(windowMinutes: number): Promise<LedgerTimeline>;
  fileDiff(worktree: string, path: string): Promise<FileDiffOutcome>;
  fileHistory(path: string): Promise<LedgerFileHistoryOutcome>;
  coordination(requestId: string): Promise<LedgerCoordinationMessage>;
  toolUsage(requestId: string, refresh: boolean): Promise<LedgerToolUsageMessage>;
  sendMessage(sessionId: string, text: string): Promise<SendOutcome>;
  rescope(): Promise<void>;
  /** How many snapshot listeners this Node has; above 0 keeps Rust's 10 s poll alive. */
  watch(subscribers: number): Promise<void>;
  onSnapshot(listener: (message: LedgerSnapshotMessage) => void): () => void;
  onLog(listener: (line: unknown) => void): () => void;
  detach(): void;
}

const LEDGER_MEMBERS: StubSpec<LedgerWire>['members'] = {
  // Rust's limits plus a margin (§5.8.5): a cold view waits for every repo's first git read
  // (about six 15 s git calls per checkout), a diff for one 10 s git call, who.py for 15 s.
  getView: { kind: 'rpc', deadlineMs: 300_000 },
  overlapScans: { kind: 'rpc', deadlineMs: 300_000 },
  currentOverlapScans: { kind: 'rpc', deadlineMs: 120_000 },
  repoScan: { kind: 'rpc', deadlineMs: 300_000 },
  timeline: { kind: 'rpc', deadlineMs: 30_000 },
  fileDiff: { kind: 'rpc', deadlineMs: 300_000 },
  fileHistory: { kind: 'rpc', deadlineMs: 30_000 },
  coordination: { kind: 'rpc', deadlineMs: 300_000 },
  toolUsage: { kind: 'rpc', deadlineMs: 30_000 },
  sendMessage: { kind: 'rpc', deadlineMs: 30_000 },
  rescope: { kind: 'rpc', deadlineMs: 120_000 },
  watch: { kind: 'rpc', deadlineMs: 10_000 },
  onSnapshot: { kind: 'event', notification: 'snapshot' },
  // Rust's log lines; the host's stderr never reaches the board log, Node's console does.
  onLog: { kind: 'event', notification: 'log' },
  detach: { kind: 'detach' },
};

export interface RustLedgerOptions {
  /** Rust's reverse call `ledger.extraRepoPaths`; a failure counts as none (§5.8.7). */
  extraRepoPaths?: () => readonly string[];
  /** Rust's reverse call `ledger.workspaceFor`; a failure counts as no folder (§5.8.7). */
  workspaceFor?: (path: string) => Promise<string | undefined>;
}

/**
 * The ledger when Rust serves it. `watched()` is computed here (§5.8.2): this Node's listeners,
 * or one of its view requests within the activity window. Rust polls while this Node has
 * listeners; their count is sent again whenever the client reconnects, since Rust stops its poll
 * when it finds no Node. Members Node calls without awaiting (`rescope`, `subscribe`, its
 * unsubscribe, `dispose`) never reject; their failures are logged. `dispose` only detaches this
 * connection (§5.8.1): the Rust ledger serves the next Node.
 */
export function rustLedger(client: RustRpcClient, options: RustLedgerOptions): LedgerService {
  const wire = createRustStub<LedgerWire>(
    LEDGER_SERVICE,
    {
      members: LEDGER_MEMBERS,
      reverse: {
        extraRepoPaths: () => [...(options.extraRepoPaths?.() ?? [])],
        workspaceFor: async (target: string) => (await options.workspaceFor?.(target)) ?? null,
      },
    },
    client,
  );
  const listeners = new Set<LedgerSnapshotListener>();
  let lastTouch: number | null = null;
  const report = (member: string) => (error: unknown) =>
    console.error(`[Pixel Agents] rust ledger.${member} failed: ${(error as Error).message}`);
  const sendWatch = (): void => {
    wire.watch(listeners.size).catch(report('watch'));
  };
  wire.onSnapshot((message) => {
    for (const listener of [...listeners]) {
      try {
        listener(message);
      } catch (error) {
        console.warn('[ledger] snapshot listener failed', error);
      }
    }
  });
  wire.onLog((line) => {
    const { level, message } = (line ?? {}) as { level?: unknown; message?: unknown };
    if (typeof message !== 'string') return;
    (level === 'warn' ? console.warn : console.error)(`[ledger] ${message}`);
  });
  const stopResync = client.onResync(sendWatch);
  // A new Node starts with no listeners, whatever the Node before it left counted.
  sendWatch();
  const touched = <T>(call: () => Promise<T>): Promise<T> => {
    lastTouch = Date.now();
    return call();
  };
  return {
    getView: () => touched(() => wire.getView()),
    overlapScans: () => wire.overlapScans(),
    currentOverlapScans: () => wire.currentOverlapScans(),
    repoScan: (repo) => wire.repoScan(repo),
    watched: () =>
      listeners.size > 0 ||
      (lastTouch !== null && Date.now() - lastTouch < LEDGER_ACTIVITY_WINDOW_MS),
    subscribe: (listener) => {
      listeners.add(listener);
      sendWatch();
      return () => {
        if (listeners.delete(listener)) sendWatch();
      };
    },
    timeline: (windowMinutes) => touched(() => wire.timeline(windowMinutes)),
    rescope: () => {
      wire.rescope().catch(report('rescope'));
    },
    fileDiff: (worktree, path) => touched(() => wire.fileDiff(worktree, path)),
    fileHistory: (path) => touched(() => wire.fileHistory(path)),
    coordination: (requestId) => touched(() => wire.coordination(requestId)),
    toolUsage: (requestId, refresh) => touched(() => wire.toolUsage(requestId, refresh)),
    sendMessage: (sessionId, text) => touched(() => wire.sendMessage(sessionId, text)),
    dispose: () => {
      stopResync();
      listeners.clear();
      // Best effort: a Node on its way out may have lost the pipe, and Rust resets on its own then.
      wire.watch(0).catch(() => undefined);
      wire.detach();
    },
  };
}
