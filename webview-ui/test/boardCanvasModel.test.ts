import { describe, expect, it } from 'vitest';

import type { HerdrAgent, ProjectTreeNode, WorkItem } from '../../core/src/messages.js';
import type { Orchestra } from '../../core/src/orchestra.js';
import {
  asksForChanges,
  asksOutOfSight,
  buildCanvas,
  type CanvasInput,
  type CanvasItem,
  conductorOf,
  facesIn,
  leadFirst,
  ledFirst,
  spokenGroups,
} from '../src/company/canvas/canvasModel.js';
import { childName } from '../src/company/canvas/childName.js';
import { emptyCompanyState } from '../src/company/companyState.js';
import { cloudNodeId } from '../src/company/fleet/cloudNodes.js';
import { question, session } from './companyFixtures.js';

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

  it('puts the frames with a conductor first, where the first view looks', () => {
    const conductors = [
      {
        id: 'o',
        name: 'Hoa Mi',
        folder: 'V:/work/bot',
        look: 0,
        state: 'idle',
        jobs: [],
        chat: [],
      },
    ] as unknown as Orchestra[];
    expect(ledFirst(build({ conductors })).map((group) => group.id)).toEqual(['bot', 'shop']);
  });

  it('gathers ordinary sessions behind the frame once a conductor is there', () => {
    const state = emptyCompanyState();
    state.herdr.agents = [
      agent('busy', { cwd: 'V:/work/shop' }),
      agent('stuck', { cwd: 'V:/work/shop', status: 'blocked' }),
    ];
    const conductors = [
      {
        id: 'o',
        name: 'Hoa Mi',
        folder: 'V:/work/shop',
        look: 0,
        state: 'idle',
        jobs: [],
        chat: [],
      },
    ] as unknown as Orchestra[];
    const sight = (extra: Partial<CanvasInput>) => {
      const [shop] = build({ state, ...extra });
      return [shop?.items.map((one) => one.key.split(':')[0]), shop?.resting.length];
    };
    // Alone, a working session has its card, as before.
    expect(sight({})[1]).toBe(0);
    // Beside a conductor only what needs the user stays; the conductor comes first.
    expect(sight({ conductors })).toEqual([['conductor', 'herdr'], 1]);
    expect(sight({ conductors, unfolded: new Set(['shop']) })[1]).toBe(0);
    // Having been seen at work before the conductors loaded does not keep its card out.
    expect(sight({ conductors, awake: new Set(['herdr:busy']) })[1]).toBe(1);
  });

  it('names a herdr session by its agent, else its folder, never by its first command', () => {
    const state = emptyCompanyState();
    const title = 'Phiên mới cho dự án shop';
    state.herdr.agents = [
      agent('p1', { cwd: 'V:/work/shop/api', title }),
      agent('p2', { cwd: 'V:/work/shop/web', title, name: 'thợ web' }),
    ];
    const [shop] = build({ state });
    expect(names(shop?.items ?? []).sort()).toEqual(['api', 'thợ web']);
    // The same for a session the tree lists with that pane.
    const listed = node('n1', 'session', 'shop-folder', {
      name: title,
      state: 'running',
      herdrPaneId: 'p1',
    });
    const [again] = build({ state, nodes: [...tree, listed] });
    expect(names(again?.items ?? []).sort()).toEqual(['api', 'thợ web']);
  });

  it('frames a conductor by its own folder, not by the workspace above it', () => {
    const at = (id: string, folder: string) =>
      ({
        id,
        name: id,
        folder,
        look: 0,
        state: 'idle',
        jobs: [],
        chat: [],
      }) as unknown as Orchestra;
    const framed = (conductors: Orchestra[], more: ReturnType<typeof node>[] = []) =>
      build({ nodes: [...tree, ...more], conductors })
        .filter((group) => group.items.length > 0)
        .map((group) => [group.name, group.project ?? group.id]);
    // A plain folder that holds several projects: each gets a frame, under the workspace's entry.
    expect(framed([at('a', 'V:/work/shop/LamThem'), at('b', 'V:\\work\\shop\\test')])).toEqual([
      ['LamThem', 'shop'],
      ['test', 'shop'],
    ]);
    // The workspace itself, and a linked worktree of it, stay in its own frame.
    const own = [at('a', 'V:/work/shop'), at('b', 'V:/work/shop/.claude/worktrees/x')];
    expect(framed(own)).toEqual([['shop', 'shop']]);
    // A workspace that is one repository keeps its subfolders.
    const repo = node('r', 'repository', 'shop-folder', { path: 'V:/work/shop' });
    expect(framed([at('a', 'V:/work/shop/packages/x')], [repo])).toEqual([['shop', 'shop']]);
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

  it('says a tree session waits when its board session has asked something', () => {
    const state = emptyCompanyState();
    state.sessions['s1'] = session({ id: 's1', status: 'busy' });
    state.questions['q'] = question({ sessionId: 's1' });
    const [shop] = build({
      state,
      nodes: [
        ...tree,
        node('n1', 'session', 'shop-folder', { state: 'idle', boardSessionId: 's1' }),
      ],
    });
    expect(shop).toMatchObject({ waiting: 1, items: [{ face: { stateLabel: 'chờ bạn' } }] });
  });

  it('draws the subagents OMP reports when the tree holds none, without a double', () => {
    const state = emptyCompanyState();
    const sub = (id: string, status: 'running' | 'completed') =>
      ({ id, agent: 'explore', task: `việc ${id}`, status, tokens: 1, durationMs: 1 }) as const;
    state.sessions['s1'] = session({
      id: 's1',
      insight: {
        observedAt: '2026-10-02T10:00:00.000Z',
        planMode: 'off',
        subagents: [sub('a', 'running'), sub('b', 'completed')],
      },
    });
    const own = node('cha', 'session', 'shop-folder', {
      state: 'running',
      sessionId: 'x',
      boardSessionId: 's1',
    });
    expect(names(build({ state, nodes: [...tree, own] })[0]?.items ?? [])).toEqual([
      'cha',
      'cha>việc a',
    ]);
    const child = node('con', 'session', 'shop-folder', { state: 'running', parentSessionId: 'x' });
    expect(names(build({ state, nodes: [...tree, own, child] })[0]?.items ?? [])).toEqual([
      'cha',
      'cha>con',
    ]);
  });

  it('files work under the session itself, not under a subagent it reports', () => {
    const state = emptyCompanyState();
    state.sessions['s1'] = session({
      id: 's1',
      insight: {
        observedAt: '2026-10-02T10:00:00.000Z',
        planMode: 'off',
        subagents: [{ id: 'a', agent: 'explore', status: 'running', tokens: 1, durationMs: 1 }],
      },
    });
    state.workItems['V:/work/shop'] = {
      items: [item('w', { assignee: { kind: 'session', sessionId: 's1' } })],
    } as unknown as (typeof state.workItems)[string];
    const nodes = [
      ...tree,
      node('cha', 'session', 'shop-folder', { state: 'running', boardSessionId: 's1' }),
    ];
    expect(names(build({ state, nodes })[0]?.items ?? [])).toEqual([
      'cha',
      'cha>explore',
      'cha>việc w',
    ]);
  });

  it('shows a few pieces of loose work and counts the others', () => {
    const state = emptyCompanyState();
    state.workItems['V:/work/shop'] = {
      items: Array.from({ length: 7 }, (_, i) => item(`w${i}`)),
    } as unknown as (typeof state.workItems)[string];
    const [shop] = build({ state });
    expect(shop?.items).toHaveLength(4);
    expect(shop?.moreWork).toBe(3);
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
      ['Nhạc trưởng Bot', `Nhạc trưởng Bot>${childName('o1', 'j1')}`],
      ['Khách'],
    ]);
    const job = groups[1]?.items[0]?.children[0];
    expect(job?.kind === 'face' && job.face).toMatchObject({ mood: 'work', live: 'npm test' });
  });

  it('says a conductor with an unanswered plan waits for that, and nothing else', () => {
    const conductors = [
      {
        id: 'o',
        name: 'Hoa Mi',
        folder: 'V:/work/shop',
        look: 0,
        state: 'idle',
        jobs: [],
        chat: [{ id: 'l', at: 1, kind: 'text', text: 'Chia năm phần.' }],
        plan: { planId: 'p', parts: [] },
      },
    ] as unknown as Orchestra[];
    const item = build({ conductors }).flatMap((group) => group.items)[0];
    expect(item?.kind === 'face' && item.face).toMatchObject({
      mood: 'waiting',
      stateLabel: 'chờ duyệt kế hoạch',
      live: null,
    });
    // Its program is closed after a quiet minute; the plan still waits.
    const slept = [{ ...conductors[0]!, asleep: true, queued: true }];
    const dozing = build({ conductors: slept }).flatMap((group) => group.items)[0];
    expect(dozing?.kind === 'face' && dozing.face.stateLabel).toBe('chờ duyệt kế hoạch');
    const failed = [{ ...conductors[0]!, state: 'running' as const, error: 'Hết hạn mức' }];
    const shown = build({ conductors: failed }).flatMap((group) => group.items)[0];
    expect(shown?.kind === 'face' && shown.face.live).toBe('Hết hạn mức');
  });

  it('speaks to the conductor whose plan waits, unless a project was pressed', () => {
    const one = (id: string, extra: object = {}) =>
      ({
        id,
        name: id,
        folder: `/w/${id}`,
        look: 0,
        state: 'idle',
        jobs: [],
        chat: [],
        ...extra,
      }) as unknown as Orchestra;
    const conductors = [one('first'), one('planned', { plan: { planId: 'p', parts: [] } })];
    const groups = build({ conductors });
    expect(conductorOf(spokenGroups(groups, ''), conductors)?.id).toBe('planned');
    const first = groups.find((group) => group.name === 'first')!;
    expect(conductorOf(spokenGroups(groups, first.id), conductors)?.id).toBe('first');
    // Words not yet sent keep the box where they were typed.
    const typed = new Map([['first', 'đang gõ dở']]);
    expect(conductorOf(groups, conductors, typed)?.id).toBe('first');
    expect(conductorOf(groups, conductors, new Map([['first', ' ']]))?.id).toBe('planned');
  });

  it('says what a waiting child waits for, and stands it with that one', () => {
    const job = (id: string, extra: object) => ({ id, title: id, after: [], tail: [], ...extra });
    const conductors = [
      {
        id: 'o',
        name: 'Hoa Mi',
        folder: 'V:/work/shop',
        look: 0,
        state: 'running',
        jobs: [
          job('a', { state: 'run', machine: 'danh3' }),
          job('b', { state: 'wait', after: ['a'] }),
          job('c', { state: 'run', after: ['a'] }),
          job('d', { state: 'wait', after: ['gone'] }),
          job('e', { state: 'run', after: ['c'] }),
          job('f', { state: 'done', after: ['a'], machine: 'danh3' }),
        ],
        chat: [],
      },
    ] as unknown as Orchestra[];
    const children = build({ conductors })[0]!.items[0]!.children;
    const told = Object.fromEntries(
      children.map((one) => [
        one.key.split(':').at(-1),
        one.kind === 'face' ? [one.after?.split(':').at(-1), one.band] : [],
      ]),
    );
    // One that already runs elsewhere stands with its own machine, not behind what it followed.
    expect(told).toEqual({
      a: [undefined, 'danh3'],
      b: ['a', 'danh3'],
      c: [undefined, 'Máy nhà'],
      d: [undefined, 'Máy nhà'],
      // What follows another on its own machine stands after it, whatever its state.
      e: ['c', 'Máy nhà'],
      f: ['a', 'danh3'],
    });
  });

  it('counts the jobs of a conductor with the other agents', () => {
    const job = (id: string, state: string) => ({ id, title: id, state, after: [], tail: [] });
    const conductors = [
      {
        id: 'o',
        name: 'Hoa Mi',
        folder: 'V:/work/shop',
        look: 0,
        state: 'running',
        jobs: [job('a', 'ask'), job('b', 'run')],
        chat: [],
      },
    ] as unknown as Orchestra[];
    expect(build({ conductors })[0]).toMatchObject({ total: 3, working: 2, waiting: 1 });
  });

  it('marks the conductor whose panel is open', () => {
    const conductors = [
      {
        id: 'o',
        name: 'Hoa Mi',
        folder: 'V:/work/shop',
        look: 0,
        state: 'idle',
        jobs: [],
        chat: [],
      },
    ] as Orchestra[];
    const [shop] = build({ conductors, conductorOpen: 'conductor:o' });
    expect(shop?.items[0]).toMatchObject({ face: { selected: true } });
  });

  it('folds the children of a finished conductor into the row of faces under its project', () => {
    const job = (id: string, state: string) => ({ id, title: id, state, after: [], tail: [] });
    const of = (state: string, ...states: string[]) =>
      [
        {
          id: 'o',
          name: 'Hoa Mi',
          folder: 'V:/work/shop',
          look: 0,
          state,
          jobs: states.map((one, at) => job(`j${at + 1}`, one)),
          chat: [],
        },
      ] as unknown as Orchestra[];
    const inSight = (extra: Partial<CanvasInput>) => {
      const [shop] = build(extra);
      return [shop?.items[0]?.children.length, shop?.resting.length, shop?.total];
    };
    const finished = of('idle', 'done', 'done');
    expect(inSight({ conductors: finished })).toEqual([0, 2, 3]);
    // Asleep once it was done, which is how a finished one usually stands.
    const slept = [{ ...of('idle', 'done', 'done')[0]!, asleep: true }];
    expect(inSight({ conductors: slept })).toEqual([0, 2, 3]);
    expect(inSight({ conductors: finished, unfolded: new Set(['shop']) })).toEqual([2, 0, 3]);
    expect(inSight({ conductors: finished, conductorOpen: 'job:o:j1' })).toEqual([2, 0, 3]);
    // One that still needs the user, or works, keeps every card.
    expect(inSight({ conductors: of('idle', 'done', 'failed') })).toEqual([2, 0, 3]);
    expect(inSight({ conductors: of('idle', 'done', 'stopped') })).toEqual([2, 0, 3]);
    expect(inSight({ conductors: of('running', 'done') })).toEqual([1, 0, 2]);
    // Past twenty cards, what is done is only a dot, even while the conductor works.
    const many = of('running', 'run', ...Array<'done'>(21).fill('done'));
    expect(inSight({ conductors: many })).toEqual([1, 21, 23]);
    expect(inSight({ conductors: many, unfolded: new Set(['shop']) })).toEqual([22, 0, 23]);
  });

  it('shows a conductor whose program left as asleep, whatever still runs elsewhere', () => {
    const conductors = [
      {
        id: 'o',
        name: 'Hoa Mi',
        folder: 'V:/work/shop',
        look: 0,
        state: 'running',
        asleep: true,
        jobs: [],
        chat: [],
      },
    ] as unknown as Orchestra[];
    const first = build({ conductors })[0]?.items[0];
    expect(first?.kind === 'face' && first.face).toMatchObject({
      mood: 'sleep',
      stateLabel: 'ngủ',
    });
  });

  it('TC-REACH-04 says that a worker waits for a place, and never that a conductor does', () => {
    const at = (role?: 'worker') => [
      {
        id: 'o',
        name: 'Hoa Mi',
        folder: 'V:/work/shop',
        look: 0,
        state: 'running',
        queued: true,
        role,
        jobs: [],
        chat: [],
      },
    ];
    const label = (role?: 'worker') => {
      const first = build({ conductors: at(role) as unknown as Orchestra[] })[0]?.items[0];
      return first?.kind === 'face' ? first.face.stateLabel : undefined;
    };
    expect(label('worker')).toBe('đợi chỗ');
    expect(label()).toBe('đang chạy');
  });

  it('puts the project whose plan waits first, the one the fit frames', () => {
    const groups = [{ folderPath: 'a' }, { folderPath: 'b' }, { folderPath: 'c' }];
    expect(leadFirst(groups, 'c').map((one) => one.folderPath)).toEqual(['c', 'a', 'b']);
    expect(leadFirst(groups, undefined)).toBe(groups);
  });

  it('groups conductors no Project holds by their own folder', () => {
    const conductor = (id: string, folder: string) =>
      ({
        id,
        name: id,
        folder,
        look: 0,
        state: 'idle',
        jobs: [],
        chat: [],
      }) as unknown as Orchestra;
    const groups = build({
      conductors: [
        conductor('a', 'D:\\code\\Cafe'),
        conductor('b', 'D:/code/cafe/'),
        conductor('c', '/home/x/tiem'),
      ],
    });
    expect(groups.slice(2).map((group) => [group.name, names(group.items)])).toEqual([
      ['Cafe', ['a', 'b']],
      ['tiem', ['c']],
    ]);
  });

  it('shows a live line without its markdown bold', () => {
    const conductors = [
      {
        id: 'o',
        name: 'Hoa Mi',
        folder: 'V:/work/shop',
        look: 0,
        state: 'idle',
        jobs: [],
        chat: [{ id: 'c', kind: 'text', text: 'Xong **hai phần**, còn src/**/x.ts' }],
      },
    ] as unknown as Orchestra[];
    const item = build({ conductors })[0]?.items[0];
    expect(item?.kind === 'face' && item.face.live).toBe('Xong hai phần, còn src/**/x.ts');
  });

  it('never names a session by its id', () => {
    const state = emptyCompanyState();
    const id = '1ece2f3a-0000-4000-8000-000000000000';
    state.sessions[id] = session({ id, name: id, code: 'S-7', cwd: 'V:/work/shop' });
    expect(names(build({ state })[0]?.items ?? [])).toEqual(['S-7']);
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

describe('asksOutOfSight', () => {
  const face = (sessionId: string, mood: 'waiting' | 'work') =>
    ({ mood, subject: { kind: 'session', sessionId } }) as Parameters<
      typeof asksOutOfSight
    >[1][number];
  const blockedPane = {
    mood: 'waiting',
    subject: { kind: 'herdr', paneId: 'p1' },
  } as Parameters<typeof asksOutOfSight>[1][number];

  it('a waiting face of somebody else does not stand for a question', () => {
    expect(asksOutOfSight([{ sessionId: 'b' }], [blockedPane, face('a', 'waiting')])).toBe(true);
  });

  it('a question whose own face waits in sight needs no second notice', () => {
    expect(asksOutOfSight([{ sessionId: 'a' }], [face('a', 'waiting'), blockedPane])).toBe(false);
  });

  it('counts the face of a tree node by the session it holds', () => {
    const held = {
      mood: 'waiting',
      subject: { kind: 'node', node: { id: 'n', kind: 'session', name: 'n', boardSessionId: 'a' } },
    } as Parameters<typeof asksOutOfSight>[1][number];
    expect(asksOutOfSight([{ sessionId: 'a' }], [held])).toBe(false);
  });
});

describe('a project that holds many repositories', () => {
  const folder = 'D:/Du an';
  const session = (id: string, parent: string) =>
    node(id, 'session', parent, { name: id, state: 'running', path: `${folder}/x/${id}` });
  const nodes = [
    node('duan', 'project'),
    node('duan-folder', 'folder', 'duan', { path: folder }),
    node('web', 'repository', 'duan-folder', { path: `${folder}/web` }),
    node('web-wt', 'checkout', 'web', { path: `${folder}/.wt/web-fix` }),
    session('s-web', 'web-wt'),
    node('app', 'repository', 'duan-folder', { path: `${folder}/app` }),
    session('s-app', 'app'),
  ];

  it('draws each repository as its own group, a worktree with its origin', () => {
    const groups = build({ nodes });
    expect(groups.map((group) => [group.name, names(group.items)])).toEqual([
      ['app', ['s-app']],
      ['web', ['s-web']],
    ]);
    expect(groups.map((group) => [group.project, group.folderPath])).toEqual([
      ['duan', `${folder}/app`],
      ['duan', `${folder}/web`],
    ]);
  });

  it('keeps the project for what belongs to no repository, and aims a pane by its path', () => {
    const state = emptyCompanyState();
    state.herdr.agents = [agent('p1', { cwd: `${folder}/web/src` })];
    const groups = build({ state, nodes: [...nodes, session('loose', 'duan-folder')] });
    expect(groups.map((group) => [group.name, group.total])).toEqual([
      ['duan', 1],
      ['app', 1],
      ['web', 2],
    ]);
  });
});

describe('agents outside every Project', () => {
  it('stand with their repository, its worktrees folded into it', () => {
    const state = emptyCompanyState();
    state.herdr = {
      ...state.herdr,
      available: true,
      agents: [
        agent('p1', { name: 'gốc', worktreeRoot: 'V:/code/api' }),
        agent('p2', { name: 'nhánh', worktreeRoot: 'V:\\code\\api\\.worktrees\\x' }),
        agent('p3', { name: 'của claude', worktreeRoot: 'V:/code/web/.claude/worktrees/a1' }),
        agent('p4', { name: 'không kho', cwd: 'V:/tmp' }),
      ],
    };
    expect(build({ state, nodes: [] }).map((group) => [group.name, names(group.items)])).toEqual([
      ['api', ['gốc', 'nhánh']],
      ['web', ['của claude']],
      ['Ngoài dự án', ['không kho']],
    ]);
  });
});

describe('one frame under the head', () => {
  const at = (id: string, over: Partial<Orchestra> = {}): Orchestra => ({
    id,
    name: id,
    folder: `V:/work/${id}`,
    look: 0,
    state: 'idle',
    jobs: [],
    chat: [],
    ...over,
  });
  const working = { id: 'j1', title: 'Sửa', after: [], state: 'run' as const, tail: [] };
  const given = { ...working, id: 'j2', to: 'w' };
  const conductors = [
    at('p', { name: 'Giải đấu', parent: 'h', folder: 'V:/work/shop', jobs: [given] }),
    at('q', { name: 'Bot', parent: 'h', folder: 'V:/work/bot' }),
    at('w', { name: 'Backend', role: 'worker', parent: 'p', state: 'running', jobs: [working] }),
    at('h', { name: 'Tổng', role: 'lead' }),
  ];

  it('draws head, projects, workers and running work as one tree', () => {
    const groups = build({ conductors });
    expect(groups).toHaveLength(1);
    expect(names(groups[0]?.items ?? [])).toEqual([
      'Tổng',
      'Tổng>Giải đấu',
      'Tổng>Giải đấu>Backend',
      `Tổng>Giải đấu>Backend>${childName('w', 'j1')}`,
      'Tổng>Bot',
    ]);
  });

  it('TC-PEER-02 puts another session of the same folder under the one that directs there', () => {
    const second = at('p2', { name: 'Giải đấu 2', parent: 'h', folder: 'V:\\work\\shop\\' });
    const groups = build({ conductors: [second, ...conductors] });
    expect(names(groups[0]?.items ?? [])).toEqual([
      'Tổng',
      'Tổng>Giải đấu',
      'Tổng>Giải đấu>Backend',
      `Tổng>Giải đấu>Backend>${childName('w', 'j1')}`,
      'Tổng>Giải đấu>Giải đấu 2',
      'Tổng>Bot',
    ]);
    const main = groups[0]?.items[0]?.children[0];
    const face = (item?: typeof main) => (item?.kind === 'face' ? item.face.peer : undefined);
    expect([face(main), face(main?.children.at(-1))]).toEqual([undefined, 'Giải đấu']);
  });

  it('keeps a branch without work closed until it is opened', () => {
    const quiet = conductors.map((one) =>
      one.id === 'w' ? { ...one, state: 'idle' as const, jobs: [] } : { ...one, jobs: [] },
    );
    const shut = build({ conductors: quiet })[0];
    expect(names(shut?.items ?? [])).toEqual(['Tổng', 'Tổng>Giải đấu', 'Tổng>Bot']);
    const open = build({ conductors: quiet, unfolded: new Set(['conductor:p']) })[0];
    expect(names(open?.items ?? [])).toContain('Tổng>Giải đấu>Backend');
  });
});

describe('what changed, on the cards', () => {
  const at = (id: string, over: Partial<Orchestra> = {}): Orchestra => ({
    id,
    name: id,
    folder: 'V:/work/shop',
    look: 0,
    state: 'running',
    jobs: [],
    chat: [],
    ...over,
  });
  const job = (id: string) => ({ id, title: 'Sửa', after: [], state: 'run' as const, tail: [] });
  const total = (id: string, jobId: string, added: number) => ({
    id,
    jobId,
    added,
    removed: 1,
    files: 2,
    worktree: `agent-${jobId}`,
    branch: `b-${jobId}`,
  });

  it('gives a job its numbers and worktree, and a project the sum without the list', () => {
    const groups = build({
      conductors: [
        at('h', { role: 'lead' }),
        at('p', { parent: 'h' }),
        at('w', { role: 'worker', parent: 'p', jobs: [job('j1'), job('j2')] }),
      ],
      totals: [total('w', 'j1', 100), total('w', 'j2', 33)],
    });
    const changes = new Map(
      facesIn(groups.flatMap((group) => group.items)).map((face) => [face.id, face.changes]),
    );
    expect(changes.get('job:w:j1')).toBe('+100 −1 · 2 file · agent-j1');
    expect(changes.get('conductor:w')).toBe('+133 −2 · 4 file');
    expect(changes.get('conductor:p')).toBe('+133 −2 · 4 file');
    expect(changes.get('conductor:h')).toBeUndefined();
  });

  it('asks for numbers when work has a branch or was given to a worker', () => {
    expect(asksForChanges([at('p', { jobs: [job('j1')] })])).toBe(false);
    expect(asksForChanges([at('p', { jobs: [{ ...job('j1'), branch: 'b' }] })])).toBe(true);
    expect(asksForChanges([at('p', { jobs: [{ ...job('j1'), to: 'w' }] })])).toBe(true);
  });

  it('gives a worker the numbers of the work it was given last', () => {
    const given = (id: string) => ({ ...job(id), to: 'w' });
    const groups = build({
      conductors: [
        at('p', { jobs: [given('j1'), given('j2')] }),
        at('w', { role: 'worker', parent: 'p' }),
      ],
      totals: [
        { ...total('p', 'j1', 100), worktree: '' },
        { ...total('p', 'j2', 33), worktree: '' },
      ],
    });
    const faces = facesIn(groups.flatMap((group) => group.items));
    const changes = (id: string) => faces.find((face) => face.id === id)?.changes;
    expect(changes('conductor:w')).toBe('+33 −1 · 2 file');
    expect(changes('conductor:p')).toBe('+133 −2 · 4 file');
  });

  it('says when old numbers of a silent machine were counted, never zero for them', () => {
    const at5 = new Date().setHours(9, 5, 0, 0);
    const groups = build({
      conductors: [at('w', { role: 'worker', jobs: [job('j1')] })],
      totals: [{ ...total('w', 'j1', 7), worktree: '', at: at5 }],
    });
    const faces = facesIn(groups.flatMap((group) => group.items));
    const said = faces.find((face) => face.id === 'job:w:j1')?.changes;
    expect(said).toBe('+7 −1 · 2 file · lúc 09:05');
  });

  it('says the day of a count that is not of today', () => {
    const old = new Date(2026, 0, 2, 9, 5).getTime();
    const groups = build({
      conductors: [at('w', { role: 'worker', jobs: [job('j1')] })],
      totals: [{ ...total('w', 'j1', 7), worktree: '', at: old }],
    });
    const faces = facesIn(groups.flatMap((group) => group.items));
    expect(faces.find((face) => face.id === 'job:w:j1')?.changes).toContain('09:05 02/01');
  });
});

it('says a worker that is off is free and still remembers', () => {
  const worker: Orchestra = {
    id: 'w',
    name: 'Web',
    role: 'worker',
    folder: 'V:/work/shop',
    look: 0,
    state: 'idle',
    asleep: true,
    jobs: [],
    chat: [],
  };
  const faces = facesIn(build({ conductors: [worker] }).flatMap((group) => group.items));
  expect(faces[0]).toMatchObject({ mood: 'sleep', stateLabel: 'rảnh, còn nhớ' });
});

describe('the tree under the head', () => {
  const at = (id: string, extra: Partial<Orchestra> = {}): Orchestra => ({
    id,
    name: id,
    folder: `V:/work/${id}`,
    look: 0,
    state: 'idle',
    jobs: [],
    chat: [],
    ...extra,
  });
  const tree = [
    at('h', { role: 'lead' }),
    at('p', { parent: 'h' }),
    at('w', { parent: 'p', role: 'worker' }),
  ];
  const faceIds = (groups: ReturnType<typeof build>) =>
    facesIn(groups.flatMap((group) => group.items)).map((face) => face.id);

  it('is taken apart by project when one project alone is asked for', () => {
    const groups = build({ conductors: tree, apart: true });
    const shop = groups.find((group) => group.folderPath === 'V:/work/p');
    expect(faceIds([shop!])).toContain('conductor:p');
    expect(faceIds(groups)).not.toContain('conductor:h');
  });

  it('opens a branch in which somebody failed', () => {
    const broken = tree.map((one) => (one.id === 'w' ? { ...one, state: 'error' as const } : one));
    expect(faceIds(build({ conductors: broken }))).toContain('conductor:w');
  });

  it('folds finished work once there are too many cards', () => {
    const jobs = Array.from({ length: 24 }, (_, i) => ({
      id: `j${i}`,
      title: `Việc ${i}`,
      state: i === 0 ? ('run' as const) : ('done' as const),
      after: [],
      tail: [],
    }));
    const busy = tree.map((one) =>
      one.id === 'h' ? { ...one, state: 'running' as const, jobs } : one,
    );
    expect(faceIds(build({ conductors: busy })).length).toBeLessThan(10);
  });
});
