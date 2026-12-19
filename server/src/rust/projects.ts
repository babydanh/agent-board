/**
 * Slice 7, projects (task 3.6, token `projects`, design §12b.3): the Rust stub factory. Undefined
 * until the slice lands. An F family, plus the runtime `cli.ts` builds for the open folders.
 */
import type { ProjectCommandContext } from '../projects/handler.js';
import type { ProjectRuntime, ProjectRuntimeInput } from '../projects/projectRuntime.js';
import type { AgentState } from '../types.js';
import type { RustRpcClient } from './rpcClient.js';
import type { MessageFamily } from './slices.js';

export type ProjectRuntimePort = ProjectRuntime;

/** What Rust asks Node for: the open folders and the live agents. */
export interface ProjectsNodeSide {
  readonly company: ProjectRuntimeInput['company'];
  agents(): Iterable<AgentState>;
}

export interface ProjectsSeam extends MessageFamily<ProjectCommandContext> {
  runtime(node: ProjectsNodeSide): ProjectRuntimePort;
}

export const rustProjects: ((client: RustRpcClient) => ProjectsSeam) | undefined = undefined;
