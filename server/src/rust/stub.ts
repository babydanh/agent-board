/**
 * Stubs that stand in for a Node service once it runs in Rust (design §5.2,
 * §5.5). Each interface member is served one way:
 * - `rpc`: an async method becomes a call `<service>.<member>` with the
 *   arguments as a positional array;
 * - `replica`: a synchronous read served from a local mirror that Rust keeps
 *   current with `<service>.$replica` notifications (full refetch at start, on
 *   rpc.resync and after a reconnect);
 * - `event`: `onX(listener)` subscribes to `<service>.<notification>`. Rust
 *   sends the replica update before the event, so listeners see the new state.
 * Reverse members (callbacks over Node state) are served to Rust as
 * `<service>.<name>`.
 */
import type { RustErrorFactory, RustRpcClient } from './rpcClient.js';

/** Method and notification name of a service's replica state. */
export const REPLICA_METHOD = '$replica';

export type MemberSpec =
  | { readonly kind: 'rpc'; readonly timeoutMs?: number; readonly fireAndForget?: boolean }
  | { readonly kind: 'replica' }
  | { readonly kind: 'event'; readonly notification: string };

export interface StubSpec<T> {
  readonly members: { readonly [K in keyof T]?: MemberSpec };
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
  const mirror: Record<string, unknown> = {};
  const stub: Record<string, unknown> = {};
  for (const [member, memberSpec] of Object.entries(spec.members) as [
    string,
    MemberSpec | undefined,
  ][]) {
    if (memberSpec) stub[member] = buildMember(name, member, memberSpec, client, mirror);
  }
  for (const [method, handler] of Object.entries(spec.reverse ?? {})) {
    client.handle(`${name}.${method}`, (params) =>
      Array.isArray(params) ? handler(...params) : handler(params),
    );
  }
  if (spec.errors) client.registerErrors(spec.errors);
  readiness.set(stub, startReplica(name, spec, client, mirror));
  return stub as T;
}

function buildMember(
  service: string,
  member: string,
  spec: MemberSpec,
  client: RustRpcClient,
  mirror: Record<string, unknown>,
): unknown {
  switch (spec.kind) {
    case 'replica':
      return () => mirror[member];
    case 'event':
      return (listener: (params: unknown) => void) =>
        client.onNotification(`${service}.${spec.notification}`, listener);
    case 'rpc':
      return (...args: unknown[]) => {
        const call = client.call(`${service}.${member}`, args, spec.timeoutMs);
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

/** Mirrors replica state; resolves after the first full snapshot. */
function startReplica<T>(
  service: string,
  spec: StubSpec<T>,
  client: RustRpcClient,
  mirror: Record<string, unknown>,
): Promise<void> {
  const members = Object.values(spec.members) as (MemberSpec | undefined)[];
  if (!members.some((member) => member?.kind === 'replica')) return Promise.resolve();
  client.onNotification(`${service}.${REPLICA_METHOD}`, (state) => Object.assign(mirror, state));
  const refetch = async () => {
    Object.assign(mirror, await client.call(`${service}.${REPLICA_METHOD}`));
  };
  client.onResync(() => {
    refetch().catch((error: unknown) =>
      console.error(`[Pixel Agents] rust ${service} resync failed: ${(error as Error).message}`),
    );
  });
  return refetch();
}
