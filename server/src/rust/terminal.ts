/**
 * Slice 5, legacy terminal (task 3.5a, token `terminal`, design §12b.3): the Rust stub factory.
 * Undefined until the slice lands. Consumers type the manager and its sessions with these aliases,
 * which the slice narrows to its own interface.
 */
import type { PtySession, PtySessionManager } from '../terminal/ptySessionManager.js';
import type { RustRpcClient } from './rpcClient.js';

export type PtySessionManagerPort = PtySessionManager;

/** A session; `onReplay` is a whole-screen redraw (Rust's blink buffer overflowed, §12b.4.5). */
export type PtySessionPort = PtySession & {
  onReplay?(listener: (snapshot: { data: string; cols: number; rows: number }) => void): () => void;
};

export const rustTerminal: ((client: RustRpcClient) => PtySessionManagerPort) | undefined =
  undefined;
