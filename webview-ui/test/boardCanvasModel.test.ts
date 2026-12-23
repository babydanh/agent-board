import { describe, expect, it } from 'vitest';

import type { HerdrAgent, ProjectTreeNode, WorkItem } from '../../core/src/messages.js';
import type { Orchestra } from '../../core/src/orchestra.js';
import {
  buildCanvas,
  type CanvasInput,
  type CanvasItem,
} from '../src/company/canvas/canvasModel.js';
import { emptyCompanyState } from '../src/company/companyState.js';
import { cloudNodeId } from '../src/company/fleet/cloudNodes.js';
import { session } from './companyFixtures.js';

const node = (
  id: string,
  kind: ProjectTreeNode['kind'],
  parentId?: string,
  extra: Partial<ProjectTreeNode> = {},
): ProjectTreeNode => ({
  id,
  kind,
  name: id,
  ...(parentId === undefined ? {} : { parentId }),
  ...extra,
});

const agent = (paneId: string, extra: Partial<HerdrAgent> = {}): HerdrAgent => ({
  paneId,
  kind: 'omp',
  status: 'working',
  workspaceId: 'w',
  ...extra,
});

const item = (id: string, extra: Partial<WorkItem> = {}): WorkItem => ({
  id,
  text: `việc ${id}`,
  assignee: { kind: 'auto' },
  status: 'running',
  sequence: 1,
  priority: 1,
  dependsOn: [],
  createdAt: '2026-10-02T10:00:00.000Z',
  updatedAt: '2026-10-02T10:00:00.000Z',
  history: [],
  ...extra,
});

const tree = [
  node('shop', 'project'),
  node('shop-folder', 'folder', 'shop', { path: 'V:\\work\\shop' }),
  node('bot', 'project'),
  node('bot-folder', 'folder', 'bot', { path: 'V:/work/bot' }),
];

function build(extra: Partial<CanvasInput> = {}) {
  return buildCanvas({
    state: emptyCompanyState(),
    nodes: tree,
    conductors: [],
    unfolded: new Set(),
    awake: new Set(),
    selection: { sessionId: null, paneId: null },
    ...extra,
  });
}

/** Every item of a group, parents before children, as "parent>child" names. */
function names(items: readonly CanvasItem[], above = ''): string[] {
  return items.flatMap((entry) => {
    const own = `${above}${entry.kind === 'face' ? entry.face.name : entry.work.text}`;
    return [own, ...names(entry.children, `${own}>`)];
  });
}

describe('buildCanvas', () => {
  it('makes one group per project, an empty one included', () => {
    expect(build().map((group) => [group.id, group.items.length])).toEqual([
      ['shop', 0],
      ['bot', 0],
    ]);
  });

  it('draws a session with its state, model and last live line', () => {
    const state = emptyCompanyState();
    state.sessions['s1'] = session({ id: 's1', effectiveModel: 'anthropic/claude-opus-5.6:high' });
    state.sessionLogs['s1'] = {
      entries: [{ text: 'đang  sửa giỏ hàng' }],
    } as unknown as (typeof state.sessionLogs)[string];
    const [shop] = build({
      state,
      nodes: [
        ...tree,
        node('n1', 'session', 'shop-folder', {
          name: 'Giỏ hàng',
          state: 'running',
          sessionId: 'native',
          boardSessionId: 's1',
        }),
      ],
    });
    const first = shop?.items[0];
    expect(first?.kind === 'face' && first.face).toMatchObject({
      name: 'Giỏ hàng',
      mood: 'work',
      stateLabel: 'đang chạy',
      model: 'claude-opus-5.6',
      live: 'đang sửa giỏ hàng',
      cloud: false,
    });
  });

  it('puts a subagent under the session that spawned it', () => {
    const [shop] = build({
      nodes: [
        ...tree,
        node('cha', 'session', 'shop-folder', { state: 'running', sessionId: 'a' }),
        node('con', 'session', 'shop-folder', {
          state: 'running',
          sessionId: 'b',
          parentSessionId: 'a',
        }),
      ],
    });
    expect(names(shop?.items ?? [])).toEqual(['cha', 'cha>con']);
  });

  it('folds a resting session, and keeps it out while it is awake, chosen or its group unfolded', () => {
    const nodes = [
      ...tree,
      node('nghi', 'session', 'shop-folder', { state: 'idle', sessionId: 'i' }),
    ];
    const shop = (extra: Partial<CanvasInput> = {}) => build({ nodes, ...extra })[0];
    expect(shop()?.items).toEqual([]);
    expect(shop()?.resting.map((face) => face.name)).toEqual(['nghi']);
    expect(names(shop({ awake: new Set(['nghi']) })?.items ?? [])).toEqual(['nghi']);
    expect(names(shop({ unfolded: new Set(['shop']) })?.items ?? [])).toEqual(['nghi']);
    expect(names(shop({ selection: { sessionId: 'i', paneId: null } })?.items ?? [])).toEqual([
      'nghi',
    ]);
  });

  it('keeps a resting parent in sight while its subagent works', () => {
    const [shop] = build({
      nodes: [
        ...tree,
        node('cha', 'session', 'shop-folder', { state: 'idle', sessionId: 'a' }),
        node('con', 'session', 'shop-folder', {
          state: 'running',
          sessionId: 'b',
          parentSessionId: 'a',
        }),
      ],
    });
    expect(names(shop?.items ?? [])).toEqual(['cha', 'cha>con']);
    expect(shop?.resting).toEqual([]);
  });

  it('leaves out ended sessions, which the history lists', () => {
    const [shop] = build({
      nodes: [...tree, node('tat', 'session', 'shop-folder', { state: 'ended' })],
    });
    expect([shop?.items, shop?.resting, shop?.total]).toEqual([[], [], 0]);
  });

  it('adds the panes and board sessions the tree does not hold, by their folder', () => {
    const state = emptyCompanyState();
    state.herdr = {
      ...state.herdr,
      loaded: true,
      available: true,
      agents: [
        agent('p1', { name: 'trong cây' }),
        agent('p2', { name: 'của bot', cwd: 'v:\\work\\bot\\api' }),
        agent('p3', { name: 'lạc', cwd: 'V:/work/botany' }),
      ],
    };
    state.sessions['s9'] = session({ id: 's9', name: 'Chat', cwd: 'V:/work/shop' });
    const groups = build({
      state,
      nodes: [
        ...tree,
        node('n', 'session', 'shop-folder', { state: 'running', herdrPaneId: 'p1' }),
      ],
    });
    expect(groups.map((group) => [group.name, names(group.items)])).toEqual([
      ['shop', ['n', 'Chat']],
      ['bot', ['của bot']],
      ['Ngoài dự án', ['lạc']],
    ]);
  });

  it('gives a cloud agent the cloud face', () => {
    const [shop] = build({
      nodes: [
        ...tree,
        node(cloudNodeId('danh', 'sua-loi'), 'session', 'shop-folder', {
          name: 'Sửa lỗi',
          state: 'working',
        }),
      ],
    });
    const first = shop?.items[0];
    expect(first?.kind === 'face' && first.face.cloud).toBe(true);
  });

  it('hangs open work on the agent that has it, and the rest on the project', () => {
    const state = emptyCompanyState();
    state.workItems['V:/work/shop'] = {
      ...emptyWork(),
      items: [
        item('của p1', { assignee: { kind: 'herdr', paneId: 'p1' } }),
        item('chờ', { status: 'queued', sequence: 2 }),
        item('xong', { status: 'done', sequence: 3 }),
      ],
    };
    state.viewMode = 'all';
    const [shop] = build({
      state,
      nodes: [...tree, node('n', 'session', 'shop-folder', { state: 'idle', herdrPaneId: 'p1' })],
    });
    expect(names(shop?.items ?? [])).toEqual(['n', 'n>việc của p1', 'việc chờ']);
  });

  it('puts a conductor first in the project of its folder, with its jobs under it', () => {
    const conductor: Orchestra = {
      id: 'o1',
      name: 'Nhạc trưởng Bot',
      folder: 'V:/work/bot',
      look: 0,
      state: 'running',
      jobs: [{ id: 'j1', title: 'Viết test', after: [], state: 'run', tail: ['npm test'] }],
      chat: [],
    };
    const groups = build({
      conductors: [
        conductor,
        { ...conductor, id: 'o2', name: 'Khách', folder: 'D:/khac', jobs: [] },
      ],
    });
    expect(groups.map((group) => names(group.items))).toEqual([
      [],
      ['Nhạc trưởng Bot', 'Nhạc trưởng Bot>Viết test'],
      ['Khách'],
    ]);
    const job = groups[1]?.items[0]?.children[0];
    expect(job?.kind === 'face' && job.face).toMatchObject({ mood: 'work', live: 'npm test' });
  });

  it('shows one project when one is chosen', () => {
    expect(build({ onlyProject: 'bot' }).map((group) => group.id)).toEqual(['bot']);
  });

  it('counts who works and who waits on the user', () => {
    const [shop] = build({
      nodes: [
        ...tree,
        node('a', 'session', 'shop-folder', { state: 'running' }),
        node('b', 'session', 'shop-folder', { state: 'waiting_input' }),
        node('c', 'session', 'shop-folder', { state: 'sleeping' }),
      ],
    });
    expect([shop?.total, shop?.working, shop?.waiting]).toEqual([3, 1, 1]);
  });
});

function emptyWork() {
  return {
    revision: 1,
    items: [],
    settings: null,
    repos: [],
    agents: [],
    cloudIssues: [],
    parkedSessionIds: [],
    claudeStatus: null,
    claudeMcpServers: [],
  } as unknown as ReturnType<typeof emptyCompanyState>['workItems'][string];
}
