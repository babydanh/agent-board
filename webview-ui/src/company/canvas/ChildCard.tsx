/**
 * ChildCard: one child on the canvas: its face, what it does, what it prints, its model and branch,
 * and what can be done with it. It knows no protocol: a press goes to the shell, which answers with
 * why it did not go.
 */

import { type CSSProperties, memo, useState } from 'react';

import type { OrchestraJob } from '../../../../core/src/orchestra.js';
import { Icon } from '../components/Icon.js';
import { SessionFace } from '../projects/SessionFace.js';
import type { Box } from './canvasLayout.js';
import { JOB_FACE } from './canvasModel.js';
import { sameValue } from './canvasSame.js';
import { plain } from './plain.js';

export type ChildAction = 'stop' | 'continue' | 'home' | 'allow' | 'deny' | 'push';

/** The newest lines a card shows. */
const CARD_TAIL = 2;
const STOPPED = 'Đã dừng, giữ việc';

/** The buttons that carry words, in the order they stand. */
const WORDS = {
  allow: 'Cho chạy',
  deny: 'Không',
  push: 'Cho đẩy',
  continue: 'Chạy lại',
  home: 'Về máy nhà',
} as const;

function answersOf(job: OrchestraJob): readonly (keyof typeof WORDS)[] {
  if (job.consent !== undefined) return ['push'];
  if (job.ask?.kind === 'permission') return ['allow', 'deny'];
  if (job.state !== 'failed') return [];
  return job.machine === undefined ? ['continue'] : ['continue', 'home'];
}

/** The small round button: stop what goes on, or go on with what was stopped. */
function toggleOf(job: OrchestraJob): 'stop' | 'continue' | null {
  if (job.state === 'done' || job.state === 'failed') return null;
  return job.state === 'stopped' ? 'continue' : 'stop';
}

/** A failure's words without the name of the error class before them. */
const reasonOf = (error: string) => error.replace(/^\w*Error:\s*/, '');

/** The two lines of its terminal; none for a card that says something else there. */
function linesOf(job: OrchestraJob): string[] {
  if (job.state === 'stopped') return [];
  if (job.consent !== undefined) return ['Đẩy nhánh mới lên GitHub?', job.consent];
  if (job.state === 'failed') return job.error === undefined ? [] : [reasonOf(job.error)];
  if (job.ask) return [job.ask.text, ...(job.ask.detail ? [job.ask.detail] : [])].map(plain);
  if (job.state !== 'run') return [];
  return job.tail.slice(-CARD_TAIL).map(plain);
}

interface Props {
  job: OrchestraJob;
  hue: number;
  selected: boolean;
  readOnly: boolean;
  /** For whom or what a waiting one waits. */
  waits?: string;
  /** What it runs on. */
  model: string | null;
  box: Box;
  onOpen: () => void;
  /** Resolves with why it did not go, or with nothing. */
  onAct: (action: ChildAction) => Promise<string>;
}

/** What a card without a terminal says in its place. */
function metaOf(job: OrchestraJob, label: string, waits: string | undefined): string {
  if (job.state === 'stopped') return STOPPED;
  if (job.state === 'wait') return waits ?? label;
  const last = job.state === 'done' ? job.tail.at(-1) : undefined;
  return last === undefined ? label : plain(last);
}

/**
 * The two functions are new at every render of the canvas, yet always do the same for one card (its
 * key is the child), so they do not count as a change.
 */
function sameCard(a: Props, b: Props): boolean {
  const still = { onOpen: null, onAct: null };
  return sameValue({ ...a, ...still }, { ...b, ...still });
}

export const ChildCard = memo(function ChildCard(props: Props) {
  const { job, hue, selected, readOnly, waits, model, box, onOpen, onAct } = props;
  const [state, setState] = useState({ busy: false, error: '', at: job.state });
  // Why it did not go is old news once the child has moved on.
  const error = state.at === job.state ? state.error : '';
  const { mood, label } = JOB_FACE[job.state];
  const answers = readOnly ? [] : answersOf(job);
  const toggle = readOnly ? null : toggleOf(job);
  const act = async (action: ChildAction) => {
    const at = job.state;
    setState({ busy: true, error: '', at });
    setState({ busy: false, error: await onAct(action), at });
  };
  const style: CSSProperties = { left: box.x, top: box.y, width: box.width, height: box.height };
  const lines = error ? [error] : linesOf(job);
  const meta = metaOf(job, label, waits);
  const spoken = [job.title, label, waits, job.machine, job.branch, ...lines]
    .filter(Boolean)
    .join(', ');
  return (
    <div
      className="cv-child"
      style={style}
      data-state={job.state}
      data-mood={mood}
      data-selected={selected}
    >
      <button
        type="button"
        className="cv-child-open"
        aria-pressed={selected}
        aria-label={spoken}
        onClick={onOpen}
        onContextMenu={(event) => {
          event.preventDefault();
          onOpen();
        }}
      >
        <span className="cv-figure">
          <SessionFace mood={mood} hue={hue} {...(job.machine ? { variant: 'cloud' } : {})} />
        </span>
        <span className="cv-words">
          <span className="cv-name">{job.title}</span>
          <span className="cv-job">{job.task ?? label}</span>
        </span>
        {lines.length > 0 ? (
          <code className="cv-tty" data-error={error !== '' || job.state === 'failed'}>
            {lines.map((line, at) => (
              <span key={at}>{line}</span>
            ))}
          </code>
        ) : (
          <span className="cv-meta">{meta}</span>
        )}
      </button>
      {/* Outside the button, whose label hides what is inside it. */}
      <span role="alert" className="sr-only">
        {error}
      </span>
      {answers.length > 0 && (
        <span className="cv-child-actions">
          {answers.map((action) => (
            <button
              key={action}
              type="button"
              disabled={state.busy}
              aria-label={`${WORDS[action]} ${job.title}`}
              onClick={() => void act(action)}
            >
              {WORDS[action]}
            </button>
          ))}
        </span>
      )}
      <span className="cv-foot">
        {model !== null && <em>{model}</em>}
        <span>
          {job.state === 'wait' && job.reason !== undefined ? (
            job.reason
          ) : job.branch === undefined ? null : (
            <>
              <Icon name="git-branch" />
              {job.branch}
            </>
          )}
        </span>
        {toggle !== null && (
          <button
            type="button"
            className="cv-toggle"
            disabled={state.busy}
            aria-label={`${toggle === 'stop' ? 'Dừng' : 'Chạy lại'} ${job.title}`}
            title={toggle === 'stop' ? 'Dừng' : 'Chạy lại'}
            onClick={() => void act(toggle)}
          >
            <Icon name={toggle === 'stop' ? 'pause' : 'play'} />
          </button>
        )}
      </span>
      <span className="cv-ring" aria-hidden="true">
        {job.state === 'done' && <Icon name="check" />}
        {job.state === 'failed' && '!'}
        {job.state === 'ask' && '?'}
      </span>
    </div>
  );
}, sameCard);
