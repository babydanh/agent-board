import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { Orchestra, OrchestraJob } from '../../core/src/orchestra.js';
import { buildCanvas, conductorItem, facesIn } from '../src/company/canvas/canvasModel.js';
import { TaskPanel } from '../src/company/canvas/TaskPanel.js';
import { givenTo, linesFrom, markOf, taskGroups } from '../src/company/canvas/tasks.js';
import { Tile } from '../src/company/canvas/Tile.js';
import { emptyCompanyState } from '../src/company/companyState.js';
import { ClientContext } from '../src/orchestra/hooks.js';
import { connect } from './orchestra/support.js';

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
const worker = (id: string, name: string, over: Partial<Orchestra> = {}) =>
  one(id, { name, role: 'worker', parent: 'shop', ...over });

const steps = [
  { text: 'Tái hiện', state: 'done' as const },
  { text: 'Sửa', state: 'run' as const },
];
const shop = one('shop', {
  name: 'Shop',
  jobs: [
    job('old', { state: 'done', to: 'w1', startedAt: 1, endedAt: 5, steps: [steps[0]] }),
    job('now', { to: 'w1', startedAt: 6, steps }),
    job('next', { state: 'wait', to: 'w1' }),
    job('late', { state: 'wait', to: 'w2', after: ['now'] }),
    job('asks', { state: 'run', to: 'w2', startedAt: 7 }),
  ],
});
const app = worker('w1', 'App', {
  state: 'running',
  jobs: [job('k1', { title: 'Tìm chỗ gọi' }), job('k2', { title: 'Đọc tài liệu', state: 'done' })],
});
const web = worker('w2', 'Web', {
  state: 'asking',
  ask: { id: 'a', kind: 'question', text: 'Chọn gì?', options: [], multi: false },
});
const all = [shop, app, web];

describe('TC-TASK-01 the list of work', () => {
  const [group] = taskGroups(all);

  it('has one group for each that directs, with how much of it is over', () => {
    expect(taskGroups(all).map(({ id, done, total }) => [id, done, total])).toEqual([
      ['shop', 1, 5],
    ]);
  });

  it('puts first what needs the user, then what runs, waits, and is over', () => {
    expect(group.tasks.map((task) => [task.jobId, task.state])).toEqual([
      ['asks', 'ask'],
      ['now', 'run'],
      ['next', 'wait'],
      ['late', 'wait'],
      ['old', 'done'],
    ]);
  });

  it('says who has it and what a waiting one waits for', () => {
    const note = (id: string) => group.tasks.find((task) => task.jobId === id)!.note;
    expect(note('next')).toBe('App · sau: Việc now');
    expect(note('late')).toBe('Web · sau: Việc now');
    expect(group.tasks[1].at).toBe('conductor:w1');
  });

  it('says what the app holds a part for', () => {
    const waits = 'máy đang chạy việc nặng «Chạy cả test» của Salesbot';
    const held = one('film', { jobs: [job('film', { state: 'wait', to: 'w3', waits })] });
    const [{ tasks }] = taskGroups([held, worker('w3', 'Quay phim')]);
    expect(tasks[0].note).toBe(`Quay phim · ${waits}`);
  });

  it('counts the steps a worker marked and names its own subagents after them', () => {
    const now = group.tasks[1];
    expect([now.done, now.total]).toEqual([1, 2]);
    expect(now.steps.map((step) => [step.text, step.state])).toEqual([
      ['Tái hiện', 'done'],
      ['Sửa', 'run'],
      ['Con: Tìm chỗ gọi', 'run'],
      ['Con: Đọc tài liệu', 'done'],
    ]);
  });

  it('tells what runs in the cloud from what runs on this computer', () => {
    const far = (over: Partial<Orchestra>) =>
      taskGroups([shop, { ...app, ...over }, web])[0].tasks.find((task) => task.jobId === 'now');
    expect(far({})?.machine).toBe('');
    // Nobody is at it: where it ran before is not known here.
    expect(group.tasks.find((task) => task.jobId === 'old')?.machine).toBeUndefined();
    expect(far({ machine: 'danh4' })?.machine).toBe('danh4');
    expect(far({ jobs: [job('r', { machine: 'danh1' })] })?.machine).toBe('danh1');
    const html = renderToStaticMarkup(
      createElement(TaskPanel, {
        orchestras: [shop, { ...app, machine: 'danh4' }],
        onFind: () => {},
        onClose: () => {},
      }),
    );
    expect(html).toContain('Chạy trên cloud, danh4');
    expect(html).toContain('Chạy ở máy nhà');
  });

  it('shows all of it, with the steps of what runs in sight', () => {
    const html = renderToStaticMarkup(
      createElement(TaskPanel, { orchestras: all, onFind: () => {}, onClose: () => {} }),
    );
    expect(html).toContain('Việc now');
    expect(html).toContain('1/5');
    expect(html).toContain('Con: Tìm chỗ gọi');
    expect(html).toContain('aria-label="Xong"');
  });
});

describe('TC-TASK-06 from a piece of work to where it is', () => {
  it('knows when it was given, and what is under way stands before what failed long ago', () => {
    const jobs = [job('bad', { state: 'failed' }), job('now', { to: 'w1', startedAt: 6 })];
    const [{ tasks }] = taskGroups([{ ...shop, jobs }, app]);
    expect(tasks.map((task) => [task.jobId, task.since])).toEqual([
      ['now', 6],
      ['bad', undefined],
    ]);
  });

  it('shows the talk from the line that gave it, however long ago, else its newest lines', () => {
    const talk = Array.from({ length: 100 }, (_, at) => ({ at }));
    expect(linesFrom(talk, 60)).toEqual({ lines: talk.slice(40), given: undefined });
    expect(linesFrom(talk, 60, 10)).toEqual({ lines: talk.slice(10), given: talk[10] });
    expect(linesFrom(talk, 60, 80)).toEqual({ lines: talk.slice(40), given: talk[80] });
    // Given after the last line that is kept, or not yet.
    expect(linesFrom(talk, 60, 500).given).toBeUndefined();
  });
});

describe('TC-TASK-05 taking what is over from the list', () => {
  const draw = (jobs: OrchestraJob[], onForget?: () => void) =>
    renderToStaticMarkup(
      createElement(TaskPanel, {
        orchestras: [{ ...shop, jobs }],
        onFind: () => {},
        onClose: () => {},
        onForget,
      }),
    );

  it('has a way to drop what waits, and only that', () => {
    const html = renderToStaticMarkup(
      createElement(TaskPanel, {
        orchestras: all,
        onFind: () => {},
        onClose: () => {},
        onDrop: () => {},
      }),
    );
    expect(html).toContain('aria-label="Bỏ Việc next"');
    expect(html).not.toContain('aria-label="Bỏ Việc now"');
  });

  it('has a way to delete each piece of failed work and all that is over', () => {
    const jobs = [job('bad', { state: 'failed' }), job('ok', { state: 'done' }), job('now')];
    const html = draw(jobs, () => {});
    expect(html).toContain('aria-label="Xoá Việc bad"');
    expect(html).toContain('aria-label="Xoá Việc ok"');
    expect(html).not.toContain('aria-label="Xoá Việc now"');
    expect(html).toContain('aria-label="Xoá 2 việc đã qua của');
    expect(draw([job('now')], () => {})).not.toContain('Xoá');
    // A shared link only looks.
    expect(draw(jobs)).not.toContain('Xoá');
  });
});

describe('TC-TASK-02 the mark on a tile', () => {
  it('says of a worker whether it is free, at work or waits for the user', () => {
    const mark = (of: Orchestra) => markOf(of, givenTo(all, of.id));
    expect(mark(app)).toMatchObject({ state: 'run', words: 'Đang làm 1/2' });
    expect(mark(web)).toMatchObject({ state: 'ask', words: 'Chờ bạn' });
    const alone = { ...shop, jobs: [shop.jobs[0]] };
    const rested = worker('w1', 'App', { asleep: true });
    expect(markOf(rested, givenTo([alone, rested], 'w1'))).toMatchObject({
      state: 'done',
      words: 'Rảnh',
    });
    expect(markOf(worker('w3', 'Kiểm'), undefined)).toMatchObject({
      state: 'rest',
      words: 'Rảnh',
    });
    const failed = { ...shop, jobs: [job('f', { state: 'failed', to: 'w1' })] };
    expect(markOf(rested, givenTo([failed, rested], 'w1'))).toMatchObject({
      state: 'failed',
      words: 'Rảnh, vừa hỏng',
    });
    expect(markOf(worker('w1', 'App', { queued: true }), undefined).state).toBe('wait');
  });
});

describe('TC-TASK-04 what stands in a tile', () => {
  const draw = (orchestra: Orchestra) => {
    const nothing = () => {};
    const tile = createElement(Tile, {
      face: conductorItem(orchestra, null).face,
      orchestra,
      given: givenTo(all, orchestra.id),
      tasks: taskGroups([orchestra, app, web]).find(({ id }) => id === orchestra.id)?.tasks,
      box: { x: 0, y: 0, width: 424, height: 320 },
      readOnly: false,
      folded: false,
      framed: false,
      live: false,
      follow: false,
      onLive: nothing,
      onWide: nothing,
      onFold: nothing,
      onOpen: nothing,
      onHalt: nothing,
      onToggle: nothing,
      onAct: () => Promise.resolve(''),
      onGrab: nothing,
    });
    const { client } = connect(all);
    return renderToStaticMarkup(createElement(ClientContext, { value: client }, tile));
  };

  it('is its own list for one that directs, also when it was given work itself', () => {
    all.push(one('top', { role: 'lead', jobs: [job('big', { to: 'shop' })] }));
    const html = draw({ ...shop, parent: 'top' });
    // One line, so that the text below keeps its room; the rest of it opens with a press.
    expect(html).toMatch(/<details class="cv-tile-what"><summary[^>]*>.*1\/5 việc.*<\/summary>/s);
    expect(html).toContain('Việc now');
    expect(html).not.toContain('Việc big');
    all.pop();
  });

  it('leads from each piece of work to who has it, and counts what failed', () => {
    const html = draw({ ...shop, jobs: [...shop.jobs, job('bad', { state: 'failed' })] });
    expect(html).toContain('aria-label="Tới Việc now"');
    expect(html).toContain('App · từ');
    expect(html).toContain('1 hỏng');
  });

  it('is the work and its steps for a worker, and what it did last at rest', () => {
    const html = draw(app);
    expect(html).toContain('Đang làm 1/2');
    expect(html).toMatch(/<details class="cv-tile-what"><summary[^>]*>.*Việc now.*<\/summary>/s);
    expect(html).toContain('Tái hiện');
    all[0] = { ...shop, jobs: [shop.jobs[0]] };
    const off = draw({ ...app, state: 'idle', asleep: true });
    all[0] = shop;
    expect(off).toContain('Vừa xong:');
    expect(off).toContain('data-rest="true"');
  });
});

describe('TC-TASK-03 a subagent of a worker on the canvas', () => {
  it('hangs on its worker while it works, and is gone when it is over', () => {
    const [frame] = buildCanvas({
      state: emptyCompanyState(),
      nodes: [],
      conductors: [one('top', { role: 'lead' }), { ...shop, parent: 'top' }, app, web],
      unfolded: new Set(),
      awake: new Set(),
      selection: { sessionId: null, paneId: null },
    });
    const ids = facesIn(frame.items).map((face) => face.id);
    expect(ids).toContain('job:w1:k1');
    expect(ids).not.toContain('job:w1:k2');
  });
});
