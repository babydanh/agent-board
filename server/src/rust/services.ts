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
import { spokenText, type VoiceService } from '../voice/voiceRoutes.js';
import type { RustRpcClient } from './rpcClient.js';
import { createRustStub, type StubSpec } from './stub.js';

export const RUST_RPC_ENV = 'PIXEL_AGENTS_RPC';
export const RUST_RPC_SECRET_ENV = 'PIXEL_AGENTS_RPC_SECRET';
export const RUST_SERVICES_ENV = 'PIXEL_AGENTS_RUST_SERVICES';

export interface RustRpcEnv {
  endpoint: string;
  /** Never log it. */
  secret: string;
  services: ReadonlySet<string>;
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
  for (const key of Object.keys(env)) if (key.startsWith(RUST_RPC_ENV)) delete env[key];
  if (!endpoint || !secret) return null;
  return { endpoint, secret, services: parseRustServices(env[RUST_SERVICES_ENV]) };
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
  /** Path of a fresh PNG of the screen; the caller reads and removes it. */
  captureScreen(): Promise<string>;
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
      const file = await stub.captureScreen();
      try {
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
