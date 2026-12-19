/**
 * Slice 4, library (task 3.4, token `library`, design §12b.3): the Rust stub factory. Undefined
 * until the slice lands. An F family: the stub answers through the socket's own `send`.
 */
import type { LibraryCommandContext } from '../library/handler.js';
import type { RustRpcClient } from './rpcClient.js';
import type { MessageFamily } from './slices.js';

export interface LibrarySeam extends MessageFamily<LibraryCommandContext> {
  resolveProofPath(proofId: string): Promise<string>;
}

export const rustLibrary: ((client: RustRpcClient) => LibrarySeam) | undefined = undefined;
