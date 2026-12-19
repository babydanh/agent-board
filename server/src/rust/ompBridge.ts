/**
 * Slice 2, ompBridge host (task 3.2, token `ompBridge`, design §12b.3): the Rust stub factory.
 * Undefined until the slice lands. Seam: `OmpRunnerOptions.createBridge` (`ompRunner.ts`).
 */
import type { OmpBridgeHandle, OmpBridgeOptions } from '../company/ompBridge.js';
import type { RustRpcClient } from './rpcClient.js';

export const rustOmpBridge:
  ((client: RustRpcClient) => (options: OmpBridgeOptions) => OmpBridgeHandle) | undefined =
  undefined;
