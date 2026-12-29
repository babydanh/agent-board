import {
  type FormEvent,
  type KeyboardEvent,
  memo,
  type ReactNode,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react';

import type {
  Orchestra,
  OrchestraChatItem,
  OrchestraJob,
  OrchestraLogLine,
} from '../../../core/src/orchestra.js';
import { calledOf } from '../company/canvas/knows.js';
import { BOLD, plain } from '../company/canvas/plain.js';
import { Talk } from '../company/canvas/Talk.js';
import { unplaced } from '../company/canvas/tasks.js';
import { Ask } from './Ask.js';
import { Avatar } from './Avatar.js';
import { draftKey } from './client.js';
import { LOOKS } from './constants.js';
import { HabitCard } from './habit/HabitCard.js';
import { type PanelTarget, useClient, useCommand, useOrchestra } from './hooks.js';
import { Icon } from './Icon.js';
import { MessageForm } from './MessageForm.js';
import { CONDUCTOR_TABS, JOB_TABS } from './parts.js';
import { Part } from './slots.js';
import { JOB_WORD } from './view.js';
import { Watch } from './Watch.js';

const NEAR_END = 30;

/** Follows the newest line, unless the reader has scrolled up. */
function useFollow(...content: unknown[]) {
  const ref = useRef<HTMLDivElement>(null);
  const atEnd = useRef(true);
  useLayoutEffect(() => {
    if (atEnd.current) ref.current!.scrollTop = ref.current!.scrollHeight;
    // eslint-disable-next-line react-hooks/exhaustive-deps -- the content decides, by identity
  }, content);
  const onScroll = () => {
    const box = ref.current!;
    atEnd.current = box.scrollTop + box.clientHeight > box.scrollHeight - NEAR_END;
  };
  return { ref, onScroll };
}

/** `+14` and `−3` in colour, as the only markup of a log line. */
export function LineText({ text }: { text: string }) {
  return text.split(/((?<!\S)[+−-]\d+(?!\S))/).map((part, i) =>
    i % 2 ? (
      <span key={i} className={part.startsWith('+') ? 'add' : 'del'}>
        {part}
      </span>
    ) : (
      part
    ),
  );
}

const LogLine = memo(function LogLine({ line }: { line: OrchestraLogLine }) {
  return (
    <div className={line.kind === 'user' ? 'me' : undefined}>
      <LineText text={line.text} />
    </div>
  );
});

function JobLog({ orchestraId, job }: { orchestraId: string; job: OrchestraJob }) {
  const client = useClient();
  const lines = useOrchestra((s) => s.logs[draftKey(orchestraId, job.id)]?.lines);
  const follow = useFollow(lines, job);
  useEffect(() => {
    client.openLog(orchestraId, job.id);
    return () => client.closeLog(orchestraId, job.id);
  }, [client, orchestraId, job.id]);

  // Logs live in the server's memory; after a restart only the last lines are left.
  const kept = lines?.length ? null : job.tail;
  const nothing = job.state === 'wait' ? 'Đang chờ việc trước xong.' : 'Chưa có dòng nào.';
  return (
    <div className="log" role="log" aria-label="Nhật ký" tabIndex={0} {...follow}>
      {lines?.map((line) => (
        <LogLine key={line.seq} line={line} />
      ))}
      {kept?.map((text, i) => (
        <div key={i}>
          <LineText text={text} />
        </div>
      ))}
      {kept?.length === 0 && <div>{nothing}</div>}
      {job.ask && <Ask key={job.ask.id} orchestraId={orchestraId} ask={job.ask} />}
    </div>
  );
}

interface ChatRowProps {
  item: OrchestraChatItem;
  job?: OrchestraJob;
  orchestraId: string;
  onOpen: (target: PanelTarget) => void;
}

const ChatRow = memo(function ChatRow({ item, job, orchestraId, onOpen }: ChatRowProps) {
  if (item.kind !== 'job') {
    const look = { user: 'u', text: 'r', error: 'r err' }[item.kind];
    // Said by the agent in markdown; what the user typed stands as typed.
    const said =
      item.kind === 'text'
        ? item.text
            .split(BOLD)
            .map((part, at) => (at % 2 ? <strong key={at}>{part}</strong> : part))
        : item.text;
    return <div className={look}>{said}</div>;
  }
  if (!job) return null;
  const line =
    job.state === 'wait' ? 'chờ việc trước' : job.ask ? '' : plain(job.tail.at(-1) ?? '');
  return (
    <div className={job.state}>
      <button
        type="button"
        className="w"
        aria-label={`${job.title}, ${JOB_WORD[job.state]}`}
        onClick={() => onOpen({ id: orchestraId, jobId: job.id })}
      >
        <i className="st" title={JOB_WORD[job.state]} />
        <span>
          <b>{job.title}</b>
          {line && <small>{line}</small>}
        </span>
      </button>
      {job.ask && <Ask key={job.ask.id} orchestraId={orchestraId} ask={job.ask} />}
    </div>
  );
});

interface ChatProps {
  orchestra: Orchestra;
  onOpen: (target: PanelTarget) => void;
}

function Chat({ orchestra: o, onOpen }: ChatProps) {
  const readOnly = useOrchestra((s) => s.readOnly);
  const follow = useFollow(o);
  const jobs = new Map(o.jobs.map((job) => [job.id, job]));
  return (
    <div className="log talk" role="log" aria-label="Trò chuyện" tabIndex={0} {...follow}>
      {o.chat.length === 0 && (
        <div className="r">Chưa có gì. Giao việc đầu tiên cho {o.name} ở dưới.</div>
      )}
      {o.chat.map((item) => (
        <ChatRow
          key={item.id}
          item={item}
          job={item.kind === 'job' ? jobs.get(item.jobId) : undefined}
          orchestraId={o.id}
          onOpen={onOpen}
        />
      ))}
      {o.ask && <Ask key={o.ask.id} orchestraId={o.id} ask={o.ask} />}
      {o.habit && !readOnly && <HabitCard key={o.habit.name} id={o.id} habit={o.habit} />}
    </div>
  );
}

/** The tabs of the features, beside the conversation or the job's log. */
function PanelBody({ orchestra: o, job, onOpen, watch }: Omit<PanelProps, 'onClose' | 'actions'>) {
  const readOnly = useOrchestra((s) => s.readOnly);
  const watches = watch && !job && !readOnly;
  const first = watches ? -2 : -1;
  const [tab, setTab] = useState(first);
  const tabs = readOnly ? [] : job ? JOB_TABS : CONDUCTOR_TABS;
  const labels = [job ? 'Nhật ký' : 'Trò chuyện', ...tabs.map((t) => t.label)];
  if (watches) labels.unshift('Theo dõi');
  const Body = tabs[tab]?.Body;
  const main = job ? (
    <JobLog orchestraId={o.id} job={job} />
  ) : tab === -2 ? (
    <Watch orchestra={o} onOpen={onOpen} />
  ) : (
    <Chat orchestra={o} onOpen={onOpen} />
  );
  return (
    <>
      {tabs.length > 0 && (
        <div className="tabs view" role="group" aria-label="Mục">
          {labels.map((label, i) => (
            <button
              key={label}
              type="button"
              aria-pressed={tab === i + first}
              onClick={() => setTab(i + first)}
            >
              {label}
            </button>
          ))}
        </div>
      )}
      {Body ? (
        <Part key={tab}>
          <Body orchestra={o} job={job!} />
        </Part>
      ) : (
        <>
          {main}
          <Talk talk={o.talk} of={o} title={job?.title} />
          <MessageForm
            orchestra={o}
            jobId={job?.id}
            placeholder={job ? 'Nhắn riêng việc này' : `Nhắn ${o.name}`}
            send="Gửi"
          />
        </>
      )}
    </>
  );
}

/** The name of the conductor with its two rare actions. */
function ConductorTitle({ orchestra: o }: { orchestra: Orchestra }) {
  const readOnly = useOrchestra((s) => s.readOnly);
  const [mode, setMode] = useState<'show' | 'rename' | 'remove' | 'fresh' | 'hire'>('show');
  /** The button to give the keyboard back to when an action is called off. */
  const [from, setFrom] = useState<'rename' | 'remove' | 'fresh' | 'hire'>();
  const command = useCommand();
  const start = (action: 'rename' | 'remove' | 'fresh' | 'hire') => {
    setFrom(action);
    setMode(action);
  };
  // Escape leaves the action, not the whole panel.
  const cancel = (event: KeyboardEvent) => {
    if (event.key !== 'Escape' || event.nativeEvent.isComposing) return;
    event.stopPropagation();
    setMode('show');
  };
  const rename = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const name = String(new FormData(event.currentTarget).get('name') ?? '').trim();
    if (!name) return;
    if (name === o.name || (await command.run({ type: 'rename', id: o.id, name }))) setMode('show');
  };
  const error = command.error && (
    <p className="err" role="alert">
      {command.error}
    </p>
  );

  if (mode === 'rename') {
    return (
      <form className="edit" onKeyDown={cancel} onSubmit={(event) => void rename(event)}>
        <input
          className="fi"
          name="name"
          aria-label="Tên mới"
          defaultValue={o.name}
          maxLength={16}
          autoComplete="off"
          autoFocus
        />
        <button type="submit" className="b" disabled={command.busy}>
          Lưu
        </button>
        {error}
      </form>
    );
  }
  if (mode === 'hire') {
    const hire = async (event: FormEvent<HTMLFormElement>) => {
      event.preventDefault();
      const name = String(new FormData(event.currentTarget).get('name') ?? '').trim();
      if (name && (await command.run({ type: 'hire', id: o.id, name }))) setMode('show');
    };
    return (
      <form className="edit" onKeyDown={cancel} onSubmit={(event) => void hire(event)}>
        <input
          className="fi"
          name="name"
          aria-label="Tên thợ"
          placeholder="Ví dụ: Web"
          maxLength={16}
          autoComplete="off"
          autoFocus
        />
        <button type="submit" className="b" disabled={command.busy}>
          Thêm
        </button>
        {error}
      </form>
    );
  }
  if (mode === 'fresh') {
    const fresh = async () => {
      if (await command.run({ type: 'fresh', id: o.id })) setMode('show');
    };
    return (
      <div className="edit" role="group" aria-label={`Phiên mới cho ${o.name}`} onKeyDown={cancel}>
        <p>Bắt đầu cuộc trò chuyện mới? Cuộc cũ không còn trên màn hình; tệp và nhánh vẫn còn.</p>
        <button type="button" className="b p" disabled={command.busy} onClick={() => void fresh()}>
          Phiên mới
        </button>
        <button type="button" className="b" autoFocus onClick={() => setMode('show')}>
          Thôi
        </button>
        {error}
      </div>
    );
  }
  if (mode === 'remove') {
    return (
      <div className="edit" role="group" aria-label={`Xoá ${o.name}`} onKeyDown={cancel}>
        <p>Xoá {o.name}? Tệp dự án vẫn còn.</p>
        <button
          type="button"
          className="b d"
          disabled={command.busy}
          onClick={() => void command.run({ type: 'remove', id: o.id })}
        >
          Xoá
        </button>
        <button type="button" className="b p" autoFocus onClick={() => setMode('show')}>
          Thôi
        </button>
        {error}
      </div>
    );
  }
  const { main, aside } = calledOf(o);
  return (
    <>
      <Avatar look={o.look} />
      <h2 title={o.folder}>
        {main}
        {aside && <small>{aside}</small>}
      </h2>
      {!readOnly && (
        <>
          {o.state !== 'running' && o.state !== 'asking' && (
            <button
              type="button"
              className="x"
              title="Phiên mới"
              aria-label={`Phiên mới cho ${o.name}`}
              autoFocus={from === 'fresh'}
              onClick={() => start('fresh')}
            >
              <Icon name="plus" />
            </button>
          )}
          {/* A project has workers; the head has projects and a worker nobody. */}
          {o.parent !== undefined && o.role === undefined && (
            <button
              type="button"
              className="x"
              title="Thêm thợ"
              aria-label={`Thêm thợ cho ${o.name}`}
              autoFocus={from === 'hire'}
              onClick={() => start('hire')}
            >
              <Icon name="grid" />
            </button>
          )}
          <button
            type="button"
            className="x"
            aria-label={`Đổi tên ${o.name}`}
            autoFocus={from === 'rename'}
            onClick={() => start('rename')}
          >
            <Icon name="pen" />
          </button>
          <button
            type="button"
            className="x"
            aria-label={`Xoá ${o.name}`}
            autoFocus={from === 'remove'}
            onClick={() => start('remove')}
          >
            <Icon name="trash" />
          </button>
        </>
      )}
    </>
  );
}

interface PanelProps {
  orchestra: Orchestra;
  /** Without it, the conversation with the conductor. */
  job?: OrchestraJob;
  onOpen: (target: PanelTarget) => void;
  onClose: () => void;
  /** What goes on below the conductor comes first; the talk stands elsewhere on the page too. */
  watch?: boolean;
  /** More buttons beside the close button. */
  actions?: ReactNode;
}

export function Panel({ orchestra, job: picked, onOpen, onClose, watch, actions }: PanelProps) {
  const all = useOrchestra((s) => s.orchestras);
  // A part whose worker has no program yet waits, here as on the canvas.
  const o = useMemo(
    () => unplaced(all).find((one) => one.id === orchestra.id) ?? orchestra,
    [all, orchestra],
  );
  const job = picked && (o.jobs.find((one) => one.id === picked.id) ?? picked);
  const close = useRef<HTMLButtonElement>(null);
  const key = `${o.id}/${job?.id ?? ''}`;
  useEffect(() => close.current?.focus({ preventScroll: true }), [key]);
  return (
    <aside
      className={job ? 'sheet' : 'sheet chat'}
      data-look={o.look % LOOKS}
      aria-label={job ? 'Chi tiết việc' : `Trò chuyện với ${o.name}`}
    >
      <header>
        {job ? (
          <>
            <Avatar look={o.look} />
            <h2>{job.title}</h2>
          </>
        ) : (
          <ConductorTitle key={o.id} orchestra={o} />
        )}
        {actions}
        <button type="button" className="x" ref={close} aria-label="Đóng" onClick={onClose}>
          <Icon name="close" />
        </button>
      </header>
      <PanelBody key={key} orchestra={o} job={job} onOpen={onOpen} watch={watch} />
    </aside>
  );
}
