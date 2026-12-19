/**
 * Slice 9, squad (task 3.8, token `squad`, design §12b.3): the Rust stub factory. Undefined until
 * the slice lands. Seam: `startSquad` (`workspaceCompanyHost.ts`).
 */
import type { SquadService } from '../company/squad/squadService.js';
import type { SquadWiring, SquadWiringOptions } from '../company/squad/squadWiring.js';
import type { RustRpcClient } from './rpcClient.js';

export type SquadServicePort = SquadService;

export const rustSquad:
  ((client: RustRpcClient) => (options: SquadWiringOptions) => Promise<SquadWiring>) | undefined =
  undefined;
