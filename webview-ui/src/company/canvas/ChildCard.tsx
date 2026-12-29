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
import { reasonOf, stateWords } from './jobWords.js';
import { bulleted, plain } from './plain.js';

export type ChildAction = 'stop' | 'forget' | 'continue' | 'home' | 'allow' | 'deny' | 'push';

/** The newest lines a card shows. */
const CARD_TAIL = 2;
/** The longest command one line of a card shows whole. */
const CARD_CHARS = 26;

/** The buttons that carry words, in the order they stand. */
const WORDS = {
  allow: 'Cho chạy',
  read: 'Xem lệnh',
  deny: 'Không',
  push: 'Cho đẩy',
  continue: 'Chạy lại',
  home: 'Về máy nhà',
} as const;

/** A yes is offered only for what is read whole: a cut or changed command hides what runs. */
function fitsCard(detail: string): boolean {
  return detail.length <= CARD_CHARS && !detail.includes('\n') && plain(detail) === detail;
}

function answersOf(job: OrchestraJob): readonly (keyof typeof WORDS)[] {
  if (job.consent !== undefined) return ['push'];
  if (job.ask?.kind === 'permission')
    return [fitsCard(job.ask.detail ?? '') ? 'allow' : 'read', 'deny'];
  if (job.state !== 'failed') return [];
  return job.machine === undefined ? ['continue'] : ['continue', 'home'];
}

/** The small round button: stop what goes on, or go on with what was stopped. */
function toggleOf(job: OrchestraJob): 'stop' | 'continue' | null {
  if (job.state === 'done' || job.state === 'failed') return null;
  return job.state === 'stopped' ? 'continue' : 'stop';
}

/** The two lines of its terminal; none for a card that says something else there. */
function linesOf(job: OrchestraJob): string[] {
  if (job.state === 'stopped') return [];
  if (job.consent !== undefined) return ['Đẩy nhánh mới lên GitHub?', job.consent];
  if (job.state === 'failed') return job.error === undefined ? [] : [reasonOf(job.error)];
  if (job.ask) return [job.ask.text, ...(job.ask.detail ? [job.ask.detail] : [])].map(plain);
  if (job.state !== 'run') return [];
  return job.tail.slice(-CARD_TAIL).map((line) => bulleted(plain(line)));
}

interface Props {
  job: OrchestraJob;
  /** The name it is shown under; its title is what it does. */
  name: string;
  hue: number;
  selected: boolean;
  readOnly: boolean;
  /** What it changed, with its worktree; absent with nothing changed. */
  changes?: string;
  /** For whom or what a waiting one waits. */
  waits?: string;
  /** What it runs on. */
  model: string | null;
  /** Said on hover of the model: how many messages the child has. */
  note?: string | null;
  box: Box;
  onOpen: () => void;
  /** Resolves with why it did not go, or with nothing. */
  onAct: (action: ChildAction) => Promise<string>;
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
  const { job, name, hue, selected, readOnly, waits, model, note, box, onOpen, onAct } = props;
  const { changes } = props;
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
  // Where "Chạy lại" already stands among the answers, the small button would say it twice.
  const stopOrGo = toggle !== null && !answers.includes('continue') && (
    <button
      type="button"
      className="cv-toggle"
      disabled={state.busy}
      aria-label={`${toggle === 'stop' ? 'Dừng' : 'Chạy lại'} ${name}`}
      title={toggle === 'stop' ? 'Dừng' : 'Chạy lại'}
      onClick={() => void act(toggle)}
    >
      <Icon name={toggle === 'stop' ? 'bars' : 'play'} />
    </button>
  );
  const lines = error ? [error] : linesOf(job);
  const meta = stateWords(job, waits);
  const spoken = [name, job.title, label, waits, job.machine, job.branch, changes, ...lines]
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
          <SessionFace mood={mood} hue={hue} />
        </span>
        <span className="cv-words">
          <span className="cv-name">{name}</span>
          <span className="cv-job" title={job.task}>
            {job.title}
          </span>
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
      {answers.length > 0 ? (
        <span className="cv-child-actions">
          {answers.map((action) => (
            <button
              key={action}
              type="button"
              disabled={state.busy}
              aria-label={`${WORDS[action]} ${name}`}
              onClick={() => (action === 'read' ? onOpen() : void act(action))}
            >
              {WORDS[action]}
            </button>
          ))}
          {stopOrGo}
        </span>
      ) : (
        // A card with answers has no room for its foot: they stand in its place.
        <span className="cv-foot">
          {model !== null && <em title={note ?? undefined}>{model}</em>}
          <span>
            {changes !== undefined ? (
              <>
                <Icon name="house" />
                <i title={[changes, job.branch].join(' · ')}>{changes}</i>
              </>
            ) : job.state === 'wait' && job.reason !== undefined ? (
              // The first ground fits the card; all of them are said on hover and in the panel.
              <i title={job.reason}>{job.reason.split(' · ')[0]}</i>
            ) : job.branch === undefined ? null : (
              <>
                <Icon name="house" />
                <i>{job.branch}</i>
              </>
            )}
          </span>
          {stopOrGo}
        </span>
      )}
      <span className="cv-ring" aria-hidden="true">
        {job.state === 'done' && <Icon name="check" />}
        {job.state === 'failed' && '!'}
        {job.state === 'ask' && '?'}
      </span>
    </div>
  );
}, sameCard);
