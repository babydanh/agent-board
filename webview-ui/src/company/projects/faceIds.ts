import { createContext } from 'react';

import type { ProjectTreeNode } from '../../../../core/src/messages.js';

/**
 * The id each Board session and herdr pane takes its face's colour from: the one its node of the
 * project tree has, so one session wears one face on the canvas, in the lists and on the cards.
 */
export function faceIds(nodes: readonly ProjectTreeNode[]): ReadonlyMap<string, string> {
  const ids = new Map<string, string>();
  for (const node of nodes) {
    if (node.kind !== 'session') continue;
    const face = node.sessionId ?? node.id;
    if (node.boardSessionId !== undefined) ids.set(node.boardSessionId, face);
    if (node.herdrPaneId !== undefined) ids.set(node.herdrPaneId, face);
  }
  return ids;
}

/** Given by the shell; an agent it does not hold is coloured by its own id. */
export const FaceIdsContext = createContext<ReadonlyMap<string, string>>(new Map());
