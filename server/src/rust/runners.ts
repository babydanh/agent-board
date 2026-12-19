/**
 * Slice 3, runners (task 3.3, token `runners`, design §12b.3): the Rust stub factory. Undefined
 * until the slice lands. Seams: the work-items run ports (`workItemWiring.ts`) and the judge and
 * leader runners (`workspaceCompanyHost.ts`).
 */
import type { AgyRuns } from '../company/agyCode/agyRuns.js';
import type { AgyTurnRunnerOptions } from '../company/agyCode/agyTurnRunner.js';
import type { ClaudeAuthProbe } from '../company/claudeCode/claudeAuth.js';
import type { ClaudeMcpSource } from '../company/claudeCode/claudeMcpSource.js';
import type { ClaudeRuns } from '../company/claudeCode/claudeRuns.js';
import type { ClaudeTurnRunnerOptions } from '../company/claudeCode/claudeTurnRunner.js';
import type { LeaderRunner, OmpLeaderRunnerOptions } from '../company/squad/squadRunner.js';
import type { RustRpcClient } from './rpcClient.js';

/** Every runner the company starts; Node's are today's factories. */
export interface RunnersSeam {
  claudeRuns(): ClaudeRuns;
  agyRuns(): AgyRuns;
  claudeAuth(): ClaudeAuthProbe;
  claudeMcp(): ClaudeMcpSource;
  ompLeader(options: OmpLeaderRunnerOptions): LeaderRunner;
  claudeTurn(options: ClaudeTurnRunnerOptions): LeaderRunner;
  agyTurn(options: AgyTurnRunnerOptions): LeaderRunner;
}

export const rustRunners: ((client: RustRpcClient) => RunnersSeam) | undefined = undefined;
