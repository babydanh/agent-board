/** JobDrawer: everything that is known of one part. What is not known has no line here. */

import { type ReactNode, useEffect, useRef, useState } from 'react';

import type {
  OrchestraChanges,
  OrchestraJob,
  OrchestraProof,
} from '../../../../core/src/orchestra.js';
import { draftKey } from '../../orchestra/client.js';
import MessageBox from '../../orchestra/desktop/MessageBox.js';
import { useClient, useOrchestra, useTopic } from '../../orchestra/hooks.js';
import { Icon } from '../components/Icon.js';
import { type PartDetail, partKey } from './factory.js';
import { calledOf } from './knows.js';
import { Place } from './Place.js';
import { plain } from './plain.js';
import { StateIcon } from './StateIcon.js';
import { clock, wordsOf } from './tasks.js';

/** Text longer than this is folded until it is asked for. */
const LONG_CHARS = 420;
const LONG_LINES = 8;

interface Props {
  detail: PartDetail;
  now: number;
  readOnly: boolean;
  onAnswer?: (id: string) => void;
  onSession: () => void;
  onClose: () => void;
}

/** The hour, with the day when it was not today. */
function when(at: number, now: number): string {
  const day = new Date(at);
  if (day.toDateString() === new Date(now).toDateString()) return clock(at);
  return `${clock(at)} ${day.toLocaleDateString('vi-VN', { day: 'numeric', month: 'numeric' })}`;
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section>
      <h3>{title}</h3>
      {children}
    </section>
  );
}

function LongText({ text }: { text: string }) {
  const [all, setAll] = useState(false);
  const isLong = text.length > LONG_CHARS || text.split('\n').length > LONG_LINES;
  return (
    <>
      <p className="cv-fx-text" data-folded={isLong && !all}>
        {plain(text)}
      </p>
      {isLong && (
        <button
          type="button"
          className="cv-fx-more"
          aria-expanded={all}
          onClick={() => setAll(!all)}
        >
          {all ? 'Thu gọn' : 'Xem hết'}
        </button>
      )}
    </>
  );
}

function StateLine({
  detail: { task, job, planned, project },
  now,
}: Pick<Props, 'detail' | 'now'>) {
  const { startedAt, endedAt } = job;
  const words = [
    planned ? 'Chờ bạn duyệt kế hoạch' : wordsOf(task.state),
    startedAt !== undefined && `từ ${when(startedAt, now)}`,
    endedAt !== undefined && `đến ${when(endedAt, now)}`,
    task.ran,
    task.quiet,
  ];
  return (
    <p className="cv-fx-state" data-state={task.state}>
      <StateIcon state={task.state} />
      <b>{words.filter(Boolean).join(' · ')}</b>
      <span>{project}</span>
    </p>
  );
}

/** What it waits for: the parts it follows, else the reason the app gives. */
function Waits({ detail: { follows, task, planned } }: Pick<Props, 'detail'>) {
  const reason = task.state === 'wait' && !planned ? task.hold?.words : undefined;
  if (follows.length === 0 && !reason) return null;
  return (
    <Section title="Đang chờ gì">
      {follows.length === 0 ? (
        <p>{reason}</p>
      ) : (
        <ul>
          {follows.map((title, at) => (
            <li key={at}>{title}</li>
          ))}
        </ul>
      )}
    </Section>
  );
}

function Changed({ changes }: { changes: OrchestraChanges }) {
  if (changes.files.length === 0) return <p>Chưa đổi tệp nào.</p>;
  return (
    <>
      <ul className="cv-fx-files">
        {changes.files.map(({ path, added, removed }) => (
          <li key={path}>
            <code>{path}</code>
            {added !== undefined && <span data-sign="add">+{added}</span>}
            {removed !== undefined && <span data-sign="del">−{removed}</span>}
          </li>
        ))}
      </ul>
      {changes.truncated && <p>Còn nữa, không liệt kê hết.</p>}
    </>
  );
}

function Totals({ job: { changes }, now }: { job: OrchestraJob; now: number }) {
  if (!changes) return null;
  return (
    <p className="cv-fx-totals">
      Đã đổi {changes.files} tệp <span data-sign="add">+{changes.added}</span>{' '}
      <span data-sign="del">−{changes.removed}</span>
      {changes.stale && ` (số cũ, đếm lúc ${when(changes.at, now)})`}
    </p>
  );
}

/** The files it named before it began, and those it changed, read only while the part is open. */
function Files({ detail, now, readOnly }: Pick<Props, 'detail' | 'now' | 'readOnly'>) {
  const { ref, job, files, given } = detail;
  const wanted = given && !readOnly && job.startedAt !== undefined;
  const { data } = useTopic('changes', ref, wanted);
  // Without a branch or a commit to compare with, nobody knows which changes are its own.
  const known = data && (data.branch !== undefined || data.base !== undefined) ? data : undefined;
  if (files.length === 0 && !known && !job.changes) return null;
  return (
    <Section title="Tệp">
      {files.length > 0 && (
        <>
          <p>Dự kiến sửa:</p>
          <ul className="cv-fx-files">
            {files.map((path) => (
              <li key={path}>
                <code>{path}</code>
              </li>
            ))}
          </ul>
        </>
      )}
      {known ? <Changed changes={known} /> : <Totals job={job} now={now} />}
    </Section>
  );
}

/** Who has it, what they know and whether they are free. */
function Who({ detail: { who = '', worker, stands } }: Pick<Props, 'detail'>) {
  const { main, aside } = worker ? calledOf(worker) : { main: who };
  return (
    <>
      <b>{main}</b>
      {aside && <span className="cv-knows">{aside}</span>}
      {stands && <small>{stands}</small>}
    </>
  );
}

function Where({ detail }: Pick<Props, 'detail'>) {
  const { job, folder, machine, who, model } = detail;
  const rows: [string, ReactNode][] = [
    ['Thợ', who && <Who detail={detail} />],
    [
      'Máy',
      machine !== undefined && (
        <>
          <Place machine={machine || undefined} /> {machine === '' && 'Máy này'}
          {job.reason && <small>{job.reason}</small>}
        </>
      ),
    ],
    ['Model', model],
    ['Nhánh', job.branch && <code>{job.branch}</code>],
    ['Thư mục', folder && <code>{folder}</code>],
  ];
  const known = rows.filter(([, value]) => value);
  if (known.length === 0) return null;
  return (
    <dl>
      {known.map(([name, value]) => (
        <div key={name}>
          <dt>{name}</dt>
          <dd>{value}</dd>
        </div>
      ))}
    </dl>
  );
}

function Proof({ proof, now }: { proof: OrchestraProof; now: number }) {
  const { ok, exit, at, command, text, file } = proof;
  return (
    <li>
      <p>
        <b data-sign={ok ? 'add' : 'del'}>{ok ? 'Đạt' : 'Hỏng'}</b>
        {exit !== undefined && ` · mã thoát ${exit}`} · {when(at, now)}
      </p>
      {command && <code>{command}</code>}
      {text && <pre tabIndex={0}>{text}</pre>}
      {file && <code>{file}</code>}
    </li>
  );
}

function Checks({ detail: { checks, proofs }, now }: Pick<Props, 'detail' | 'now'>) {
  return (
    <>
      {checks.length > 0 && (
        <Section title="Lệnh kiểm">
          {checks.map((command) => (
            <pre key={command} tabIndex={0}>
              {command}
            </pre>
          ))}
        </Section>
      )}
      {proofs.length > 0 && (
        <Section title="Bằng chứng">
          <ol>
            {proofs.map((proof, at) => (
              <Proof key={proofs.length - at} proof={proof} now={now} />
            ))}
          </ol>
        </Section>
      )}
    </>
  );
}

function Asked({ detail: { question, job }, onAnswer }: Pick<Props, 'detail' | 'onAnswer'>) {
  const text = question?.entry.text ?? job.ask?.text;
  if (!text) return null;
  const detail = question ? question.entry.detail : job.ask?.detail;
  return (
    <Section title="Câu hỏi">
      <p className="cv-fx-text">{plain(text)}</p>
      {detail && <LongText text={detail} />}
      {question && onAnswer && (
        <button type="button" className="cv-fx-answer" onClick={() => onAnswer(question.entry.id)}>
          Trả lời
        </button>
      )}
    </Section>
  );
}

/** To its worker, else to the conductor about this part. What is typed is kept while it is closed. */
function SayBox({ detail: { ref, worker, project } }: Pick<Props, 'detail'>) {
  const client = useClient();
  const id = worker?.id ?? ref.id;
  const jobId = worker ? undefined : ref.jobId;
  const draft = useOrchestra((state) => state.drafts[draftKey(id, jobId)]);
  const label = worker ? `Nhắn ${worker.name}` : `Nhắn ${project} về việc này`;
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        client.sendDraft(id, jobId);
      }}
    >
      {draft?.error && <p role="alert">{draft.error}</p>}
      <input
        value={draft?.text ?? ''}
        placeholder={label}
        aria-label={label}
        autoComplete="off"
        // Typing on would open the way for a second send.
        readOnly={draft?.busy}
        onChange={(event) => client.setDraft(id, jobId, event.target.value)}
      />
      <button type="submit" className="cv-fx-send" disabled={!draft?.text.trim() || draft.busy}>
        {draft?.busy ? 'Đang gửi…' : 'Gửi'}
      </button>
      <MessageBox orchestra={{ id }} jobId={jobId} />
    </form>
  );
}

function Body(props: Omit<Props, 'onClose' | 'onSession'>) {
  const { detail, onAnswer } = props;
  const { brief, doneWhen, task, reason, lastWords } = detail;
  return (
    <div className="cv-fx-body">
      <StateLine {...props} />
      <Asked detail={detail} onAnswer={onAnswer} />
      {reason && (
        <Section title="Vì sao hỏng">
          <LongText text={reason} />
        </Section>
      )}
      <Waits detail={detail} />
      {brief && (
        <Section title="Đề bài">
          <LongText text={brief} />
        </Section>
      )}
      {doneWhen && (
        <Section title="Xong khi">
          <LongText text={doneWhen} />
        </Section>
      )}
      {task.steps.length > 0 && (
        <Section title="Các bước">
          <ul className="cv-fx-steps">
            {task.steps.map(({ text, state }, at) => (
              <li key={at} data-state={state}>
                <StateIcon state={state} label={wordsOf(state)} />
                <span>{text}</span>
              </li>
            ))}
          </ul>
        </Section>
      )}
      <Files {...props} />
      <Where detail={detail} />
      <Checks {...props} />
      {lastWords && (
        <Section title="Lời cuối">
          <LongText text={lastWords} />
        </Section>
      )}
    </div>
  );
}

export function JobDrawer({ onClose, onSession, ...body }: Props) {
  const { detail, readOnly } = body;
  const close = useRef<HTMLButtonElement>(null);
  const key = partKey(detail.ref);
  useEffect(() => close.current?.focus({ preventScroll: true }), [key]);
  return (
    <aside className="cv-fx-drawer" aria-label={`Chi tiết việc ${detail.task.title}`}>
      <header>
        <h2>{detail.task.title}</h2>
        <button type="button" ref={close} aria-label="Đóng chi tiết việc" onClick={onClose}>
          <Icon name="close" />
        </button>
      </header>
      <Body key={key} {...body} />
      {detail.given && (
        <footer>
          {!readOnly && <SayBox detail={detail} />}
          <button type="button" className="cv-fx-session" onClick={onSession}>
            Mở phiên
          </button>
        </footer>
      )}
    </aside>
  );
}
