/**
 * removing: workers on their way out. Taken away with one press, a worker leaves only after ten
 * seconds in which it can be taken back. The wait is the page's own: closed meanwhile, it removes
 * nobody.
 */

import type { OrchestraClient } from '../../orchestra/client.js';

/** The bar in tiles.css runs as long. */
export const UNDO_MS = 10_000;
const TAKEN = 'Vừa nhận việc nên không gỡ.';
const OPENED = 'Vừa mở cmd nên không gỡ.';

export interface Leaving {
  /** Without it, it stayed, and `error` says why. */
  waits: boolean;
  error: string;
  /** When the wait began. */
  since: number;
}

class Removing {
  private state: Readonly<Record<string, Leaving>> = {};
  private readonly timers = new Map<string, ReturnType<typeof setTimeout>>();
  /** Those whose cmd was open when they were sent away: that does not keep them. */
  private readonly opened = new Set<string>();
  private readonly listeners = new Set<() => void>();
  private readonly client: OrchestraClient;

  constructor(client: OrchestraClient) {
    this.client = client;
    // It lives as long as the client does.
    client.subscribe(() => this.look());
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

  private find(id: string) {
    return this.client.getState().orchestras.find((one) => one.id === id);
  }

  /** One that is given work or whose cmd opens meanwhile stays. */
  private look(): void {
    for (const id of [...this.timers.keys()]) {
      const one = this.find(id);
      if (!one?.screen) this.opened.delete(id);
      if (one?.state === 'running' || one?.state === 'asking') this.stay(id, TAKEN);
      else if (one?.screen && !this.opened.has(id)) this.stay(id, OPENED);
    }
  }

  private stay(id: string, error: string): void {
    clearTimeout(this.timers.get(id));
    this.timers.delete(id);
    this.opened.delete(id);
    this.put(id, { waits: false, error, since: 0 });
  }

  start(id: string): void {
    if (this.timers.has(id)) return;
    if (this.find(id)?.screen) this.opened.add(id);
    this.timers.set(
      id,
      setTimeout(() => void this.leave(id), UNDO_MS),
    );
    this.put(id, { waits: true, error: '', since: Date.now() });
  }

  undo(id: string): void {
    clearTimeout(this.timers.get(id));
    this.timers.delete(id);
    this.opened.delete(id);
    this.put(id);
  }

  private async leave(id: string): Promise<void> {
    this.timers.delete(id);
    this.opened.delete(id);
    if (!this.find(id)) return this.put(id);
    const result = await this.client.send({ type: 'remove', id });
    this.put(id, result.ok ? undefined : { waits: false, error: result.message, since: 0 });
  }
}

const all = new WeakMap<OrchestraClient, Removing>();

/** The one of this page's client: a tile that is drawn anew finds its wait again. */
export function removingOf(client: OrchestraClient): Removing {
  const known = all.get(client) ?? new Removing(client);
  all.set(client, known);
  return known;
}
