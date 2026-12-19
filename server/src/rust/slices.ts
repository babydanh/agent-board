/**
 * P3 slice seams (task 3.0b, design §12b.3, §12b.6).
 *
 * One registry for the whole process, set once in `cli.ts` `main` after `takeRustRpcEnv()`, the way
 * `useFolderPicker` already is, so no slice threads the RPC client through constructors. Each slice
 * has a placeholder `server/src/rust/<slice>.ts` exporting its Rust stub factory (undefined until the
 * slice lands) and every consumer reaches the slice through `rustSlice(name, rust, node)`.
 */
import type { ServerMessage } from '../../../core/src/messages.js';
import { rustFleet } from './fleet.js';
import { rustLibrary } from './library.js';
import { rustOmpBridge } from './ompBridge.js';
import { rustProjects } from './projects.js';
import type { RustRpcClient } from './rpcClient.js';
import { rustRunners } from './runners.js';
import { isRustService, type RustRpcEnv } from './services.js';
import { rustSquad } from './squad.js';
import { rustSupervisor } from './supervisor.js';
import { rustTerminal } from './terminal.js';
import { rustWorkItems } from './workItems.js';

export type RustSliceName =
  | 'supervisor'
  | 'ompBridge'
  | 'runners'
  | 'library'
  | 'terminal'
  | 'fleet'
  | 'projects'
  | 'workItems'
  | 'squad';

/**
 * Tokens each slice needs listed too (design §12b.3, "Requires"), in flip order. A dependency may be
 * a P2 token (`herdr`, `ledger`) or another slice.
 */
export const SLICE_REQUIRES: Readonly<Record<RustSliceName, readonly string[]>> = {
  supervisor: [],
  ompBridge: [],
  runners: [],
  library: [],
  terminal: [],
  fleet: ['terminal', 'ledger'],
  projects: ['herdr', 'ledger', 'fleet'],
  workItems: ['herdr', 'ledger', 'runners'],
  squad: ['workItems', 'runners', 'herdr'],
};

/** Exit code of a refused token list (`EX_CONFIG`); the Rust host does not restart it. */
export const RUST_CONFIG_EXIT_CODE = 78;

/**
 * A client-message family (stub kind F, design §12b.2): the slice claims a message synchronously and
 * answers through the socket's own `send`; a socket's close is reported so late replies are dropped.
 */
export interface MessageFamily<C> {
  handle(
    msg: Record<string, unknown>,
    send: (message: ServerMessage) => void,
    context: C & { socketId: string },
  ): boolean;
  socketClosed(socketId: string): void;
}

/** What `slices.folderState` answers for a folder (design §12b.4.8). */
export type RustFolderState = 'live' | 'closing' | 'none';

interface Registry {
  env: RustRpcEnv | null;
  client: RustRpcClient | null;
  /** One Rust stub per slice for the client's lifetime. */
  stubs: Map<RustSliceName, unknown>;
}

let registry: Registry = { env: null, client: null, stubs: new Map() };

const SLICE_NAMES = Object.keys(SLICE_REQUIRES) as RustSliceName[];

/** Which slices have a Rust stub (their placeholder is no longer undefined). */
export function portedRustSlices(): Record<RustSliceName, boolean> {
  return {
    supervisor: rustSupervisor !== undefined,
    ompBridge: rustOmpBridge !== undefined,
    runners: rustRunners !== undefined,
    library: rustLibrary !== undefined,
    terminal: rustTerminal !== undefined,
    fleet: rustFleet !== undefined,
    projects: rustProjects !== undefined,
    workItems: rustWorkItems !== undefined,
    squad: rustSquad !== undefined,
  };
}

/**
 * Refuses a token list the slices cannot serve: a listed slice whose required token is not listed,
 * then a listed slice that is still a placeholder (the Requires check runs first).
 */
export function checkRustSlices(
  env: RustRpcEnv | null,
  ported: Readonly<Record<RustSliceName, boolean>>,
): void {
  const listed = SLICE_NAMES.filter((name) => isRustService(env, name));
  for (const name of listed) {
    const missing = SLICE_REQUIRES[name].find((dep) => !isRustService(env, dep));
    if (missing !== undefined) throw new Error(`rust_service_requires: ${name} needs ${missing}`);
  }
  const placeholder = listed.find((name) => !ported[name]);
  if (placeholder !== undefined) throw new Error(`rust_service_not_ported: ${placeholder}`);
}

/** Sets the process's slice registry; throws what `checkRustSlices` throws. */
export function setRustSlices(env: RustRpcEnv | null, client: RustRpcClient | null): void {
  checkRustSlices(env, portedRustSlices());
  registry = { env, client, stubs: new Map() };
}

/**
 * The Rust stub when `name` is listed and a client is connected (built once per client), otherwise
 * the Node object `node()` builds.
 */
export function rustSlice<T>(
  name: RustSliceName,
  rust: ((client: RustRpcClient) => T) | undefined,
  node: () => T,
): T {
  const { env, client, stubs } = registry;
  if (rust === undefined || client === null || !isRustService(env, name)) return node();
  if (!stubs.has(name)) stubs.set(name, rust(client));
  return stubs.get(name) as T;
}

/** The connected Rust host's pid (`PIXEL_AGENTS_RPC_HOST_PID`), or null when it is unknown. */
export function rustHostPid(): number | null {
  return registry.env?.hostPid ?? null;
}

/**
 * The Rust host's view of a folder, or null when no host serves slices: `CompanyOwnership` asks it
 * when `rust-instance.lock` names the host it is connected to.
 */
export function rustFolderState(): ((namespaceDir: string) => Promise<RustFolderState>) | null {
  const client = registry.client;
  if (client === null) return null;
  return (namespaceDir) => client.call<RustFolderState>('slices.folderState', { namespaceDir });
}
