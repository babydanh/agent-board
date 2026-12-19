/**
 * Slice 6, fleet (task 3.5b, token `fleet`, design §12b.3): the Rust stub factory. Undefined until
 * the slice lands. An F family, plus the agent-route counts and the board's one cloud control.
 */
import type { GitGuardReport } from '../../../core/src/messages.js';
import type { FleetBranchAnalysisSnapshot } from '../fleet/branchAnalysis.js';
import type { CloudControl } from '../fleet/cloudControl.js';
import type { FleetCommandContext } from '../fleet/handler.js';
import type { RustRpcClient } from './rpcClient.js';
import type { MessageFamily } from './slices.js';

export type CloudControlPort = CloudControl;

export interface FleetSeam extends MessageFamily<FleetCommandContext> {
  guardRiskCounts(): Promise<{ red: number; yellow: number }>;
  branchCollisions(): Promise<FleetBranchAnalysisSnapshot>;
  cloud(): CloudControlPort;
  localGuard(): GitGuardReport | null;
}

export const rustFleet: ((client: RustRpcClient) => FleetSeam) | undefined = undefined;
