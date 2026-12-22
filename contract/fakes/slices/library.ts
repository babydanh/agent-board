/** Fakes the `library` slice's contract tests install: the CLIs the account, MCP and storage reads run. */
import type { SliceFakes } from '../../src/fakes.js';

export const fakes: SliceFakes = { programs: ['claude', 'agy', 'ov'] };
