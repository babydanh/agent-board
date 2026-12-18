/**
 * Stubs that stand in for a Node service once it runs in Rust (design §5.2,
 * §5.5). Each interface member is served one way:
 * - `rpc`: an async method becomes a call `<service>.<member>` with the
 *   arguments as a positional array;
 * - `replica`: a synchronous read served from a local mirror that Rust keeps
 *   current with `<service>.$replica` notifications (full refetch at start, on
 *   rpc.resync and after a reconnect);
 * - `event`: `onX(listener)` subscribes to `<service>.<notification>`. Rust
 *   sends the replica update before the event, so listeners see the new state;
 * - `detach`: a lifecycle member such as `dispose`/`stop` (design §5.8.1). It
 *   only detaches this stub from its connection (drops its subscriptions,
 *   replica mirroring and reverse handlers) and never reaches Rust, because
 *   the Rust service outlives the Node child and serves the next connection.
 * Reverse members (callbacks over Node state) are served to Rust as
 * `<service>.<name>`.
 */
import type { RustErrorFactory, RustRpcClient } from './rpcClient.js';

/** Method and notification name of a service's replica state. */
export const REPLICA_METHOD = '$replica';
/** Below every replica version Rust sends (they start at 0). */
const NO_VERSION = -1;

export type MemberSpec =
  | {
      readonly kind: 'rpc';
      /** Deadline of this member; omitted: the client default; null: none (waits for pipe loss). */
      readonly deadlineMs?: number | null;
      readonly fireAndForget?: boolean;
    }
  | { readonly kind: 'replica' }
  | { readonly kind: 'event'; readonly notification: string }
  | { readonly kind: 'detach' };

export interface StubSpec<T> {
  /** Every member of `T` needs a kind, so a member added to the interface fails tsc here. */
  readonly members: { readonly [K in keyof T]-?: MemberSpec };
  /** Reverse handlers take the positional params Rust sends. */
  readonly reverse?: Readonly<Record<string, (...args: any[]) => unknown>>;
  /** TS classes service errors are rebuilt into, by Rust class name. */
  readonly errors?: Readonly<Record<string, RustErrorFactory>>;
}

const readiness = new WeakMap<object, Promise<void>>();

/** Resolves once the stub's replica holds its first full snapshot. */
export function stubReady(stub: object): Promise<void> {
  return readiness.get(stub) ?? Promise.resolve();
}

export function createRustStub<T extends object>(
  name: string,
  spec: StubSpec<T>,
  client: RustRpcClient,
): T {
  const context: StubContext = { service: name, client, mirror: {}, detachers: new Set() };
  const stub: Record<string, unknown> = {};
  for (const [member, memberSpec] of Object.entries(spec.members) as [string, MemberSpec][]) {
    stub[member] = buildMember(context, member, memberSpec);
  }
  for (const [method, handler] of Object.entries(spec.reverse ?? {})) {
    const unhandle = client.handle(`${name}.${method}`, (params) =>
      Array.isArray(params) ? handler(...params) : handler(params),
    );
    context.detachers.add(unhandle);
  }
  if (spec.errors) client.registerErrors(spec.errors);
  const ready = startReplica(context, spec);
  // Nobody may await stubReady(); a failed first fetch must not crash Node.
  ready.catch((error: unknown) =>
    console.error(`[Pixel Agents] rust ${name} replica fetch failed: ${(error as Error).message}`),
  );
  readiness.set(stub, ready);
  return stub as T;
}

/** What the members of one stub share. */
interface StubContext {
  readonly service: string;
  readonly client: RustRpcClient;
  readonly mirror: Record<string, unknown>;
  /** Undo functions of everything the stub registered on the client. */
  readonly detachers: Set<() => void>;
}

function buildMember(context: StubContext, member: string, spec: MemberSpec): unknown {
  const { service, client, mirror, detachers } = context;
  switch (spec.kind) {
    case 'replica':
      return () => mirror[member];
    case 'event':
      return (listener: (params: unknown) => void) => {
        const unsubscribe = client.onNotification(`${service}.${spec.notification}`, listener);
        detachers.add(unsubscribe);
        return () => {
          detachers.delete(unsubscribe);
          unsubscribe();
        };
      };
    case 'detach':
      return () => {
        for (const undo of [...detachers]) undo();
        detachers.clear();
      };
    case 'rpc':
      return (...args: unknown[]) => {
        const call = client.call(`${service}.${member}`, args, spec.deadlineMs);
        if (!spec.fireAndForget) return call;
        call.catch((error: unknown) =>
          console.error(
            `[Pixel Agents] rust ${service}.${member} failed: ${(error as Error).message}`,
          ),
        );
        return undefined;
      };
  }
}

/**
 * Mirrors replica state; resolves after the first full snapshot. Rust sends
 * `{version, state}` both ways; a snapshot reply is settled a microtask after
 * later lines were handled, so one older than the applied version is dropped.
 */
function startReplica<T>(context: StubContext, spec: StubSpec<T>): Promise<void> {
  const { service, client, mirror, detachers } = context;
  const members = Object.values(spec.members) as MemberSpec[];
  if (!members.some((member) => member.kind === 'replica')) return Promise.resolve();
  let applied = NO_VERSION;
  const apply = (payload: unknown) => {
    const { version, state } = (payload ?? {}) as { version?: unknown; state?: unknown };
    if (typeof version !== 'number' || version < applied) return;
    applied = version;
    Object.assign(mirror, state);
  };
  detachers.add(client.onNotification(`${service}.${REPLICA_METHOD}`, apply));
  const refetch = async () => {
    // A restarted Rust process counts from 0 again; lines after this request are newer anyway.
    applied = NO_VERSION;
    apply(await client.call(`${service}.${REPLICA_METHOD}`));
  };
  detachers.add(
    client.onResync(() => {
      refetch().catch((error: unknown) =>
        console.error(`[Pixel Agents] rust ${service} resync failed: ${(error as Error).message}`),
      );
    }),
  );
  return refetch();
}
