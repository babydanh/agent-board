import { describe, expect, it } from 'vitest';

import type { HerdrAgent, ProjectTreeNode } from '../../core/src/messages.js';
import { type AgentMenuItem, herdrMenuItems, withTreeItems } from '../src/company/agentMenu.js';
import { menuSubjectOf } from '../src/company/canvas/canvasModel.js';
import { emptyCompanyState } from '../src/company/companyState.js';
import { session } from './companyFixtures.js';

const node = (extra: Partial<ProjectTreeNode>): ProjectTreeNode => ({
  id: 'n',
  kind: 'session',
  name: 'n',
  agentKind: 'omp',
  state: 'running',
  ...extra,
});
const labels = (items: readonly AgentMenuItem[]) => items.map((item) => item.label);

describe('the menu of a face', () => {
  it("adds what only the tree offers to a pane's own menu, and repeats nothing", () => {
    const own = herdrMenuItems('V:/work', null, { folder: 'V:/work', privileged: true }, true);
    const all = labels(
      withTreeItems(own, node({ herdrPaneId: 'p1' }), { hasCheckout: true, folderCount: 1 }),
    );
    expect(all).toEqual(expect.arrayContaining([...labels(own), 'Xem thay đổi', 'Tắt phiên…']));
    expect(new Set(all).size).toBe(all.length);
  });

  it('opens on the board session or the pane behind a tree session, else on the tree node', () => {
    const state = emptyCompanyState();
    state.sessions['s1'] = session({ id: 's1' });
    state.herdr.agents = [{ paneId: 'p1' } as HerdrAgent];
    const kindOf = (extra: Partial<ProjectTreeNode>) =>
      menuSubjectOf({ kind: 'node', node: node(extra) }, state, [], false).kind;
    expect(kindOf({ boardSessionId: 's1' })).toBe('session');
    expect(kindOf({ herdrPaneId: 'p1' })).toBe('herdr');
    expect(kindOf({ sessionId: 'elsewhere' })).toBe('projectNode');
  });
});
