import type { WorkItemServicePort } from '../rust/workItems.js';

const workItemServices = new Map<string, WorkItemServicePort>();

export function registerWorkItemService(
  namespaceDir: string,
  service: WorkItemServicePort,
): () => void {
  workItemServices.set(namespaceDir, service);
  return () => {
    if (workItemServices.get(namespaceDir) === service) workItemServices.delete(namespaceDir);
  };
}

export function registeredWorkItemServices(): readonly WorkItemServicePort[] {
  return [...workItemServices.values()];
}
