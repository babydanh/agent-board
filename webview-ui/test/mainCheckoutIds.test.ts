import { describe, expect, it } from 'vitest';

import type { ProjectTreeNode } from '../../core/src/messages.js';
import { folderRepoNames } from '../src/company/fleet/cloudFolders.js';
import { checkoutPathFor } from '../src/company/projects/projectNodeTargets.js';
import { buildAgentTree } from '../src/company/projects/projectTreeView.js';

// The server names a repository and its main checkout by the same path (always so on unix).
const node = (id: string, kind: ProjectTreeNode['kind'], parentId?: string, path?: string) =>
  ({ id, kind, name: id, parentId, path }) as ProjectTreeNode;

const nodes: ProjectTreeNode[] = [
  node('project', 'project'),
  node('folder', 'folder', 'project', '/work'),
  node('/work/repo', 'repository', 'folder', '/work/repo'),
  node('/work/repo', 'checkout', '/work/repo', '/work/repo'),
  { ...node('s1', 'session', '/work/repo', '/work/repo/src'), sessionId: 's1' },
];

describe('a repository and its main checkout sharing an id', () => {
  it('puts the session under its repository instead of walking forever', () => {
    const repo = buildAgentTree(nodes)[0]?.children[0]?.children[0];
    expect(repo?.node.kind).toBe('repository');
    expect(repo?.children.map((row) => row.node.id)).toEqual(['s1']);
  });

  it('finds the checkout below the repository', () => {
    expect(checkoutPathFor(nodes, nodes[2]!)).toBe('/work/repo');
  });

  it('still reads the folder names through it', () => {
    expect([...folderRepoNames(nodes, 'project')]).toEqual(expect.arrayContaining(['repo', 'src']));
  });
});
