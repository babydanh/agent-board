import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import type {
  Orchestra,
  OrchestraClientMessage,
  OrchestraJob,
  OrchestraServerMessage,
} from '../../../core/src/orchestra.js';
import { OrchestraClient } from '../../src/orchestra/client.js';

const contract = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  '../../../contract/orchestra',
);

function fixture<T>(name: string): T {
  return JSON.parse(readFileSync(path.join(contract, name), 'utf8')) as T;
}

export const serverMessages = (): OrchestraServerMessage[] => fixture('server-messages.json');
export const clientMessages = (): OrchestraClientMessage[] => fixture('client-messages.json');

/** The conductor of the contract's snapshot. */
export function sample(): Orchestra {
  const first = serverMessages()[0];
  if (first.type !== 'snapshot') throw new Error('the first fixture is the snapshot');
  return first.orchestras[0];
}

export const job = (id: string, after: string[] = [], x: Partial<OrchestraJob> = {}) =>
  ({ id, title: `Việc ${id}`, after, state: 'run', tail: [], ...x }) satisfies OrchestraJob;

/** The part of a browser WebSocket the client uses, driven by the test. */
export class FakeSocket {
  static readonly OPEN = 1;
  readyState = 0;
  sent: string[] = [];
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: string }) => void) | null = null;
  onclose: ((event: { code: number }) => void) | null = null;

  send(text: string): void {
    this.sent.push(text);
  }
  open(): void {
    this.readyState = 1;
    this.onopen?.();
  }
  /** 1006 is what a browser says of a connection that was cut. */
  drop(code = 1006): void {
    this.readyState = 3;
    this.onclose?.({ code });
  }
  receive(message: OrchestraServerMessage): void {
    this.onmessage?.({ data: JSON.stringify(message) });
  }
  messages(): OrchestraClientMessage[] {
    return this.sent.map((text) => JSON.parse(text) as OrchestraClientMessage);
  }
}

export function connect(snapshot?: Orchestra[]) {
  const sockets: FakeSocket[] = [];
  const client = new OrchestraClient(() => {
    const socket = new FakeSocket();
    sockets.push(socket);
    return socket as unknown as WebSocket;
  });
  client.connect();
  if (snapshot) {
    sockets[0].open();
    sockets[0].receive({ type: 'snapshot', orchestras: snapshot });
  }
  return { client, sockets, last: () => sockets[sockets.length - 1] };
}
