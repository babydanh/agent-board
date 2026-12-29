import { describe, expect, it } from 'vitest';

import type { Orchestra, OrchestraJob, OrchestraPlanPart } from '../../core/src/orchestra.js';
import type { DeskEntry } from '../src/company/canvas/deskQueue.js';
import {
  bandsOf,
  type Card,
  detailOf,
  machinesOf,
  movedToDone,
  questionsOf,
  type Stage,
  stagesOf,
} from '../src/company/canvas/factory.js';
import { job as running } from './orchestra/support.js';

const job = (id: string, over: Partial<OrchestraJob> = {}) => running(id, [], over);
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
const part = (jobId: string, over: Partial<OrchestraPlanPart> = {}): OrchestraPlanPart => ({
  jobId,
  title: `Phần ${jobId}`,
  after: [],
  files: [],
  heavy: false,
  home: false,
  ...over,
});
const entry = (id: string, over: Partial<DeskEntry> = {}): DeskEntry => ({
  id,
  kind: 'question',
  owner: 'shop',
  who: 'Shop',
  project: 'Shop',
  since: 1000,
  text: `Câu ${id}?`,
  options: [],
  multi: false,
  ...over,
});
const ask = (text: string) => ({
  id: 'a1',
  kind: 'question' as const,
  text,
  options: [],
  multi: false,
});
const bands = (all: Orchestra[], entries?: DeskEntry[]) => bandsOf(all, questionsOf(all, entries));
const titles = (cards: readonly Card[]) => cards.map(({ task }) => task.title);
const stageOf = (title: string, state: OrchestraJob['state'] = 'run') => {
  const [band] = bands([one('shop', { jobs: [job('1', { title, state })] })]);
  return (Object.keys(band.stages) as Stage[]).find((stage) => band.stages[stage].length > 0);
};

describe('TC-FACTORY-01 the stage of a part', () => {
  it('follows its state when its title names no stage', () => {
    expect(stageOf('Sửa nút', 'wait')).toBe('wait');
    for (const state of ['run', 'ask', 'failed'] as const)
      expect(stageOf('Sửa nút', state), state).toBe('work');
    expect(stageOf('Sửa nút', 'done')).toBe('done');
  });

  it('follows the word its title begins with, before the state', () => {
    for (const title of [
      'Ghép và test toàn bộ',
      'Gộp mọi nhánh làm một',
      'Hợp nhất hai phần',
      'Merge the branches',
      'Chạy cả test, bấm thử',
      'Chạy toàn bộ test',
      'Chạy test',
      'Kiểm thử trên máy',
      'Test cả app',
      'Kiến: ghép ba phần',
      'Ghép hai phần'.normalize('NFD'),
    ])
      expect(stageOf(title, 'wait'), title).toBe('join');
    for (const title of ['Soát lại bản ghép', 'Rà soát lỗi', 'Review code', 'Web: soát chữ'])
      expect(stageOf(title), title).toBe('review');
    expect(stageOf('Ghép và test', 'done')).toBe('done');
  });

  it('does not take work about tests, or a longer word, for a stage', () => {
    for (const title of ['Viết test cho giỏ hàng', 'Testimonial mới', 'Sửa test đỏ', 'Chạy thử'])
      expect(stageOf(title), title).toBe('work');
  });
});

describe('TC-FACTORY-02 what counts', () => {
  const shop = one('shop', {
    jobs: [
      job('1', { title: 'Sửa giỏ', state: 'failed', error: 'x' }),
      job('2', { title: 'Sửa giỏ', state: 'done' }),
      job('3', { title: 'Bỏ', state: 'stopped' }),
      job('4', { title: 'Hỏng thật', state: 'failed', error: 'Error: thiếu quyền' }),
    ],
  });

  it('leaves out what was dropped or done again', () => {
    const [band] = bands([shop]);
    expect(band.spare.map((task) => task.title)).toEqual(['Sửa giỏ', 'Bỏ']);
    expect(band).toMatchObject({ failed: 1, total: 2, done: 1 });
    expect(titles(band.stages.work)).toEqual(['Hỏng thật']);
  });

  it('puts what was over last first', () => {
    const jobs = [3, 9, 5].map((at) => job(`d${at}`, { state: 'done', endedAt: at }));
    const [band] = bands([one('shop', { jobs })]);
    expect(titles(band.stages.done)).toEqual(['Việc d9', 'Việc d5', 'Việc d3']);
  });
});

describe('TC-FACTORY-03 the bands', () => {
  it('puts who needs the user first, then who runs', () => {
    const all = [
      one('over', { jobs: [job('1', { state: 'done' })] }),
      one('runs', { jobs: [job('1')] }),
      one('asks', { jobs: [job('1', { state: 'done' })], ask: ask('Màu gì?') }),
      one('empty'),
      one('w', { role: 'worker', parent: 'runs', jobs: [job('k')] }),
    ];
    expect(bands(all).map(({ id }) => id)).toEqual(['asks', 'runs', 'over']);
    expect(bands(all)[0].asks).toBe(1);
  });

  it('counts a question of a worker for its project', () => {
    const all = [
      one('shop', { jobs: [job('1', { to: 'w' })] }),
      one('w', { role: 'worker', parent: 'shop', ask: ask('Màu gì?') }),
    ];
    expect(bands(all)[0]).toMatchObject({ asks: 1, asking: 1 });
  });

  it('TC-FACTORY-24 counts a question asked by two projects for both', () => {
    const all = ['a', 'b'].map((id) => one(id, { jobs: [job('1', { state: 'done' })] }));
    const both = entry('q', { owner: 'a', also: [entry('r', { owner: 'b' })] });
    expect(bands(all, [both]).map(({ asks }) => asks)).toEqual([1, 1]);
  });

  it('shows the parts of a waiting plan, each once', () => {
    const plan = {
      planId: 'p',
      goal: 'Bán được hàng',
      parts: [part('1', { after: ['2'] }), part('2')],
    };
    const [band] = bands([one('shop', { plan, jobs: [job('1', { state: 'wait' })] })]);
    expect(band.goal).toBe('Bán được hàng');
    expect(band.stages.wait.map(({ key }) => key)).toEqual(['shop:1', 'shop:2']);
    expect(band.stages.wait.every(({ planned }) => planned)).toBe(true);
    expect(band.waiting).toBe(2);
  });
});

describe('TC-FACTORY-04 the head and its projects', () => {
  const head = (over: Partial<OrchestraJob>, name = 'Làm Shop') =>
    one('head', { role: 'lead', jobs: [job('h1', { title: name, to: 'shop', ...over })] });
  const shop = (jobs: OrchestraJob[]) => one('shop', { parent: 'head', jobs });
  const ids = (all: Orchestra[]) => bands(all).map(({ id }) => id);

  it('shows work handed to a project once, in the project', () => {
    expect(ids([head({ startedAt: 5 }), shop([job('1', { startedAt: 6 })])])).toEqual(['shop']);
  });

  it('keeps with the head what its project has not taken up', () => {
    const old = job('1', { state: 'done', startedAt: 1, endedAt: 2 });
    expect(ids([head({ startedAt: 5 }), shop([])])).toEqual(['head']);
    expect(ids([head({ startedAt: 5 }), shop([old])])).toEqual(['head', 'shop']);
    expect(ids([head({ state: 'wait' }), shop([job('1')])])).toEqual(['shop', 'head']);
  });

  it('does not hide a failure the project does not show', () => {
    const over = job('1', { state: 'done', startedAt: 6 });
    expect(ids([head({ state: 'failed', startedAt: 5 }), shop([over])])).toContain('head');
  });

  it('TC-FACTORY-23 does not take older open work of the project for what it was given now', () => {
    for (const old of [job('1', { state: 'wait' }), job('1', { startedAt: 1 })])
      expect(ids([head({ startedAt: 5 }), shop([old])])).toContain('head');
  });

  it('TC-FACTORY-23 keeps a failure when the project has made its own good', () => {
    const jobs = [
      job('1', { title: 'A', state: 'failed', startedAt: 6 }),
      job('2', { title: 'A', state: 'done', startedAt: 7 }),
    ];
    expect(ids([head({ state: 'failed', startedAt: 5 }), shop(jobs)])).toContain('head');
  });

  it('counts only what it shows', () => {
    const lead = head({ startedAt: 5 });
    lead.jobs.push(job('h2', { state: 'wait', after: ['h1'] }));
    const band = bands([lead, shop([job('1', { startedAt: 6 })])]).find(({ id }) => id === 'head')!;
    expect(band).toMatchObject({ running: 0, waiting: 1, total: 1 });
    // It still says what it follows.
    expect(band.stages.wait[0].task.note).toContain('Làm Shop');
  });
});

describe('TC-FACTORY-05 the questions', () => {
  const shop = one('shop', {
    name: 'Shop',
    jobs: [
      job('1', { title: 'Gộp', to: 'w' }),
      job('2', { title: 'Quay phim', state: 'wait', after: ['1'] }),
      job('3', { title: 'Đẩy', state: 'wait', after: ['2'] }),
      job('4', { title: 'Khác', state: 'wait' }),
      job('5', { title: 'Đã xong', state: 'done', after: ['1'] }),
    ],
  });
  const worker = one('w', { name: 'Kiến', role: 'worker', parent: 'shop' });

  it('names the part that asks and all that follow it', () => {
    const { open } = questionsOf([shop, worker], [entry('q', { owner: 'w', who: 'Kiến' })]);
    expect(open).toHaveLength(1);
    expect(open[0].asking).toEqual([{ id: 'shop', jobId: '1' }]);
    expect(open[0].holds).toEqual(['Gộp', 'Quay phim', 'Đẩy']);
  });

  it('does not run round in a ring of parts', () => {
    const ring = one('shop', {
      jobs: [job('1', { after: ['2'] }), job('2', { state: 'wait', after: ['1'] })],
    });
    expect(questionsOf([ring], [entry('q', { jobId: '1' })]).open[0].holds).toHaveLength(2);
  });

  it('takes the parts of all who asked the same', () => {
    const also = [entry('q2', { jobId: '4', who: 'Web' })];
    const { open } = questionsOf([shop, worker], [entry('q', { jobId: '3', also })]);
    expect(open[0].holds).toEqual(['Đẩy', 'Khác']);
  });

  it('keeps apart what was put off or asked back', () => {
    const all = [
      entry('a'),
      entry('b', { later: true }),
      entry('c', { askedBack: { at: 1, text: 'Sao?' } }),
    ];
    const { open, quiet } = questionsOf([shop], all);
    expect(open.map(({ entry: { id } }) => id)).toEqual(['a']);
    expect(quiet.map(({ entry: { id } }) => id)).toEqual(['b', 'c']);
  });

  it('reads them from the wire where there is no desk', () => {
    const asking = { ...worker, ask: ask('Dùng **màu** gì?') };
    const all = [
      { ...shop, jobs: [...shop.jobs, job('6', { state: 'ask', ask: ask('Chạy lệnh?') })] },
      asking,
      one('other', { plan: { planId: 'p', parts: [part('x')] } }),
    ];
    const { open } = questionsOf(all, undefined);
    expect(open.map(({ entry: { text } }) => text)).toEqual([
      'Chạy lệnh?',
      'Dùng **màu** gì?',
      'Kế hoạch 1 phần chờ duyệt',
    ]);
    expect(open[1].entry).toMatchObject({ who: 'Kiến', project: 'Shop' });
    expect(open[2].holds).toEqual(['Phần x']);
  });
});

describe('TC-FACTORY-06 the machines', () => {
  it('are none without data and counted with it', () => {
    expect(machinesOf([], [])).toEqual([]);
    const slots = [
      { machine: '', on: true, limit: 3 },
      { machine: 'danh3', on: false, limit: 2 },
    ];
    expect(machinesOf(slots, [one('shop', { jobs: [job('1')] })])).toEqual([
      { name: 'Máy này', on: true, load: 'đang chạy 1/3' },
      { name: 'danh3', on: false, load: 'tắt' },
    ]);
  });
});

describe('TC-FACTORY-07 what became done', () => {
  it('is what stood elsewhere before', () => {
    const was = new Map<string, Stage>([
      ['a', 'work'],
      ['b', 'done'],
      ['c', 'join'],
    ]);
    const now = new Map<string, Stage>([
      ['a', 'done'],
      ['b', 'done'],
      ['c', 'review'],
      ['new', 'done'],
    ]);
    expect([...movedToDone(was, now)]).toEqual([['a', 'work']]);
    expect(movedToDone(new Map(), now).size).toBe(0);
  });

  it('reads the stages off the bands', () => {
    const all = bands([one('shop', { jobs: [job('1'), job('2', { state: 'done' })] })]);
    expect([...stagesOf(all)]).toEqual([
      ['shop:1', 'work'],
      ['shop:2', 'done'],
    ]);
  });
});

describe('TC-FACTORY-08 all about one part', () => {
  const shop = one('shop', {
    jobs: [
      job('1', { to: 'w', startedAt: 10, endedAt: 20, state: 'done', tail: ['đuôi'] }),
      job('2', { state: 'wait', after: ['1', '3', '4'], machine: 'danh3' }),
      job('3', { title: 'Trước' }),
      job('4', { title: 'Nữa', state: 'wait' }),
    ],
  });
  const said = (at: number, text: string) => ({ id: `c${at}`, at, kind: 'text' as const, text });
  const worker = one('w', {
    name: 'Kiến',
    role: 'worker',
    parent: 'shop',
    model: 'opus',
    chat: [said(5, 'cũ'), said(15, 'xong rồi'), said(30, 'việc khác')],
  });
  const all = [shop, worker];
  const detail = (jobId: string, list: Orchestra[] = all, entries?: DeskEntry[]) =>
    detailOf(list, { id: 'shop', jobId }, questionsOf(list, entries));

  it('takes the last words said while the part ran', () => {
    expect(detail('1')).toMatchObject({ lastWords: 'xong rồi', model: 'opus', who: 'Kiến' });
    expect(detail('1', [shop])!.lastWords).toBe('đuôi');
    const report = { ...shop, jobs: [{ ...shop.jobs[0], report: 'báo' }] };
    expect(detail('1', [report, worker])!.lastWords).toBe('báo');
  });

  it('names every open part it follows', () => {
    expect(detail('2')).toMatchObject({ follows: ['Trước', 'Nữa'], machine: 'danh3' });
    expect(detail('2')!.lastWords).toBeUndefined();
  });

  it('leaves out what is not known', () => {
    const about = detail('4')!;
    expect(about.machine).toBeUndefined();
    expect(about.brief).toBeUndefined();
    expect(about.checks).toEqual([]);
    expect(about.reason).toBeUndefined();
  });

  it('reads a part of a waiting plan', () => {
    const parts = [
      part('p1', { task: 'Làm\nthế này', done: 'Test xanh', check: 'npm test', files: ['a.ts'] }),
    ];
    const about = detail('p1', [one('shop', { plan: { planId: 'p', parts } })])!;
    expect(about).toMatchObject({
      brief: 'Làm\nthế này',
      doneWhen: 'Test xanh',
      checks: ['npm test'],
      files: ['a.ts'],
      planned: true,
      given: false,
    });
  });

  it('takes the check from the proofs, each once, and the reason of a failure', () => {
    const proofs = [1, 2].map((at) => ({ at, ok: at === 2, command: 'npm test' }));
    const list = [
      one('shop', { jobs: [job('1', { state: 'failed', error: 'Error: hết giờ', proofs })] }),
    ];
    expect(detail('1', list)).toMatchObject({ checks: ['npm test'], reason: 'hết giờ' });
    expect(detail('1', list)!.proofs.map(({ at }) => at)).toEqual([2, 1]);
  });

  it('brings the question it asks', () => {
    const list = [one('shop', { jobs: [job('1', { to: 'w' })] }), worker];
    expect(detail('1', list, [entry('q', { owner: 'w' })])!.question?.entry.id).toBe('q');
  });

  it('is nothing for a part that is gone', () => {
    expect(detail('9')).toBeUndefined();
  });
});
