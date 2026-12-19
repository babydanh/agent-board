/**
 * Slice 1, process supervisor (task 3.1, token `supervisor`, design §12b.3): the Rust stub
 * factory. Undefined until the slice lands; `checkRustSlices` refuses the token until then.
 * Seam: `CompanyRuntimeDeps.createSupervisor` (`companyRuntime.ts`).
 */
import type { CompanySupervisorPort } from '../company/companyRuntime.js';
import type { RustRpcClient } from './rpcClient.js';

export const rustSupervisor: ((client: RustRpcClient) => () => CompanySupervisorPort) | undefined =
  undefined;
