/**
 * removing: workers on their way out. Taken away with one press, a worker leaves only after ten
 * seconds in which it can be taken back. The wait is the page's own: closed meanwhile, it removes
 * nobody.
 */

import type { OrchestraClient } from '../../orchestra/client.js';

/** The bar in tiles.css runs as long. */
const UNDO_MS = 10_000;
const TAKEN = 'Vừa nhận việc nên không gỡ.';

export interface Leaving {
  /** Without it, it stayed, and `error` says why. */
  waits: boolean;
  error: string;
}

class Removing {
  private state: Readonly<Record<string, Leaving>> = {};
  private readonly timers = new Map<string, ReturnType<typeof setTimeout>>();
  private readonly listeners = new Set<() => void>();
  private readonly client: OrchestraClient;

  constructor(client: OrchestraClient) {
    this.client = client;
  }

  readonly getState = () => this.state;
  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  private put(id: string, leaving?: Leaving): void {
    const others = Object.entries(this.state).filter(([one]) => one !== id);
    this.state = Object.fromEntries(leaving ? [...others, [id, leaving]] : others);
    for (const listener of this.listeners) listener();
  }

  start(id: string): void {
    if (this.timers.has(id)) return;
    this.timers.set(
      id,
      setTimeout(() => void this.leave(id), UNDO_MS),
    );
    this.put(id, { waits: true, error: '' });
  }

  undo(id: string): void {
    clearTimeout(this.timers.get(id));
    this.timers.delete(id);
    this.put(id);
  }

  private async leave(id: string): Promise<void> {
    this.timers.delete(id);
    const state = this.client.getState().orchestras.find((one) => one.id === id)?.state;
    if (state === undefined) return this.put(id);
    if (state === 'running' || state === 'asking')
      return this.put(id, { waits: false, error: TAKEN });
    const result = await this.client.send({ type: 'remove', id });
    this.put(id, result.ok ? undefined : { waits: false, error: result.message });
  }
}

const all = new WeakMap<OrchestraClient, Removing>();

/** The one of this page's client: a tile that is drawn anew finds its wait again. */
export function removingOf(client: OrchestraClient): Removing {
  const known = all.get(client) ?? new Removing(client);
  all.set(client, known);
  return known;
}
