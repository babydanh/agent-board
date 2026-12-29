/**
 * TraceView: "Vết", every command of a project or of everybody, newest first. Only the rows in
 * sight are drawn, and pages are read as one scrolls down.
 */

import {
  type CSSProperties,
  memo,
  type RefCallback,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react';

import type { OrchestraTraceLine } from '../../../../core/src/orchestra.js';
import type { OrchestraClient } from '../../orchestra/client.js';
import { useClient } from '../../orchestra/hooks.js';
import { Icon } from '../components/Icon.js';
import { Dialog } from './Dialog.js';
import { whenOpen } from './signIn.js';
import { TraceOutput } from './TraceOutput.js';
import {
  exitWords,
  NO_TRACE,
  tookWords,
  topOf,
  type TraceQuery,
  traceReader,
  whatWords,
  whenWords,
  windowOf,
} from './traceRows.js';

const ROW_PX = 34;
/** Narrow, the command stands above who ran it and when. */
const NARROW_PX = 620;
const NARROW_ROW_PX = 52;
const TYPING_MS = 250;
/** A row shows one line; a script of many pages would weigh on every one drawn. */
const ROW_CHARS = 400;

interface RowProps {
  line: OrchestraTraceLine;
  at: number;
  count: number;
  top: number;
  /** Today's lines show the time alone. */
  now: number;
  open: boolean;
  onToggle: (at: number) => void;
  /** Hears how tall the open part is. */
  measure?: RefCallback<HTMLDivElement>;
}

function Whole({ line }: { line: OrchestraTraceLine }) {
  const about = [
    new Date(line.at).toLocaleString('vi-VN'),
    line.job,
    line.folder,
    `${line.lines} dòng`,
  ];
  return (
    <>
      <pre className="cv-out cv-trace-what" tabIndex={0} role="region" aria-label="Toàn bộ lệnh">
        {whatWords(line)}
      </pre>
      <p className="cv-out-note">{about.filter(Boolean).join(' · ')}</p>
      <TraceOutput id={line.id} />
    </>
  );
}

export const TraceRow = memo(function TraceRow(props: RowProps) {
  const { line, at, count, top, now, open, onToggle, measure } = props;
  return (
    <li
      style={{ transform: `translateY(${top}px)` }}
      data-failed={line.failed}
      aria-posinset={at + 1}
      aria-setsize={count}
    >
      <button type="button" aria-expanded={open} onClick={() => onToggle(at)}>
        <time dateTime={new Date(line.at).toISOString()}>{whenWords(line.at, now)}</time>
        <b title={line.job}>{line.who}</b>
        <code>{whatWords(line).slice(0, ROW_CHARS)}</code>
        <em title={line.failed ? 'Lệnh hỏng' : 'Mã thoát'}>{exitWords(line)}</em>
        <span>{tookWords(line.ms)}</span>
      </button>
      {open && (
        <div ref={measure} className="cv-trace-open">
          <Whole line={line} />
        </div>
      )}
    </li>
  );
});

/** The rows `query` finds, read again when it changes; `query` stays the same object until then. */
function useTrace(client: OrchestraClient, query: TraceQuery) {
  const [list, setList] = useState(NO_TRACE);
  const reader = useMemo(
    () => traceReader((params) => client.request('trace.list', params), setList),
    [client],
  );
  useEffect(() => {
    reader.ask(query);
    return reader.close;
  }, [reader, query]);
  // One that failed because the line was down is asked again when it is back.
  useEffect(() => whenOpen(client, reader.more), [client, reader]);
  return { list, reader };
}

/** How large an element is, followed as it changes. */
function useSize() {
  const [size, setSize] = useState({ width: 0, height: 0 });
  const ref = useCallback((element: HTMLElement | null) => {
    if (!element) return;
    const observer = new ResizeObserver(() =>
      setSize({ width: element.offsetWidth, height: element.offsetHeight }),
    );
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  return { ...size, ref };
}

function Rows({ client, query }: { client: OrchestraClient; query: TraceQuery }) {
  const { list, reader } = useTrace(client, query);
  const { rows, next, busy, trouble } = list;
  const box = useRef<HTMLDivElement>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [now] = useState(Date.now);
  const [openId, setOpenId] = useState<string>();
  const { width, height, ref: sized } = useSize();
  const { height: extra, ref: measure } = useSize();
  const frame = useCallback(
    (element: HTMLDivElement | null) => {
      box.current = element;
      return sized(element);
    },
    [sized],
  );
  const at = useMemo(
    () => (openId === undefined ? -1 : rows.findIndex((line) => line.id === openId)),
    [rows, openId],
  );
  const opened = { at, extra };
  const rowHeight = width > 0 && width < NARROW_PX ? NARROW_ROW_PX : ROW_PX;
  const { from, to } = windowOf(scrollTop, height, rows.length, rowHeight, opened);
  const drawn = Array.from({ length: to - from }, (_, step) => from + step);
  // The open one stays, however far away: its output is not asked for twice.
  if (at >= 0 && (at < from || at >= to)) drawn.push(at);
  const near = to >= rows.length;
  useEffect(() => {
    if (near && height > 0 && !busy && next !== undefined && !trouble) reader.more();
  }, [reader, near, height, busy, next, trouble]);
  // Another question starts at its top.
  useEffect(() => {
    box.current?.scrollTo({ top: 0 });
  }, [query]);
  const toggle = useCallback(
    (row: number) => {
      // One that closes above must not pull the pressed row away from the pointer.
      if (at >= 0 && row > at) box.current?.scrollBy({ top: -extra });
      setOpenId(row === at ? undefined : rows[row].id);
    },
    [rows, at, extra],
  );
  const narrowed = Boolean(query.owner ?? query.words ?? query.failed);
  let said = `${rows.length.toLocaleString('vi-VN')}${next === undefined ? '' : '+'} lệnh`;
  if (busy) said = 'Đang đọc…';
  else if (trouble) said = '';
  else if (rows.length === 0) said = narrowed ? 'Không có lệnh nào khớp' : 'Chưa có lệnh nào';
  return (
    <>
      <div
        ref={frame}
        className="cv-trace-rows"
        data-narrow={rowHeight === NARROW_ROW_PX}
        aria-busy={busy}
        onScroll={(event) => setScrollTop(event.currentTarget.scrollTop)}
      >
        <ul
          aria-label="Các lệnh đã chạy"
          style={
            {
              height: topOf(rows.length, rowHeight, opened),
              '--row': `${rowHeight}px`,
            } as CSSProperties
          }
        >
          {drawn.map((row) => (
            <TraceRow
              key={rows[row].id}
              line={rows[row]}
              at={row}
              count={next === undefined ? rows.length : -1}
              top={topOf(row, rowHeight, opened)}
              now={now}
              open={row === at}
              onToggle={toggle}
              measure={measure}
            />
          ))}
        </ul>
      </div>
      <footer className="cv-trace-foot">
        <p role="status">{said}</p>
        {trouble && (
          <p role="alert">
            Chưa đọc được: {trouble}
            <button type="button" onClick={reader.more}>
              Thử lại
            </button>
          </p>
        )}
      </footer>
    </>
  );
}

interface Props {
  /** A project or a worker; without it, everything. */
  id?: string;
  name?: string;
  /** Who can be chosen alone. */
  people: readonly { id: string; name: string }[];
  onClose: () => void;
}

export function TraceView({ id, name, people, onClose }: Props) {
  const client = useClient();
  const [typed, setTyped] = useState('');
  const [words, setWords] = useState('');
  const [owner, setOwner] = useState('');
  const [failed, setFailed] = useState(false);
  const [round, setRound] = useState(0);
  useEffect(() => {
    const timer = window.setTimeout(() => setWords(typed.trim()), TYPING_MS);
    return () => window.clearTimeout(timer);
  }, [typed]);
  const query = useMemo<TraceQuery>(
    () => ({
      ...(id !== undefined && { id }),
      ...(owner && { owner }),
      ...(words && { words }),
      ...(failed && { failed }),
    }),
    // eslint-disable-next-line react-hooks/exhaustive-deps -- `round` asks the same once more
    [id, owner, words, failed, round],
  );
  return (
    <Dialog client={client} title={name ? `Vết · ${name}` : 'Vết'} onClose={onClose}>
      <div className="cv-trace">
        <div className="cv-trace-bar" role="search">
          <input
            name="words"
            value={typed}
            placeholder="Tìm trong lệnh và kết quả…"
            aria-label="Tìm trong lệnh và kết quả"
            autoComplete="off"
            spellCheck={false}
            onChange={(event) => setTyped(event.target.value)}
          />
          {people.length > 1 && (
            <select
              name="owner"
              value={owner}
              aria-label="Của ai"
              onChange={(event) => setOwner(event.target.value)}
            >
              <option value="">Mọi người</option>
              {people.map((one) => (
                <option key={one.id} value={one.id}>
                  {one.name}
                </option>
              ))}
            </select>
          )}
          <label className="cv-check">
            <input
              type="checkbox"
              checked={failed}
              onChange={(event) => setFailed(event.target.checked)}
            />
            Chỉ lệnh hỏng
          </label>
          <button type="button" onClick={() => setRound(round + 1)}>
            <Icon name="refresh" /> Làm mới
          </button>
        </div>
        <Rows client={client} query={query} />
      </div>
    </Dialog>
  );
}
