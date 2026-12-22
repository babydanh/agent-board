/**
 * The keyed reverse-call answers of the projects stub (task 3.6 review): besides their TTL they
 * are capped in count; only the oldest settled answers go, a running one never does.
 */
import { describe, expect, it } from 'vitest';

import { rustProjects } from '../src/rust/projects.js';
import type { RustRpcClient } from '../src/rust/rpcClient.js';

type Handler = (params: unknown) => unknown;

function fakeClient(): { client: RustRpcClient; handlers: Map<string, Handler> } {
  const handlers = new Map<string, Handler>();
  const client = {
    call: () => Promise.resolve(null),
    handle: (method: string, handler: Handler) => {
      handlers.set(method, handler);
      return () => handlers.delete(method);
    },
    onNotification: () => () => undefined,
    onResync: () => () => undefined,
  };
  return { client: client as unknown as RustRpcClient, handlers };
}

describe('projects stub keyed answers', () => {
  it('TC-PROJ-ANSWERS-01 past the cap the oldest settled answers go; the newest and a running one stay', async () => {
    const factory = rustProjects;
    if (factory === undefined) throw new Error('rustProjects is the placeholder');
    const { client, handlers } = fakeClient();
    const seam = factory(client);
    const runs = new Map<string, number>();
    const workItems = {
      currentSettings: () => ({}),
      setSettings: async ({ requestId }: { requestId: string }) => {
        runs.set(requestId, (runs.get(requestId) ?? 0) + 1);
        if (requestId === 'running') await new Promise(() => undefined);
      },
    };
    const company = { entries: () => [], servicesFor: () => ({ workItems }) };
    seam.runtime({ company: company as never, agents: () => [] });
    const apply = handlers.get('projects.applySettings');
    if (apply === undefined) throw new Error('applySettings is not served');
    const ask = (key: string) =>
      apply({ key, folder: 'C:/work', settings: {} }) as Promise<unknown>;

    void ask('running');
    for (let index = 0; index < 1100; index += 1) await ask(`k${index}`);
    await ask('k0');
    await ask('k1099');
    void ask('running');

    expect(runs.get('k0')).toBe(2);
    expect(runs.get('k1099')).toBe(1);
    expect(runs.get('running')).toBe(1);
  });
});
