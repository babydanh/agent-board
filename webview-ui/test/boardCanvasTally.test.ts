import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';

import type { Orchestra, OrchestraJob } from '../../core/src/orchestra.js';
import { addedSince, markSeen } from '../src/company/canvas/added.js';
import { conductorItem } from '../src/company/canvas/canvasModel.js';
import { LeadCard } from '../src/company/canvas/LeadCard.js';
import { TaskPanel } from '../src/company/canvas/TaskPanel.js';
import {
  givenTo,
  headWords,
  heldBy,
  progressWords,
  taskGroups,
  unplaced,
} from '../src/company/canvas/tasks.js';
import { Tile } from '../src/company/canvas/Tile.js';
import { ClientContext } from '../src/orchestra/hooks.js';
import { Panel } from '../src/orchestra/Panel.js';
import { connect } from './orchestra/support.js';

const MINUTE = 60_000;
const NOW = 1_800_000_000_000;

const job = (id: string, over: Partial<OrchestraJob> = {}): OrchestraJob => ({
  id,
  title: `Việc ${id}`,
  after: [],
  state: 'run',
  tail: [],
  ...over,
});
const one = (id: string, over: Partial<Orchestra> = {}): Orchestra => ({
  id,
  name: id,
  folder: `/${id}`,
  look: 0,
  state: 'idle',
  jobs: [],
  chat: [],
  ...over,
});
const worker = (id: string, over: Partial<Orchestra> = {}) =>
  one(id, { role: 'worker', parent: 'film', ...over });
const film = (jobs: OrchestraJob[]) => one('film', { jobs });
const noop = () => {};
const panel = (orchestras: Orchestra[]) =>
  renderToStaticMarkup(
    createElement(TaskPanel, { orchestras, onFind: noop, onClose: noop, onDrop: noop }),
  );

const HEAVY = 'máy đang chạy việc nặng «Chạy cả test» của Salesbot';

describe('TC-TALLY-01 a part without a program waits', () => {
  it('is not counted as running, whether the engine says run or wait', () => {
    const queued = worker('w1', { queued: true });
    const [old] = taskGroups([film([job('a', { to: 'w1' })]), queued]);
    expect([old.running, old.waiting]).toEqual([0, 1]);
    expect(old.tasks[0]).toMatchObject({ state: 'wait', note: 'w1 · chờ chỗ chạy' });

    const waits = 'chờ chỗ: đã đủ số thợ chạy cùng lúc trên máy này';
    const [sent] = taskGroups([film([job('a', { to: 'w1', state: 'wait', waits })]), queued]);
    expect(sent.tasks[0]).toMatchObject({ state: 'wait', note: `w1 · ${waits}` });
  });
});

describe('TC-TALLY-02 the head line of a list', () => {
  const jobs = [
    job('a', { state: 'done' }),
    job('b', { state: 'stopped' }),
    job('c', { state: 'failed', title: 'Dựng' }),
    job('d', { title: 'Dựng' }),
    job('e', { state: 'failed' }),
    job('f', { state: 'wait' }),
  ];

  it('counts neither what was stopped nor what failed and was given again', () => {
    const [group] = taskGroups([film(jobs)]);
    expect([group.done, group.total]).toEqual([1, 4]);
    expect([group.running, group.waiting, group.failed]).toEqual([1, 1, 1]);
    expect(headWords(group)).toBe('1 chạy · 1 chờ · 1 hỏng');
    expect(panel([film(jobs)])).toContain('1/4');
  });

  it('keeps what was just added out of the bar and says how many came', () => {
    const [group] = taskGroups([film(jobs)], { added: new Set(['film:d', 'film:f', 'film:a']) });
    // What is new and already done is part of the whole.
    expect([group.done, group.total, group.added]).toEqual([1, 2, 2]);
    expect(headWords(group)).toContain('+2 mới');
  });
});

describe('TC-TALLY-03 what is new', () => {
  const hour = 60 * MINUTE;

  it('is nothing at the first look, then what was not there before, for an hour', () => {
    const first = markSeen({}, [film([job('a')])], NOW);
    expect([...addedSince(first, NOW)]).toEqual([]);
    const later = markSeen(first, [film([job('a'), job('b')])], NOW + MINUTE);
    expect([...addedSince(later, NOW + MINUTE)]).toEqual(['film:b']);
    expect([...addedSince(later, NOW + MINUTE + hour)]).toEqual([]);
  });

  it('forgets a part that left, keeps a conductor not told of, and is the same when unchanged', () => {
    const seen = markSeen({}, [film([job('a'), job('b')])], NOW);
    expect(markSeen(seen, [film([job('a'), job('b')])], NOW + 1)).toBe(seen);
    expect(markSeen(seen, [], NOW + 1)).toBe(seen);
    expect(Object.keys(markSeen(seen, [film([job('a')])], NOW + 1).film)).toEqual(['a']);
    // The first part of one that had none is new.
    const empty = markSeen({}, [film([])], NOW);
    expect([...addedSince(markSeen(empty, [film([job('a')])], NOW), NOW)]).toEqual(['film:a']);
  });
});

describe('TC-TALLY-04 what waits, by why', () => {
  const jobs = [
    job('run', { to: 'w1', startedAt: NOW }),
    job('h1', { state: 'wait', to: 'w2', waits: HEAVY }),
    job('h2', { state: 'wait', to: 'w3', waits: HEAVY }),
    job('b1', { state: 'wait', to: 'w1' }),
    job('a1', { state: 'wait', after: ['run'] }),
    job('a2', { state: 'wait', after: ['h1'] }),
  ];
  const all = [film(jobs), worker('w1'), worker('w2'), worker('w3')];

  it('puts those with one reason together and leaves a single one alone', () => {
    const [{ tasks }] = taskGroups(all);
    const held = heldBy(tasks).map((entry) =>
      'tasks' in entry ? [entry.words, entry.tasks.map((task) => task.jobId)] : entry.jobId,
    );
    expect(held).toEqual([
      'run',
      ['chờ máy: việc nặng «Chạy cả test» của Salesbot', ['h1', 'h2']],
      'b1',
      ['chờ phần trước xong', ['a1', 'a2']],
    ]);
  });

  it('says the reason once, in a list that opens', () => {
    const html = panel(all);
    expect(html.match(/Chạy cả test/g)).toHaveLength(1);
    expect(html).toMatch(
      /<details class="cv-held"[^>]*><summary>((?!<\/summary>).)*>2 phần chờ máy:/,
    );
    // Each still says what it follows, and can be dropped.
    expect(html).toContain('sau: Việc h1');
    expect(html).toContain('aria-label="Bỏ Việc h2"');
  });
});

describe('TC-TALLY-05 how long, and how long silent', () => {
  const at = (minutes: number) => NOW - minutes * MINUTE;
  const run = film([job('a', { to: 'w1', startedAt: at(83) })]);
  const said = (minutes: number): Orchestra['steps'] => [
    { seq: 1, at: at(minutes), kind: 'text', text: 'x' },
  ];
  const task = (w: Orchestra) => taskGroups([run, w], { now: NOW })[0].tasks[0];

  it('says since when it runs and for how long', () => {
    expect(task(worker('w1', { steps: said(1) }))).toMatchObject({ ran: '1 giờ 23 phút' });
    expect(task(worker('w1', { steps: said(1) })).quiet).toBeUndefined();
  });

  it('marks a worker that showed nothing for a quarter of an hour', () => {
    expect(task(worker('w1', { steps: said(16) })).quiet).toBe('im 16 phút');
    expect(task(worker('w1', { steps: said(14) })).quiet).toBeUndefined();
    vi.useFakeTimers({ now: NOW });
    expect(panel([run, worker('w1', { steps: said(16) })])).toContain('cv-quiet');
    vi.useRealTimers();
  });

  it('says nothing of silence when it cannot tell', () => {
    // A subagent of its own works for it, or it is shown in its own terminal.
    const child = worker('w1', { steps: said(30), jobs: [job('k', { startedAt: at(2) })] });
    expect(task(child).quiet).toBeUndefined();
    expect(task(worker('w1', { steps: said(30), screen: true })).quiet).toBeUndefined();
    expect(
      taskGroups([film([job('s', { startedAt: at(40) })])], { now: NOW })[0].tasks[0].quiet,
    ).toBeUndefined();
  });
});

describe('TC-TALLY-06 the same work twice', () => {
  const jobs = [
    job('a', { title: 'Dựng phim' }),
    job('b', { title: 'Dựng phim', state: 'wait' }),
    job('c', { title: 'Dựng phim', state: 'done' }),
    job('d'),
  ];

  it('is marked while more than one of it is open', () => {
    const [{ tasks, doubled }] = taskGroups([film(jobs)]);
    expect(tasks.filter((task) => task.twins === 2).map((task) => task.jobId)).toEqual(['a', 'b']);
    expect(tasks.find((task) => task.jobId === 'c')?.twins).toBeUndefined();
    expect(doubled).toBe(2);
    expect(panel([film(jobs)])).toContain('trùng 2');
  });
});

const tile = (orchestra: Orchestra, all: Orchestra[], timing?: string) => {
  const { client } = connect(all);
  const element = createElement(Tile, {
    face: conductorItem(orchestra, null).face,
    orchestra,
    given: givenTo(all, orchestra.id),
    tasks: taskGroups(all).find(({ id }) => id === orchestra.id)?.tasks,
    timing,
    box: { x: 0, y: 0, width: 424, height: 320 },
    readOnly: false,
    folded: false,
    framed: false,
    live: false,
    follow: false,
    onLive: noop,
    onWide: noop,
    onFold: noop,
    onOpen: noop,
    onHalt: noop,
    onToggle: noop,
    onAct: () => Promise.resolve(''),
    onGrab: noop,
  });
  return renderToStaticMarkup(createElement(ClientContext, { value: client }, element));
};

describe('TC-TALLY-07 five seconds on the canvas', () => {
  const jobs = [
    job('run', { to: 'w1', startedAt: 1 }),
    job('h1', { state: 'wait', to: 'w2', waits: HEAVY }),
    job('h2', { state: 'wait', to: 'w3', waits: HEAVY }),
    job('ok', { state: 'done' }),
  ];
  const all = [film(jobs), worker('w1'), worker('w2'), worker('w3')];

  it('says in the closed line how far, what moves and what waits for what', () => {
    const summary = /<summary>(.*?)<\/summary>/s.exec(tile(all[0], all))![1];
    expect(summary).toContain('1/4 việc');
    expect(summary).toContain('1 chạy · 2 chờ');
    expect(summary).toContain('Đang làm: Việc run');
    expect(summary).toContain('2 chờ máy: việc nặng «Chạy cả test» của Salesbot');
  });

  it('shows a worker how long it is at its work', () => {
    const at = worker('w1', { state: 'running' });
    expect(tile(at, [all[0], at], '23 phút · im 16 phút')).toContain('23 phút · im 16 phút');
  });
});

describe('TC-TALLY-08 bold in the talk at the side', () => {
  const talk = one('film', {
    chat: [{ id: 'c1', at: 1, kind: 'text', text: 'Đã **xong <img src=x>** rồi, src/**/a.ts' }],
  });

  it('is drawn as bold and never as markup', () => {
    const { client } = connect([talk]);
    const html = renderToStaticMarkup(
      createElement(
        ClientContext,
        { value: client },
        createElement(Panel, { orchestra: talk, onOpen: noop, onClose: noop }),
      ),
    );
    expect(html).toContain('<strong>xong &lt;img src=x&gt;</strong>');
    expect(html).toContain('src/**/a.ts');
    expect(html).not.toContain('<img src=x>');
  });
});

describe('TC-TALLY-09 the same on every card and in the talk', () => {
  const given = film([job('a', { to: 'w1' })]);
  const queued = worker('w1', { queued: true });

  it('turns a part without a program into one that waits, and leaves the rest as they were', () => {
    const [shown] = unplaced([given, queued]);
    expect(shown.jobs[0]).toMatchObject({ state: 'wait', waits: 'chờ chỗ chạy' });
    const card = conductorItem(shown, null).face;
    expect(card.kids?.[0].state).toBe('wait');
    const all = [given, worker('w1')];
    expect(unplaced(all)).toBe(all);
  });

  it('says so in the talk at the side', () => {
    const talk = { ...given, chat: [{ id: 'c1', at: 1, kind: 'job' as const, jobId: 'a' }] };
    const { client } = connect([talk, queued]);
    const html = renderToStaticMarkup(
      createElement(
        ClientContext,
        { value: client },
        createElement(Panel, { orchestra: talk, onOpen: noop, onClose: noop }),
      ),
    );
    expect(html).toContain('aria-label="Việc a, chờ"');
  });
});

describe('TC-TALLY-10 the small card of a narrow window', () => {
  const jobs = [
    job('a', { state: 'done' }),
    job('b'),
    job('c', { state: 'wait' }),
    job('d', { state: 'wait' }),
  ];
  const card = (progress?: string) =>
    renderToStaticMarkup(
      createElement(LeadCard, {
        face: conductorItem(film(jobs), null).face,
        progress,
        box: { x: 0, y: 0, width: 184, height: 112 },
        readOnly: true,
        onOpen: noop,
        onHalt: noop,
      }),
    );

  it('says how far it is and what runs and waits', () => {
    const [group] = taskGroups([film(jobs)]);
    expect(card(progressWords(group))).toContain('1/4 · 1 chạy · 2 chờ');
    expect(card()).toContain('1 con đang chạy');
  });
});

describe('TC-TALLY-11 a whole round that is new', () => {
  it('is the whole: the bar is not full while most of it still runs', () => {
    const jobs = [job('a', { state: 'done' }), job('b'), job('c')];
    const added = new Set(['film:a', 'film:b', 'film:c']);
    const [group] = taskGroups([film(jobs)], { added });
    expect([group.done, group.total, group.added]).toEqual([1, 3, 0]);
  });
});

describe('TC-TALLY-12 what is remembered', () => {
  it('drops a conductor that is gone once others are told of', () => {
    const seen = markSeen({}, [film([job('a')]), one('old', { jobs: [job('b')] })], NOW);
    expect(Object.keys(markSeen(seen, [film([job('a')])], NOW))).toEqual(['film']);
  });
});

describe('TC-TALLY-13 a new round after one that is over', () => {
  it('is not full: what was done before does not hide what was just given', () => {
    const jobs = [job('a', { state: 'done' }), job('b'), job('c', { state: 'wait' })];
    const [group] = taskGroups([film(jobs)], { added: new Set(['film:b', 'film:c']) });
    expect([group.done, group.total, group.added]).toEqual([1, 3, 0]);
  });
});

describe('TC-TALLY-14 what failed after it was once done', () => {
  it('counts as failed: only a part given later makes it good', () => {
    const done = job('a', { state: 'done', title: 'Chạy test' });
    const failed = job('b', { state: 'failed', title: 'Chạy test' });
    const [worse] = taskGroups([film([done, failed])]);
    expect([worse.done, worse.total, worse.failed]).toEqual([1, 2, 1]);
    const [better] = taskGroups([film([failed, done])]);
    expect([better.done, better.total, better.failed]).toEqual([1, 1, 0]);
  });
});

describe('TC-TALLY-15 a group of parts that wait', () => {
  const held = (waits: string) => {
    const two = ['h1', 'h2'].map((id) => job(id, { state: 'wait', waits }));
    const [entry] = heldBy(taskGroups([film(two)])[0].tasks);
    return 'tasks' in entry ? entry : undefined;
  };

  it('stays the same group, and so open, when another work holds it up', () => {
    const first = held(HEAVY);
    const next = held('máy đang chạy việc nặng «Dựng bản» của Film');
    const asked = held('việc nặng «Dựng bản» của Film đang chờ người dùng trả lời');
    expect(first?.key).toBeDefined();
    expect([next?.key, asked?.key]).toEqual([first?.key, first?.key]);
    expect(next?.words).toContain('Dựng bản');
    expect(held('w1 đang làm «A»')?.key).toBe(held('w1 đang làm «B»')?.key);
    expect(held('w1 đang làm «A»')?.key).not.toBe(held('w2 đang làm «A»')?.key);
  });

  it('says that the user is to press, also of parts that follow another', () => {
    const waits = 'chờ người dùng bấm Chạy';
    const jobs = [
      job('a', { state: 'wait', waits }),
      job('b', { state: 'wait', waits, after: ['a'] }),
    ];
    const [entry] = heldBy(taskGroups([film(jobs)])[0].tasks);
    expect(entry).toMatchObject({ words: waits, tasks: [{ jobId: 'a' }, { jobId: 'b' }] });
  });
});

describe('TC-TALLY-16 parts that are over and were left', () => {
  const jobs = [
    job('a', { state: 'stopped' }),
    job('b', { state: 'failed', title: 'Chạy test' }),
    job('c', { state: 'failed', title: 'Hỏng thật' }),
    job('d', { state: 'run', title: 'Chạy test' }),
    job('e', { state: 'stopped' }),
  ];

  it('stand in one quiet group; what failed and was not done again stays in sight', () => {
    const entries = heldBy(taskGroups([film(jobs)])[0].tasks);
    const [old] = entries.flatMap((entry) => ('tasks' in entry ? [entry] : []));
    expect(old).toMatchObject({ key: 'old', state: 'stopped', words: 'đã bỏ hoặc làm lại' });
    expect(old.tasks.map(({ jobId }) => jobId).sort()).toEqual(['a', 'b', 'e']);
    expect(entries.flatMap((entry) => ('tasks' in entry ? [] : [entry.jobId]))).toEqual(['d', 'c']);
  });

  it('are not what the parts wait for', () => {
    const all = film([
      ...jobs.filter(({ id }) => id !== 'd'),
      job('d', { state: 'done', title: 'Chạy test' }),
    ]);
    const shown = tile(all, [all]);
    expect(shown).toContain('3 phần đã bỏ hoặc làm lại');
    expect(shown).not.toContain('3 đã bỏ');
  });
});
