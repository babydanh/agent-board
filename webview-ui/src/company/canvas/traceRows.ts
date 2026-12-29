/** traceRows: what a command and its output look like, which rows are in sight, and reading them. */

import type {
  OrchestraEngine,
  OrchestraPage,
  OrchestraRequests,
  OrchestraTraceLine,
} from '../../../../core/src/orchestra.js';

/** Claude Code names its other tools in front: one word with a capital letter, or mcp__. */
const OTHER_TOOL = /^(?:mcp__\S+|[A-Z][A-Za-z]*)(?=\s|$)/;
const OMP_SHELL = /^bash\s+/;

/** What a step ran in a shell; nothing when it is a call of another tool. */
export function commandOf(text: string, engine: OrchestraEngine = 'claude'): string | undefined {
  if (engine === 'omp') return OMP_SHELL.test(text) ? text.replace(OMP_SHELL, '') : undefined;
  return OTHER_TOOL.test(text) ? undefined : text;
}

/** The same for a line of the trace, which has its tool by itself. */
export function whatWords({ tool, what }: Pick<OrchestraTraceLine, 'tool' | 'what'>): string {
  return /^(bash|powershell)$/i.test(tool) ? `$ ${what}` : `${tool} ${what}`;
}

/**
 * A shortened output. `left`: there is more, in the words the server said it with; it says nothing
 * where it cut in the middle of a line. `exit`: Claude Code writes a bad one on the first line.
 */
export function readResult(said: string): { text: string; left?: string; exit?: number } {
  const [head = '', code] = /^Exit code (\d+)(?:\n|$)/.exec(said) ?? [];
  const rest = said.slice(head.length);
  const [left] = /… \+\d+ dòng$/.exec(rest) ?? [];
  const text = left === undefined ? rest : rest.slice(0, -left.length).trimEnd();
  return {
    text,
    ...(left !== undefined ? { left } : rest.endsWith('…') && { left: '' }),
    ...(code !== undefined && { exit: Number(code) }),
  };
}

const TIME = new Intl.DateTimeFormat('vi-VN', {
  hour: '2-digit',
  minute: '2-digit',
  second: '2-digit',
});
const DAY = new Intl.DateTimeFormat('vi-VN', {
  day: '2-digit',
  month: '2-digit',
  hour: '2-digit',
  minute: '2-digit',
});

/** The time alone today, with the day on any other. */
export function whenWords(at: number, now: number): string {
  const today = new Date(at).toDateString() === new Date(now).toDateString();
  return (today ? TIME : DAY).format(at);
}

export function tookWords(ms: number | undefined): string {
  if (ms === undefined) return '';
  if (ms < 1000) return `${Math.round(ms)} ms`;
  const seconds = Math.round(ms / 1000);
  if (seconds < 60) return `${(ms / 1000).toLocaleString('vi-VN', { maximumFractionDigits: 1 })} s`;
  return `${Math.floor(seconds / 60)} p ${String(seconds % 60).padStart(2, '0')} s`;
}

export const exitWords = ({ exit, failed }: OrchestraTraceLine): string =>
  exit === undefined ? (failed ? 'lỗi' : '') : String(exit);

/** Drawn above and below what is in sight, so a quick scroll finds rows there. */
const SPARE_ROWS = 8;

/** The row that is open and how much taller that makes it; `at` is -1 when none is. */
export interface Opened {
  at: number;
  extra: number;
}
const SHUT: Opened = { at: -1, extra: 0 };

/** Where a row starts; of the one after the last, how tall all are together. */
export const topOf = (at: number, rowHeight: number, { at: open, extra }: Opened = SHUT): number =>
  at * rowHeight + (open >= 0 && at > open ? extra : 0);

/** The rows to draw: from `from` up to, not with, `to`. */
export function windowOf(
  scrollTop: number,
  height: number,
  count: number,
  rowHeight: number,
  opened: Opened = SHUT,
): { from: number; to: number } {
  const foot = (opened.at + 1) * rowHeight;
  const rowAt = (y: number) => {
    const inside = opened.at >= 0 && y > foot;
    return (inside ? Math.max(foot, y - opened.extra) : y) / rowHeight;
  };
  const within = (row: number) => Math.min(count, Math.max(0, row));
  return {
    from: within(Math.min(Math.floor(rowAt(scrollTop)), count) - SPARE_ROWS),
    to: within(Math.ceil(rowAt(scrollTop + height)) + SPARE_ROWS),
  };
}

export type TraceQuery = Omit<OrchestraRequests['trace.list']['params'], 'after'>;
type Answer =
  { ok: true; data: OrchestraPage<OrchestraTraceLine> } | { ok: false; message: string };

export interface TraceList {
  rows: readonly OrchestraTraceLine[];
  /** Where the next page starts; nothing at the end. */
  next?: string;
  busy: boolean;
  trouble: string;
}
export const NO_TRACE: TraceList = { rows: [], busy: true, trouble: '' };

/** Reads the trace page after page; `tell` hears of every change. */
export function traceReader(
  request: (params: OrchestraRequests['trace.list']['params']) => Promise<Answer>,
  tell: (list: TraceList) => void,
) {
  let list = NO_TRACE;
  let query: TraceQuery = {};
  // An answer to a question asked before the newest one is let go.
  let round = 0;
  const put = (over: Partial<TraceList>) => {
    list = { ...list, ...over };
    tell(list);
  };
  const read = async () => {
    const mine = round;
    put({ busy: true, trouble: '' });
    while (list.busy) {
      const after = list.next;
      const answer = await request({ ...query, ...(after !== undefined && { after }) });
      if (mine !== round) return;
      // The rows of the question before stand until this one is answered, whichever way.
      const rows = after === undefined ? [] : list.rows;
      if (!answer.ok) return put({ rows, busy: false, trouble: answer.message });
      const { items, next } = answer.data;
      // Few match: a page can be empty and not be the last. One that leads to itself is.
      const on = next === after ? undefined : next;
      put({
        rows: [...rows, ...items],
        next: on,
        busy: items.length === 0 && on !== undefined,
      });
    }
  };
  return {
    /** Starts anew. */
    ask(wanted: TraceQuery) {
      round += 1;
      query = wanted;
      list = { ...list, next: undefined };
      void read();
    },
    /** The next page, or once more the one that failed. */
    more() {
      if (!list.busy && (list.next !== undefined || list.trouble !== '')) void read();
    },
    close() {
      round += 1;
    },
  };
}
