import { describe, expect, it } from 'vitest';

import type { ProjectTreeNode } from '../../core/src/messages.js';
import { faceIds } from '../src/company/projects/faceIds.js';
import { sessionFaceHue } from '../src/company/projects/projectTreeView.js';

const node = (fields: Partial<ProjectTreeNode>): ProjectTreeNode =>
  ({ id: 'n', kind: 'session', name: 'x', ...fields }) as ProjectTreeNode;

describe('faceIds', () => {
  it('gives a Board session and a herdr pane the colour their face has in the project tree', () => {
    const ids = faceIds([
      node({ id: 'n1', sessionId: 'omp-1', boardSessionId: 'board-1' }),
      node({ id: 'n2', sessionId: 'claude-2', herdrPaneId: 'w1:p2' }),
      node({ id: 'n3', herdrPaneId: 'w1:p3' }),
    ]);
    expect([ids.get('board-1'), ids.get('w1:p2'), ids.get('w1:p3')]).toEqual([
      'omp-1',
      'claude-2',
      'n3',
    ]);
    expect(sessionFaceHue(ids.get('board-1') ?? '')).toBe(sessionFaceHue('omp-1'));
  });

  it('knows nothing of a session the tree does not hold', () => {
    expect(faceIds([node({ kind: 'folder', id: 'f' })]).size).toBe(0);
  });
});
