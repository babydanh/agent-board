/**
 * Tile: a conductor or one of its children as a terminal on the canvas: who it is and where it
 * works on top, what it says and does in the middle, what it asks and the box to write to it below.
 */

import {
  type CSSProperties,
  type KeyboardEvent,
  memo,
  type PointerEvent,
  type ReactNode,
  useEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from 'react';
import { flushSync } from 'react-dom';

import type {
  JobState,
  Orchestra,
  OrchestraEngine,
  OrchestraJob,
  OrchestraLogLine,
} from '../../../../core/src/orchestra.js';
import { Ask } from '../../orchestra/Ask.js';
import { draftKey } from '../../orchestra/client.js';
import MessageBox from '../../orchestra/desktop/MessageBox.js';
import { useClient, useOrchestra } from '../../orchestra/hooks.js';
import { Icon } from '../components/Icon.js';
import { SessionFace } from '../projects/SessionFace.js';
import type { Finding } from './BoardCanvas.js';
import type { Box } from './canvasLayout.js';
import { type CanvasFace, faceLook } from './canvasModel.js';
import { sameValue } from './canvasSame.js';
import type { ChildAction } from './ChildCard.js';
import { reasonOf, stateWords } from './jobWords.js';
import { pushAsk } from './needs.js';
import { Place } from './Place.js';
import { bulleted, plain } from './plain.js';
import { PushAsk } from './PushAsk.js';
import { removingOf, UNDO_MS } from './removing.js';
import { Parts, Rich } from './Rich.js';
import { partsOf } from './richLines.js';
import { atRest, isUnread, lastAsked, type Role, roleOf, ROLES, whatItIs } from './roles.js';
import { StateIcon } from './StateIcon.js';
import {
  clock,
  countDone,
  type Given,
  headWords,
  heldBy,
  linesFrom,
  machineOf,
  markOf,
  tally,
  type Task,
  wordsOf,
} from './tasks.js';
import { TileCmd } from './TileCmd.js';
import { type Side, SIDES } from './tileLayout.js';
import { ToEnd } from './ToEnd.js';
import { TraceOutput } from './TraceOutput.js';
import { commandOf, readResult } from './traceRows.js';

/** The newest lines a tile draws; the whole of it is in the panel. */
const LINES = 60;

/** `onPress`: it was let go where it was taken. */
export type Grab = (
  event: PointerEvent,
  key: string,
  how: 'move' | Side,
  onPress?: () => void,
) => void;

/** What a press in a tile is for itself: it does not take hold of the tile. */
const OWN_PRESS = 'button, input, select, textarea, a, summary, .q, .cv-out';
/** Where one types in a tile. */
const TYPES_IN = '.xterm-helper-textarea, .cv-tile-say input';

const OPENS = 'Bấm để mở cmd';
/** One program works in a session at a time. */
const OPENS_LATER = 'Mở khi xong lượt';

interface Row {
  /** Who it is, when rows change their places: what was opened stays open. */
  id?: string;
  text: string;
  state: JobState;
  /** Who has it and how far it is. */
  note?: string;
  /** Goes to who has it. */
  onPress?: () => void;
  /** Parts that wait for one thing: `text` says it once, and they open below. */
  rows?: Row[];
}

interface Props {
  face: CanvasFace;
  /** The conductor, also of a child. */
  orchestra: Orchestra;
  box: Box;
  readOnly: boolean;
  /** Only its bar is drawn; it works on. */
  folded: boolean;
  /** The frame around it says who it is. */
  framed: boolean;
  onFold: () => void;
  /** It fills the window: how much larger it is drawn, against the zoom of the canvas. */
  scale?: number;
  /** Fills the window, or goes back to its place. */
  onWide: () => void;
  /** Its log is read as it is written. */
  follow: boolean;
  /** It is the one typed in last: only that one may show its Claude Code itself. */
  live: boolean;
  onLive: () => void;
  /** An item of the desk that it waits for. */
  asked?: string;
  /** What the one above gave it. */
  given?: Given;
  /** How long it is at it, and since when it is silent. */
  timing?: string;
  /** Its work was pressed in the list beside the canvas. */
  found?: Finding;
  /** The work it gave, what goes on first. */
  tasks?: readonly Task[];
  onFind?: (task: Task) => void;
  /** That item is open at the desk. */
  answered?: boolean;
  onAnswer?: (id: string) => void;
  onOpen: (face: CanvasFace) => void;
  onHalt: () => void;
  /** Opens or closes the branch below a project. */
  onToggle: () => void;
  /** Resolves with why it did not go, or with nothing. */
  onAct: (action: ChildAction) => Promise<string>;
  onGrab: Grab;
}

/** How a line of a terminal is coloured: what was added, taken away, passed or failed. */
function toneOf(line: string): string | undefined {
  if (/^\s*(\+|✓|✔)/.test(line)) return 'add';
  if (/^\s*(-(?!\s)|−|✗|✘|×)/.test(line)) return 'del';
  return /^\s*[●•⎿]/.test(line) ? 'act' : undefined;
}

interface LineProps {
  text: string;
  tone?: string;
  /** The work that was looked for was given here. */
  given?: boolean;
}

const Line = memo(function Line({ text, tone, given }: LineProps) {
  const kind = tone ?? toneOf(text);
  const said = kind === undefined || kind === 'act' || kind === 'user';
  return (
    <div data-tone={kind} data-given={given}>
      {kind === 'text' ? <Rich text={text} /> : said ? <Parts parts={partsOf(text)} /> : text}
    </div>
  );
});

/** What came back, below the call: its first lines, or in their place the whole of it. */
function Result({ step, asks }: { step: OrchestraLogLine; asks: boolean }) {
  const [open, setOpen] = useState(false);
  const { text, left, exit } = readResult(step.text);
  const trace = asks && left !== undefined ? step.trace : undefined;
  const shown = trace === undefined ? [text, left].filter(Boolean).join('\n') : text;
  return (
    <>
      {open && trace !== undefined ? (
        <TraceOutput id={trace} />
      ) : (
        shown && <Line text={`  ⎿ ${shown.replaceAll('\n', '\n    ')}`} tone="result" />
      )}
      {trace !== undefined && (
        <button
          type="button"
          className="cv-tile-more"
          aria-expanded={open}
          onClick={() => setOpen(!open)}
        >
          {open ? 'Thu lại' : left || 'Xem hết'}
        </button>
      )}
      {exit !== undefined && exit !== 0 && <Line text={`    mã thoát ${exit}`} tone="act" />}
    </>
  );
}

interface StepProps {
  step: OrchestraLogLine;
  engine?: OrchestraEngine;
  /** The whole of an output may be asked for. */
  asks: boolean;
}

/** What it did: a command as in a shell, any other call as in Claude Code. */
function Step({ step, engine, asks }: StepProps) {
  if (step.kind === 'result') return <Result step={step} asks={asks} />;
  if (step.kind !== 'tool') return <Line text={bulleted(step.text)} />;
  const command = commandOf(step.text, engine);
  return <Line text={command === undefined ? `● ${step.text}` : `$ ${command}`} tone="tool" />;
}

/** The talk with a conductor and what it does itself; a job it gave is one line of it. */
function Talk({
  orchestra,
  asks,
  found,
}: {
  orchestra: Orchestra;
  asks: boolean;
  found?: Finding;
}) {
  const root = useRef<HTMLDivElement>(null);
  const round = found?.round;
  useEffect(() => {
    const line = round === undefined ? null : root.current!.querySelector('[data-given]');
    const text = line?.closest<HTMLElement>('.cv-tile-text');
    if (!line || !text) return;
    // Not scrollIntoView: it would move the canvas under the tiles too. The canvas is zoomed.
    const box = text.getBoundingClientRect();
    const zoom = box.height / text.offsetHeight || 1;
    text.scrollTop += (line.getBoundingClientRect().top - box.top) / zoom;
  }, [round]);
  const received = isUnread(orchestra);
  const jobs = new Map(orchestra.jobs.map((job) => [job.id, job]));
  const items = [
    ...orchestra.chat.map((item) => ({ seq: Number(item.id.slice(1)), at: item.at, item })),
    ...(orchestra.steps ?? []).map((step) => ({ seq: step.seq, at: step.at, step })),
  ].sort((a, b) => a.seq - b.seq);
  const { lines: shown, given } = linesFrom(items, LINES, found?.since);
  const lines = shown.map((one) => {
    if ('step' in one)
      return <Step key={`s${one.seq}`} step={one.step} engine={orchestra.engine} asks={asks} />;
    const { item } = one;
    if (item.kind === 'job') {
      const job = jobs.get(item.jobId);
      return (
        job && (
          <Line
            key={item.id}
            text={`● ${job.title}`}
            tone={`job-${job.state}`}
            given={one === given || undefined}
          />
        )
      );
    }
    const said = { user: `› ${item.text}`, text: item.text, error: plain(item.text) }[item.kind];
    return <Line key={item.id} text={said} tone={item.kind} given={one === given || undefined} />;
  });
  return (
    <div ref={root}>
      {lines}
      {received && <Line text="✓ Đã nhận, sẽ đọc ngay khi tới lượt" tone="busy" />}
    </div>
  );
}

/** What a child was told, then what it prints. */
function Log({
  id,
  job,
  follow,
  waits,
  ...how
}: Omit<StepProps, 'step'> & {
  id: string;
  job: OrchestraJob;
  follow: boolean;
  waits?: string;
}) {
  const client = useClient();
  const jobId = job.id;
  useEffect(() => {
    if (!follow) return;
    client.openLog(id, jobId);
    return () => client.closeLog(id, jobId);
  }, [client, id, jobId, follow]);
  const log = useSyncExternalStore(
    client.subscribe,
    () => client.getState().logs[draftKey(id, jobId)],
    () => undefined,
  );
  const lines = log?.lines.length
    ? log.lines.slice(-LINES).map((line) => <Step key={line.seq} step={line} {...how} />)
    : job.tail.map((text, at) => <Line key={at} text={bulleted(text)} />);
  // An empty tile looks broken: where it stands and why takes the place of what it prints.
  const stands =
    job.state === 'wait' || (job.state === 'run' && (lines.length === 0 || job.reason))
      ? [stateWords(job, waits), job.reason].filter(Boolean).join(' · ')
      : undefined;
  return (
    <>
      <Line text={`› ${job.title}`} tone="user" />
      {lines}
      {stands && <Line text={`✻ ${stands}`} tone="busy" />}
      {job.state === 'failed' && job.error && <Line text={reasonOf(job.error)} tone="error" />}
    </>
  );
}

function Proof({ job }: { job: OrchestraJob }) {
  const last = job.proofs?.at(-1);
  if (last === undefined) return null;
  return (
    <p className="cv-tile-proof" data-ok={last.ok}>
      <b>Bằng chứng</b>
      <code>
        {last.ok ? '✓' : '✗'} {last.command ?? last.file ?? last.text}
      </code>
      {last.exit !== undefined && <span>mã {last.exit}</span>}
    </p>
  );
}

interface WriteProps {
  id: string;
  jobId?: string;
  name: string;
  placeholder: string;
  /** Typed as in a terminal: a prompt before it, sent with Enter. */
  prompt: boolean;
}

function WriteBox({ id, jobId, name, placeholder, prompt }: WriteProps) {
  const client = useClient();
  const draft = useOrchestra((state) => state.drafts[draftKey(id, jobId)]);
  const back = useRef(0);
  // As in a shell: the arrows bring back what was sent before.
  const recall = (event: KeyboardEvent) => {
    const step = { ArrowUp: 1, ArrowDown: -1 }[event.key];
    if (!step || !prompt || event.nativeEvent.isComposing) return;
    event.preventDefault();
    const chat = client.getState().orchestras.find((one) => one.id === id)?.chat ?? [];
    const sent = chat.flatMap((item) => (item.kind === 'user' ? [item.text] : [])).reverse();
    back.current = Math.min(sent.length, Math.max(0, back.current + step));
    client.setDraft(id, jobId, sent[back.current - 1] ?? '');
  };
  return (
    <form
      className="cv-tile-say"
      data-prompt={prompt}
      onMouseDown={(event) => {
        // The ground around the prompt must not take the caret away from it.
        if (prompt && !(event.target as Element).closest('input')) event.preventDefault();
      }}
      onSubmit={(event) => {
        event.preventDefault();
        client.sendDraft(id, jobId);
        back.current = 0;
      }}
    >
      <input
        value={draft?.text ?? ''}
        placeholder={placeholder}
        aria-label={`Nhắn ${name}`}
        autoComplete="off"
        onChange={(event) => client.setDraft(id, jobId, event.target.value)}
        onKeyDown={recall}
      />
      {!prompt && (
        <button type="submit" disabled={draft?.busy}>
          Gửi
        </button>
      )}
      {draft?.error && <p role="alert">{draft.error}</p>}
      <MessageBox orchestra={{ id }} jobId={jobId} />
    </form>
  );
}

/** What it asks, and the box to write in: words there are a message, never the answer. */
function Foot({
  orchestra,
  job,
  name,
}: {
  orchestra: Orchestra;
  job?: OrchestraJob;
} & Pick<WriteProps, 'name'>) {
  const { id } = orchestra;
  const ask = job ? job.ask : orchestra.ask;
  const branch = job?.consent;
  let asked: ReactNode = null;
  if (ask) asked = <Ask key={ask.id} orchestraId={id} ask={ask} />;
  else if (job && branch !== undefined)
    asked = (
      <PushAsk
        item={{ orchestraId: id, who: name, ask: pushAsk(job.id, branch) }}
        push={{ jobId: job.id, branch }}
      />
    );
  const placeholder = !job && orchestra.chat.length === 0 ? 'Giao việc…' : 'Nhắn…';
  return (
    <>
      {asked && <div className="orchestra-ui cv-ask cv-tile-ask">{asked}</div>}
      <WriteBox id={id} jobId={job?.id} prompt={!job} {...{ name, placeholder }} />
    </>
  );
}

function Where({
  face,
  orchestra,
  job,
}: Pick<Props, 'face' | 'orchestra'> & { job?: OrchestraJob }) {
  const counted = job?.changes;
  const words = [
    face.waits,
    job?.branch,
    counted && `${counted.files} tệp`,
    job ? undefined : face.changes,
    // How full its memory is.
    !job && orchestra.context ? `${Math.round(orchestra.context / 1000)}k token` : undefined,
  ].filter(Boolean);
  return (
    <small>
      {words.length > 0 && <span>{words.join(' · ')}</span>}
      {counted && (
        <>
          <i data-tone="add">+{counted.added}</i> <i data-tone="del">−{counted.removed}</i>
        </>
      )}
    </small>
  );
}

/** The functions are new at every render of the canvas, yet always do the same for one tile. */
function sameTile(a: Props, b: Props): boolean {
  const still = {
    onFold: null,
    onWide: null,
    onLive: null,
    onOpen: null,
    onAnswer: null,
    onHalt: null,
    onToggle: null,
    onAct: null,
    onGrab: null,
    onFind: null,
  };
  return sameValue({ ...a, ...still }, { ...b, ...still });
}

/**
 * Whether the tile shows its own Claude Code, and how it is asked for. Only one tile does: each
 * takes as much memory as a Claude Code.
 */
function useScreen(orchestra: Orchestra, live: boolean) {
  const client = useClient();
  const { id } = orchestra;
  const draft = useOrchestra((state) => state.drafts[draftKey(id)]?.text ?? '');
  const [asked, setAsked] = useState(false);
  const [refused, setRefused] = useState('');
  /** The user chose the text: the cmd goes on behind it, and writing does not bring it up. */
  const [reads, setReads] = useState(false);
  useEffect(() => {
    if (!live) return;
    return () => {
      setAsked(false);
      void client.send({ type: 'screen', id, on: false });
    };
  }, [client, id, live]);
  const ask = async () => {
    setAsked(true);
    const answer = await client.send({ type: 'screen', id, on: true });
    setRefused(answer.ok ? '' : answer.message);
    if (!answer.ok) setAsked(false);
  };
  const leave = () => {
    setAsked(false);
    void client.send({ type: 'screen', id, on: false });
  };
  const show = (what: 'text' | 'cmd') => {
    setReads(what === 'text');
    if (what === 'cmd') void ask();
  };
  // What is being written in the box is finished there.
  const seen = live && orchestra.screen === true && draft === '' && !reads;
  const opening = live && !reads && asked && !orchestra.screen && !orchestra.error;
  return { seen, opening, refused, reads, ask, leave, show };
}

/** A worker on its way out, and how it is sent there and taken back. */
function useRemoving(id: string) {
  const removing = removingOf(useClient());
  const read = () => removing.getState()[id];
  const leaving = useSyncExternalStore(removing.subscribe, read, read);
  return { ...leaving, start: () => removing.start(id), undo: () => removing.undo(id) };
}

/** What is left of the wait. Drawn again meanwhile, it goes on from where it was. */
function LeaveBar({ since }: { since: number }) {
  // Read once: a running animation counts by itself.
  const [delay] = useState(() => since - Date.now());
  return (
    <i className="cv-tile-leaves" aria-hidden="true" style={{ animationDelay: `${delay}ms` }} />
  );
}

/** The work in one line; its steps or parts open with a press, and the text keeps its room. */
function Fold({ line, rows }: { line: ReactNode; rows: readonly Row[] }) {
  return (
    <details className="cv-tile-what">
      <summary>
        <Icon name="chevron-right" />
        {line}
      </summary>
      <Rows rows={rows} />
    </details>
  );
}

function Rows({ rows }: { rows: readonly Row[] }) {
  return (
    <ul className="cv-tile-list">
      {rows.map(({ id, text, state, note, onPress, rows: held }, at) => {
        if (held)
          return (
            <li key={id ?? at} data-state={state} title={text}>
              <details className="cv-held" data-state={state}>
                <summary>
                  <StateIcon state={state} label={wordsOf(state)} />
                  <span>{text}</span>
                </summary>
                <Rows rows={held} />
              </details>
            </li>
          );
        const row = (
          <>
            <StateIcon state={state} label={wordsOf(state)} />
            <span>{text}</span>
            {note && <small>{note}</small>}
          </>
        );
        return (
          <li key={id ?? at} data-state={state} title={text}>
            {onPress ? (
              <button type="button" aria-label={`Tới ${text}`} onClick={onPress}>
                {row}
              </button>
            ) : (
              row
            )}
          </li>
        );
      })}
    </ul>
  );
}

/** What a worker is on and how far; at rest, what it did last and what comes. */
function Work({ given: { now, next, last }, timing }: { given: Given; timing?: string }) {
  if (now) {
    const step = now.steps?.find(({ state }) => state !== 'done');
    const line = (
      <span title={now.task ?? now.title}>
        <b>{now.title}</b>
        {now.steps?.length ? ` · ${countDone(now.steps)}/${now.steps.length}` : ''}
        {timing && ` · ${timing}`}
        {step && ` · ${step.text}`}
      </span>
    );
    if (now.steps?.length) return <Fold line={line} rows={now.steps} />;
    return <div className="cv-tile-what">{line}</div>;
  }
  // What comes counts more than what is over: one line, whichever it is.
  if (next)
    return (
      <div className="cv-tile-what">
        <span title={next.title}>
          <b>Sắp làm:</b> {next.title}
        </span>
      </div>
    );
  return (
    <div className="cv-tile-what">
      {last && (
        <span title={last.title}>
          <b>{last.state === 'done' ? 'Vừa xong' : wordsOf(last.state)}:</b> {last.title}
          {last.endedAt !== undefined && ` · ${clock(last.endedAt)}`}
        </span>
      )}
    </div>
  );
}

/** The work it gave: how far the whole is, what moves and what waits for what. */
function Parted({ tasks, onFind }: { tasks: readonly Task[]; onFind?: (task: Task) => void }) {
  const rowOf = (task: Task, note = task.note): Row => ({
    id: task.jobId,
    text: task.title,
    state: task.state,
    note: [
      task.total > 0 && `${task.done}/${task.total}`,
      note,
      task.ran,
      task.quiet,
      task.twins && `trùng ${task.twins}`,
    ]
      .filter(Boolean)
      .join(' · '),
    onPress: () => onFind?.(task),
  });
  const entries = heldBy(tasks);
  const rows = entries.map((entry) =>
    'tasks' in entry
      ? {
          id: `held:${entry.key}`,
          text: `${entry.tasks.length} phần ${entry.words}`,
          state: entry.state,
          rows: entry.tasks.map((task) =>
            rowOf(task, entry.state === 'wait' && entry.key !== 'after' ? task.who : task.note),
          ),
        }
      : rowOf(entry),
  );
  const whole = tally(tasks);
  const goes = tasks.find(({ state }) => state === 'ask' || state === 'run');
  // The reason most parts wait for.
  const [most] = entries
    .flatMap((entry) => ('tasks' in entry && entry.state === 'wait' ? [entry] : []))
    .sort((a, b) => b.tasks.length - a.tasks.length);
  const waits = most
    ? `${most.tasks.length} ${most.words}`
    : tasks.find(({ state }) => state === 'wait')?.hold?.words;
  const line = (
    <span className="cv-parted">
      <b>
        {whole.done}/{whole.total} việc
      </b>
      {headWords(whole) && ` · ${headWords(whole)}`}
      {whole.doubled > 0 && ' · có trùng'}
      {goes && (
        <small>
          {wordsOf(goes.state)}: {goes.title}
          {goes.quiet && ` · ${goes.quiet}`}
        </small>
      )}
      {waits && <small>{waits}</small>}
    </span>
  );
  return <Fold line={line} rows={rows} />;
}

/** What it is and what it was last asked, under its bar. */
function What({
  face,
  orchestra,
  role,
  given,
  timing,
  tasks = [],
  onFind,
}: Pick<Props, 'face' | 'orchestra' | 'given' | 'timing' | 'tasks' | 'onFind'> & { role: Role }) {
  if (given && role === 'worker') return <Work given={given} timing={timing} />;
  if (role !== 'worker' && tasks.length > 0) return <Parted tasks={tasks} onFind={onFind} />;
  const asked = lastAsked(orchestra);
  return (
    <p className="cv-tile-what">
      {role !== 'worker' && !asked && <span>{whatItIs(role, orchestra, face.peer)}</span>}
      {asked && (
        <span title={asked.slice(0, 400)}>
          <b>Việc gần nhất:</b> {asked.slice(0, 200)}
        </span>
      )}
    </p>
  );
}

export const Tile = memo(function Tile(props: Props) {
  const { face, orchestra, box, readOnly, follow, onOpen, onHalt, onToggle, onAct, onGrab } = props;
  const { folded, framed, onFold, live, onLive, scale, onWide } = props;
  const { asked, answered, onAnswer, given, found, tasks, onFind, timing } = props;
  const wide = scale !== undefined;
  const { job } = face;
  const { main, aside } = face.called ?? { main: face.name };
  const role = roleOf(face, orchestra);
  const mark = markOf(orchestra, given, job);
  const rests = !job && atRest(orchestra);
  const machine = job
    ? job.machine
    : role === 'worker'
      ? machineOf(given?.now, orchestra)
      : orchestra.machine;
  const root = useRef<HTMLElement>(null);
  const [trouble, setTrouble] = useState('');
  const act = async (action: ChildAction) => setTrouble(await onAct(action));
  const busy = orchestra.jobs.some((one) => ['wait', 'run', 'ask'].includes(one.state));
  const again = job && (job.state === 'failed' || job.state === 'stopped');
  const stops = job ? !again && job.state !== 'done' : busy;
  const key = face.id;
  // One that starts subagents of its own has none, nor has a worker.
  const directs =
    orchestra.role === 'lead' || (orchestra.parent !== undefined && orchestra.role !== 'worker');
  // It has one: it opens when one presses the tile or writes to it.
  const hasScreen =
    !job &&
    !readOnly &&
    (directs || orchestra.role === 'worker') &&
    (orchestra.engine ?? 'claude') === 'claude';
  const screen = useScreen(orchestra, hasScreen && live && !folded);
  const asksThere =
    hasScreen &&
    orchestra.screen === true &&
    orchestra.state === 'asking' &&
    !orchestra.ask &&
    !orchestra.plan;
  const leave = useRemoving(orchestra.id);
  // Its files and its branch stay. One that works is stopped first.
  const goes = !job && !readOnly && role === 'worker';
  const leaving = goes && leave.waits === true;
  /** The button pressed makes way for its counterpart, which takes the keyboard from it. */
  const swap = (press: () => void, counterpart: string) => {
    flushSync(press);
    root.current?.querySelector<HTMLElement>(counterpart)?.focus({ preventScroll: true });
  };
  const atWork = orchestra.state === 'running' || orchestra.state === 'asking';
  const said = trouble || screen.refused || (goes && leave.error);
  const inCmd = screen.seen || screen.opening;
  const text = useRef<HTMLDivElement>(null);
  const logged = useOrchestra((state) =>
    job ? state.logs[draftKey(orchestra.id, job.id)]?.lines.at(-1)?.seq : undefined,
  );
  const spoken = job ? undefined : orchestra.chat.at(-1);
  const latest = job
    ? `${logged ?? job.tail.at(-1) ?? ''}`
    : `${spoken?.id} ${orchestra.steps?.at(-1)?.seq}`;
  const type = () => root.current?.querySelector<HTMLElement>(TYPES_IN)?.focus();
  // Large, it is there to be worked in.
  useEffect(() => {
    if (wide) root.current?.querySelector<HTMLElement>(TYPES_IN)?.focus();
  }, [wide]);
  // Anywhere on it takes hold of it; the one typed in is held by its bar, its text is marked.
  const press = (event: PointerEvent) => {
    const target = event.target as Element;
    if (wide || target.closest(OWN_PRESS)) return;
    const typing = root.current!.contains(document.activeElement);
    if (typing && !target.closest('header')) return;
    onGrab(event, key, 'move', type);
  };
  const style = {
    left: box.x,
    top: box.y,
    width: box.width,
    height: box.height,
    transform: wide ? `scale(${scale})` : undefined,
    '--face-hue': face.hue,
  } as CSSProperties;
  return (
    <section
      ref={root}
      className="cv-tile"
      data-terminal={!job}
      style={style}
      onPointerDown={press}
      onFocus={(event) => {
        if (!event.target.matches(TYPES_IN)) return;
        onLive();
        if (hasScreen && !screen.reads) void screen.ask();
      }}
      data-screen={screen.seen}
      aria-label={[main, aside, orchestra.role === 'worker' ? mark.words : face.stateLabel]
        .filter(Boolean)
        .join(', ')}
      data-mood={face.mood}
      data-head={face.head}
      data-asks={job?.consent !== undefined || face.mood === 'waiting' || asked !== undefined}
      data-answered={answered}
      data-selected={face.selected}
      data-folded={folded}
      data-project={!framed && !job && !face.head}
      data-wide={wide}
      data-rest={rests}
      data-state={mark.state}
      data-found={found !== undefined}
      data-leaving={leaving}
    >
      <header
        onDoubleClick={(event) => {
          if (!(event.target as Element).closest('button')) onWide();
        }}
      >
        {!framed && <SessionFace mood={face.mood} hue={face.hue} {...faceLook(face)} />}
        <em className="cv-tile-role" data-role={role} title={whatItIs(role, orchestra, face.peer)}>
          {ROLES[role]}
        </em>
        {!framed && (
          <>
            <b title={job?.task ?? (aside && main)}>{main}</b>
            {aside && (
              <span className="cv-knows" title={aside}>
                {aside}
              </span>
            )}
          </>
        )}
        <span className="cv-tile-mark">
          <StateIcon state={mark.state} />
          {mark.words}
        </span>
        {((job ? job.state === 'run' : role === 'worker' && atWork) || machine !== undefined) && (
          <Place machine={machine} />
        )}
        <Where face={face} orchestra={orchestra} job={job} />
        <span className="cv-tile-tools">
          {goes && (
            <span role="status" className="sr-only">
              {leaving && `Sẽ xoá ${main} sau ${UNDO_MS / 1000} giây`}
            </span>
          )}
          {leaving && (
            <button
              type="button"
              className="cv-tile-undo"
              onClick={() => swap(leave.undo, '.cv-tile-remove')}
            >
              Hoàn tác
            </button>
          )}
          {goes && !leaving && !atWork && (
            <button
              type="button"
              className="cv-tile-remove"
              title="Xoá thợ khỏi canvas, tệp và nhánh vẫn còn"
              aria-label={`Xoá ${main}`}
              data-failed={mark.state === 'failed'}
              onClick={() => swap(leave.start, '.cv-tile-undo')}
            >
              <Icon name="trash" />
              {mark.state === 'failed' && 'Xoá'}
            </button>
          )}
          {face.branch !== undefined && (
            <button type="button" aria-expanded={face.branch.open} onClick={onToggle}>
              {face.branch.count} thợ
            </button>
          )}
          {hasScreen && !folded && (
            <span className="cv-tile-views" role="group" aria-label="Xem">
              <button type="button" aria-pressed={!inCmd} onClick={() => screen.show('text')}>
                Chữ
              </button>
              <button
                type="button"
                aria-pressed={inCmd}
                onClick={() => {
                  onLive();
                  screen.show('cmd');
                }}
              >
                Cmd
              </button>
            </span>
          )}
          {hasScreen && !directs && !folded && inCmd && (
            <button type="button" className="cv-tile-opens" onClick={screen.leave}>
              Đóng cmd
            </button>
          )}
          {!readOnly && again && (
            <button type="button" title="Chạy lại" onClick={() => void act('continue')}>
              <Icon name="play" />
            </button>
          )}
          {!readOnly && again && (
            <button
              type="button"
              className="cv-tile-remove"
              title="Xoá khỏi danh sách, tệp và nhánh vẫn còn"
              aria-label={`Xoá ${main}`}
              data-failed={job.state === 'failed'}
              onClick={() => void act('forget')}
            >
              <Icon name="trash" />
              {job.state === 'failed' && 'Xoá'}
            </button>
          )}
          {!readOnly && job?.state === 'failed' && job.machine !== undefined && (
            <button type="button" title="Về máy nhà" onClick={() => void act('home')}>
              <Icon name="house" />
            </button>
          )}
          {!readOnly && stops && (
            <button
              type="button"
              title={job ? 'Dừng' : 'Tắt cả đàn'}
              onClick={() => (job ? void act('stop') : onHalt())}
            >
              <Icon name="power" />
            </button>
          )}
          <button
            type="button"
            title="Chi tiết"
            aria-label={`Chi tiết ${main}`}
            onClick={() => onOpen(face)}
          >
            <Icon name="info" />
          </button>
          {!wide && (
            <button
              type="button"
              title={folded ? 'Hiện lại' : 'Thu gọn'}
              aria-expanded={!folded}
              onClick={onFold}
            >
              <Icon name={folded ? 'chevron-down' : 'chevron-up'} />
            </button>
          )}
          <button
            type="button"
            title={wide ? 'Thu lại' : 'Mở rộng'}
            aria-label={`${wide ? 'Thu lại' : 'Mở rộng'} ${main}`}
            onClick={onWide}
          >
            <Icon name={wide ? 'minimize' : 'maximize'} />
          </button>
        </span>
      </header>
      {leaving && <LeaveBar since={leave.since ?? 0} />}
      {!folded && (
        <>
          {job && (
            <div className="cv-tile-what">
              <span title={job.task ?? job.title}>
                <b>{job.title}</b>
              </span>
            </div>
          )}
          {!job && <What {...{ face, orchestra, role, given, timing, tasks, onFind }} />}
          <div className="cv-tile-body">
            {screen.seen ? (
              <TileCmd id={orchestra.id} name={face.name} />
            ) : (
              // Newest at the bottom, and it stays there as lines come. Not read out: many print.
              <div
                ref={text}
                className="cv-tile-text"
                role="log"
                aria-live="off"
                aria-label={`Chữ của ${face.name}`}
                title={
                  !hasScreen || screen.reads
                    ? undefined
                    : orchestra.state === 'running'
                      ? `${OPENS} khi xong lượt`
                      : OPENS
                }
                tabIndex={0}
                onClick={(event) => {
                  // What is pressed or marked in it keeps the caret.
                  if ((event.target as Element).closest(OWN_PRESS)) return;
                  if (job || window.getSelection()?.isCollapsed === false) return;
                  // The answer is given there, also by one who chose to read here.
                  if (asksThere) screen.show('cmd');
                  type();
                }}
              >
                <div>
                  {job ? (
                    <Log
                      id={orchestra.id}
                      job={job}
                      follow={follow}
                      waits={face.waits}
                      engine={orchestra.engine}
                      asks={!readOnly}
                    />
                  ) : (
                    <Talk orchestra={orchestra} asks={!readOnly} found={found} />
                  )}
                  {!job && orchestra.state === 'running' && <Line text="✻ Đang làm…" tone="busy" />}
                  {!job && orchestra.error && <Line text={orchestra.error} tone="error" />}
                  {asksThere && (
                    <Line text="Đang hỏi trong cmd: bấm vào đây để trả lời" tone="error" />
                  )}
                  {screen.opening && (
                    <Line
                      text={
                        orchestra.state === 'running' ? OPENS_LATER : 'Đang mở cmd của Claude Code…'
                      }
                      tone="busy"
                    />
                  )}
                </div>
              </div>
            )}
            {!screen.seen && <ToEnd text={text} latest={latest} />}
            {/* Over a tile nobody types in: it is dragged by its text and does not mark it. */}
            <div className="cv-tile-cover" />
          </div>
          {job && <Proof job={job} />}
          {said && (
            <p className="cv-tile-trouble" role="alert">
              {said}
            </p>
          )}
          {!readOnly && asked !== undefined && onAnswer && (
            <button
              type="button"
              className="cv-tile-answer"
              aria-pressed={answered === true}
              onClick={() => onAnswer(asked)}
            >
              <Icon name="help" />
              {answered ? 'Đang mở ở bên phải' : 'Chờ bạn chọn'}
              {!answered && <b>Trả lời</b>}
            </button>
          )}
          {!readOnly && (!screen.seen || orchestra.ask) && (
            <Foot orchestra={orchestra} job={job} name={face.name} />
          )}
          {!wide &&
            SIDES.map((side) => (
              <span
                key={side}
                className="cv-tile-grip"
                data-side={side}
                aria-hidden="true"
                onPointerDown={(event) => {
                  event.stopPropagation();
                  onGrab(event, key, side);
                }}
              />
            ))}
        </>
      )}
    </section>
  );
}, sameTile);
