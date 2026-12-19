/**
 * Slice 8, work items (task 3.7, token `workItems`, design §12b.3): the Rust stub factory.
 * Seam: `startWorkItems` (`workspaceCompanyHost.ts`).
 */
import type {
  CompanyWorkItemsMessage,
  SquadSettings,
  WorkItem,
  WorkItemAssignee,
  WorkItemVerdict,
} from '../../../core/src/messages.js';
import type { WorkItemDraft } from '../company/workItems/workItemModel.js';
import type { WorkItemCommand } from '../company/workItems/workItemService.js';
import type { WorkItemWiring, WorkItemWiringOptions } from '../company/workItems/workItemWiring.js';
import type { RustRpcClient } from './rpcClient.js';

/** The item fields a create or an assign may name. */
type ItemFields = Pick<WorkItemDraft, 'repo' | 'role' | 'areas' | 'agent'>;

/**
 * What the board reaches of one folder's work items (design §12b.4.8). Node's `WorkItemService`
 * satisfies it structurally; the Rust stub serves the reads from a replica (R), the listeners from
 * notifications (E) and every command as a call (C).
 */
export interface WorkItemServicePort {
  snapshot(): CompanyWorkItemsMessage;
  get(id: string): WorkItem | undefined;
  findOpen(sequence: number): WorkItem | undefined;
  archivedItems(): WorkItem[];
  currentSettings(): SquadSettings;
  onChange(listener: () => void): () => void;
  onItemSettled(listener: (item: WorkItem) => void): () => void;
  create(command: WorkItemCommand & Omit<WorkItemDraft, 'dependsOnDrafts'>): Promise<string>;
  createWorkItems(
    drafts: readonly WorkItemDraft[],
    options: { squadRunId: string },
  ): Promise<string[]>;
  assign(
    command: WorkItemCommand & { id: string; assignee: WorkItemAssignee } & ItemFields,
  ): Promise<void>;
  followUp(command: WorkItemCommand & { id: string; text: string }): Promise<void>;
  mark(command: WorkItemCommand & { id: string; verdict: WorkItemVerdict }): Promise<void>;
  pushToCloud(command: WorkItemCommand & { id: string }): Promise<void>;
  pullCloud(command: WorkItemCommand & { id: string }): Promise<void>;
  closeCloudIssue(command: WorkItemCommand & { issue: number }): Promise<void>;
  cancel(command: WorkItemCommand & { id: string; keepWorktree?: boolean }): Promise<void>;
  note(command: WorkItemCommand & { id: string; text: string }): Promise<void>;
  judgeAgain(command: WorkItemCommand & { id: string }): Promise<void>;
  cleanWorktree(command: WorkItemCommand & { id: string }): Promise<void>;
  setDependencies(
    command: WorkItemCommand & { id: string; dependsOn: readonly string[] },
  ): Promise<void>;
  setRole(
    command: WorkItemCommand & { agent: WorkItemAssignee; description: string },
  ): Promise<void>;
  setSettings(command: WorkItemCommand & { settings: SquadSettings }): Promise<void>;
  restore(id: string): Promise<void>;
  checkClaude(): Promise<void>;
  reconcileNow(): Promise<void>;
  refreshDeliveries(): Promise<void>;
  /** Void: it never rejects (design §12b.1 rule 3). */
  scheduleReconcile(): void;
}

export const rustWorkItems:
  | ((client: RustRpcClient) => (options: WorkItemWiringOptions) => Promise<WorkItemWiring>)
  | undefined = undefined;
