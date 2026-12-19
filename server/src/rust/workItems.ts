/**
 * Slice 8, work items (task 3.7, token `workItems`, design §12b.3): the Rust stub factory.
 * Undefined until the slice lands. Seam: `startWorkItems` (`workspaceCompanyHost.ts`).
 */
import type { WorkItemService } from '../company/workItems/workItemService.js';
import type { WorkItemWiring, WorkItemWiringOptions } from '../company/workItems/workItemWiring.js';
import type { RustRpcClient } from './rpcClient.js';

export type WorkItemServicePort = WorkItemService;

export const rustWorkItems:
  | ((client: RustRpcClient) => (options: WorkItemWiringOptions) => Promise<WorkItemWiring>)
  | undefined = undefined;
