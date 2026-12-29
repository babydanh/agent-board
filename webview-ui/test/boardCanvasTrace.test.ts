import { createElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { OrchestraTraceLine } from '../../core/src/orchestra.js';
import { type OutputRead, OutputView } from '../src/company/canvas/TraceOutput.js';
import {
  commandOf,
  exitWords,
  readResult,
  tookWords,
  topOf,
  type TraceList,
  traceReader,
  whenWords,
  windowOf,
} from '../src/company/canvas/traceRows.js';
import { TraceRow, TraceView } from '../src/company/canvas/TraceView.js';
import { ClientContext } from '../src/orchestra/hooks.js';
import { connect } from './orchestra/support.js';

const line = (id: string, over: Partial<OrchestraTraceLine> = {}): OrchestraTraceLine => ({
  id,
  at: 1,
  owner: 'o3',
  who: 'Web',
  tool: 'Bash',
  what: 'cargo test',
  failed: false,
  lines: 3,
  ...over,
});
const html = (element: ReactElement) =>
  renderToStaticMarkup(createElement(ClientContext, { value: connect([]).client }, element));

describe('a step of a terminal', () => {
  it('TC-TRACE-01 tells a command of a shell from any other tool', () => {
    expect(commandOf('git status')).toBe('git status');
    expect(commandOf('CI=1 npm test')).toBe('CI=1 npm test');
    expect(commandOf('Get-ChildItem src')).toBe('Get-ChildItem src');
    for (const other of ['Read gia.ts', 'TodoWrite', 'mcp__codegraph__explore a'])
      expect(commandOf(other)).toBeUndefined();
    // omp names the tool in front of every call, in small letters.
    expect(commandOf('bash git status', 'omp')).toBe('git status');
    expect(commandOf('read gia.ts', 'omp')).toBeUndefined();
  });
  it('TC-TRACE-02 takes the exit and what was left out off the output', () => {
    expect(readResult('a\nb\n… +19 dòng')).toEqual({ text: 'a\nb', left: '… +19 dòng' });
    expect(readResult('a rất dài…')).toEqual({ text: 'a rất dài…', left: '' });
    expect(readResult('Exit code 101\nerror: x')).toEqual({ text: 'error: x', exit: 101 });
    expect(readResult('Exit code 2')).toEqual({ text: '', exit: 2 });
    expect(readResult('+19 dòng')).toEqual({ text: '+19 dòng' });
  });
});

describe('the whole output', () => {
  const view = (read: OutputRead) =>
    renderToStaticMarkup(createElement(OutputView, { read, onAgain: () => {} }));

  it('TC-TRACE-03 says that it comes, why it did not, and that there was none', () => {
    expect(view({})).toContain('Đang đọc');
    const failed = view({ trouble: 'Mất kết nối' });
    expect(failed).toContain('role="alert"');
    expect(failed).toContain('Mất kết nối');
    expect(failed).toContain('Thử lại');
    expect(view({ data: { output: '' } })).toContain('Không in ra gì');
  });
  it('TC-TRACE-04 is shown as it is, in a box that keeps the wheel, with what was cut said', () => {
    const shown = view({ data: { output: 'a <b>\n  c', cut: 122_880 } });
    expect(shown).toContain('a &lt;b&gt;\n  c');
    expect(shown).toContain('120 KB');
    // The canvas leaves the wheel to what has this class.
    expect(shown).toMatch(/<pre class="cmd [^>]*tabindex="0"/);
    expect(view({ data: { output: 'a' } })).not.toContain('KB');
  });
});

describe('the rows in sight', () => {
  it('TC-TRACE-05 are few, however many there are', () => {
    const { from, to } = windowOf(180_000, 600, 10_000, 36);
    expect(from).toBeLessThanOrEqual(5000);
    expect(to).toBeGreaterThanOrEqual(5017);
    expect(to - from).toBeLessThan(40);
    expect(windowOf(0, 600, 3, 36)).toEqual({ from: 0, to: 3 });
    expect(windowOf(0, 600, 0, 36)).toEqual({ from: 0, to: 0 });
    // The list became shorter than where it was scrolled to.
    const past = windowOf(90_000, 600, 20, 36);
    expect(past.from).toBeLessThan(20);
    expect(past.to).toBe(20);
    expect(windowOf(-50, 600, 100, 36).from).toBe(0);
  });
  it('TC-TRACE-06 leave room below the one that is open', () => {
    const opened = { at: 10, extra: 1000 };
    expect(topOf(10, 36, opened)).toBe(360);
    expect(topOf(11, 36, opened)).toBe(11 * 36 + 1000);
    expect(topOf(100, 36, { at: -1, extra: 1000 })).toBe(3600);
    // In the middle of the open one: its neighbours, not those 1000 px further.
    const inside = windowOf(800, 300, 1000, 36, opened);
    expect(inside.from).toBeLessThanOrEqual(10);
    expect(inside.to).toBeLessThan(30);
    // Below it, the rows are those that stand there.
    const below = windowOf(topOf(500, 36, opened), 300, 1000, 36, opened);
    expect(below.from).toBeLessThanOrEqual(500);
    expect(below.from).toBeGreaterThan(480);
    expect(below.to).toBeGreaterThanOrEqual(508);
  });
});

describe('reading the trace', () => {
  type Answer = Parameters<Parameters<typeof traceReader>[0]>[0];
  const reading = () => {
    const asked: { params: Answer; answer: (items: string[], next?: string) => void }[] = [];
    const failing: ((message: string) => void)[] = [];
    let list: TraceList | undefined;
    const reader = traceReader(
      (params) =>
        new Promise((resolve) => {
          asked.push({
            params,
            answer: (items, next) =>
              resolve({ ok: true, data: { items: items.map((id) => line(id)), next } }),
          });
          failing.push((message) => resolve({ ok: false, message }));
        }),
      (now) => {
        list = now;
      },
    );
    const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
    return {
      reader,
      asked,
      failing,
      settle,
      list: () => list!,
      ids: () => list!.rows.map((r) => r.id),
    };
  };

  it('TC-TRACE-07 goes on from the last page, and stops at the end', async () => {
    const { reader, asked, settle, list, ids } = reading();
    reader.ask({ id: 'o1' });
    expect(list().busy).toBe(true);
    // One page at a time.
    reader.more();
    expect(asked).toHaveLength(1);
    asked[0].answer(['a', 'b'], 'b');
    await settle();
    expect(list()).toMatchObject({ busy: false, next: 'b' });
    reader.more();
    expect(asked[1].params).toEqual({ id: 'o1', after: 'b' });
    asked[1].answer(['c']);
    await settle();
    expect(ids()).toEqual(['a', 'b', 'c']);
    reader.more();
    expect(asked).toHaveLength(2);
  });
  it('TC-TRACE-08 goes on by itself over an empty page that is not the last', async () => {
    const { reader, asked, settle, ids, list } = reading();
    reader.ask({ words: 'x' });
    asked[0].answer([], 'p1');
    await settle();
    expect(list().busy).toBe(true);
    asked[1].answer(['z']);
    await settle();
    expect(ids()).toEqual(['z']);
    expect(list().busy).toBe(false);
  });
  it('TC-TRACE-09 lets a late answer to an older question go', async () => {
    const { reader, asked, settle, ids } = reading();
    reader.ask({ words: 'a' });
    reader.ask({ words: 'ab' });
    asked[1].answer(['new']);
    await settle();
    asked[0].answer(['old'], 'more');
    await settle();
    expect(ids()).toEqual(['new']);
    expect(asked).toHaveLength(2);
  });
  it('TC-TRACE-10 keeps what it has when a page fails, and tries that page again', async () => {
    const { reader, asked, failing, settle, ids, list } = reading();
    reader.ask({});
    asked[0].answer(['a'], 'a');
    await settle();
    reader.more();
    failing[1]('Mất kết nối');
    await settle();
    expect(list()).toMatchObject({ busy: false, trouble: 'Mất kết nối' });
    expect(ids()).toEqual(['a']);
    reader.more();
    expect(asked[2].params).toEqual({ after: 'a' });
    asked[2].answer(['b']);
    await settle();
    expect(ids()).toEqual(['a', 'b']);
    expect(list().trouble).toBe('');
    // Rows of the question before are no answer to one that failed.
    reader.ask({ failed: true });
    failing[3]('Hỏng');
    await settle();
    expect(ids()).toEqual([]);
    // The first page can be tried again too.
    reader.more();
    expect(asked[4].params).toEqual({ failed: true });
  });
  it('TC-TRACE-11 tells nobody once it is closed', async () => {
    const { reader, asked, settle, list } = reading();
    reader.ask({});
    reader.close();
    asked[0].answer(['a']);
    await settle();
    expect(list().rows).toEqual([]);
  });
});

describe('the view of the trace', () => {
  it('TC-TRACE-12 says when, how it ended and how long it took', () => {
    const now = new Date(2026, 11, 28, 15).getTime();
    expect(whenWords(new Date(2026, 11, 28, 9, 5, 7).getTime(), now)).toBe('09:05:07');
    expect(whenWords(new Date(2026, 11, 27, 9, 5, 7).getTime(), now)).toMatch(/27.12/);
    expect(tookWords(undefined)).toBe('');
    expect(tookWords(320)).toBe('320 ms');
    expect(tookWords(5321)).toBe('5,3 s');
    expect(tookWords(59_990)).toBe('1 p 00 s');
    expect(tookWords(125_000)).toBe('2 p 05 s');
    expect(exitWords(line('a', { exit: 101, failed: true }))).toBe('101');
    expect(exitWords(line('a', { failed: true }))).toBe('lỗi');
    expect(exitWords(line('a'))).toBe('');
  });
  const row = (over: Partial<OrchestraTraceLine>, open = false) =>
    html(
      createElement(TraceRow, {
        line: line('a', over),
        at: 4,
        count: 9,
        top: 144,
        now: 1,
        open,
        onToggle: () => {},
      }),
    );
  it('TC-TRACE-13 shows a command on one line, and all of it with its output when open', () => {
    const what = 'cargo test \\\n  -p shop';
    const over = { what, exit: 101, failed: true, ms: 5321, job: 'Sửa giá', folder: 'C:/w' };
    const shut = row(over);
    for (const said of ['$ cargo test', 'Web', '101', '5,3 s', 'aria-expanded="false"'])
      expect(shut).toContain(said);
    expect(shut).toContain('data-failed="true"');
    expect(shut).toContain('aria-posinset="5"');
    expect(shut).not.toContain('Đang đọc');
    const open = row(over, true);
    for (const said of [what, 'C:/w', 'Sửa giá', 'aria-expanded="true"', 'Đang đọc'])
      expect(open).toContain(said);
    expect(row({ tool: 'Read', what: 'gia.ts' })).toContain('Read gia.ts');
  });
  it('TC-TRACE-14 is a window that can be narrowed by worker, words and failure', () => {
    const people = [
      { id: 'o3', name: 'Web' },
      { id: 'o4', name: 'Kho' },
    ];
    const view = html(
      createElement(TraceView, { id: 'o1', name: 'Bán hàng', people, onClose: () => {} }),
    );
    for (const said of ['Vết · Bán hàng', 'Mọi người', '>Kho<', 'Chỉ lệnh hỏng', 'Làm mới'])
      expect(view).toContain(said);
    expect(view).toContain('aria-label="Tìm trong lệnh và kết quả"');
    expect(view).toContain('Đang đọc');
    const all = html(createElement(TraceView, { people: [], onClose: () => {} }));
    expect(all).toContain('aria-label="Vết"');
    expect(all).not.toContain('<select');
  });
});
