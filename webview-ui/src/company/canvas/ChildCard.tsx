/**
 * ChildCard: one child on the canvas: its face, what it prints, its branch, and what can be done
 * with it. It knows no protocol: a press goes to the shell, which answers with why it did not go.
 */

import { type CSSProperties, memo, useState } from 'react';

import type { OrchestraJob } from '../../../../core/src/orchestra.js';
import { SessionFace } from '../projects/SessionFace.js';
import type { Box } from './canvasLayout.js';
import { JOB_FACE } from './canvasModel.js';
import { sameValue } from './canvasSame.js';
import { plain } from './plain.js';

export type ChildAction = 'stop' | 'continue' | 'home';

/** The newest lines a card shows. */
const CARD_TAIL = 2;

const ACTION_WORDS: Readonly<Record<ChildAction, string>> = {
  stop: 'Dừng',
  continue: 'Chạy lại',
  home: 'Đưa về nhà',
};

function actionsOf(job: OrchestraJob): readonly ChildAction[] {
  if (job.state === 'done') return [];
  if (job.state !== 'failed' && job.state !== 'stopped') return ['stop'];
  return job.state === 'failed' && job.machine !== undefined ? ['continue', 'home'] : ['continue'];
}

interface Props {
  job: OrchestraJob;
  hue: number;
  selected: boolean;
  readOnly: boolean;
  box: Box;
  onOpen: () => void;
  /** Resolves with why it did not go, or with nothing. */
  onAct: (action: ChildAction) => Promise<string>;
}

function CardBody({ job }: { job: OrchestraJob }) {
  const failed = job.state === 'failed' && job.error !== undefined;
  const lines = failed
    ? [job.error!]
    : (job.ask ? [job.ask.text] : job.tail).slice(-CARD_TAIL).map(plain);
  return (
    <span className="cv-child-lines" data-error={failed}>
      {lines.map((line, at) => (
        <span key={at}>{line}</span>
      ))}
    </span>
  );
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
  const { job, hue, selected, readOnly, box, onOpen, onAct } = props;
  const [state, setState] = useState({ busy: false, error: '', at: job.state });
  // Why it did not go is old news once the child has moved on.
  const error = state.at === job.state ? state.error : '';
  const { mood, label } = JOB_FACE[job.state];
  const actions = readOnly ? [] : actionsOf(job);
  const act = async (action: ChildAction) => {
    const at = job.state;
    setState({ busy: true, error: '', at });
    setState({ busy: false, error: await onAct(action), at });
  };
  const style: CSSProperties = { left: box.x, top: box.y, width: box.width, height: box.height };
  const failure = job.state === 'failed' ? job.error : undefined;
  const said = failure ?? job.ask?.text ?? job.tail.at(-1);
  const spoken = [job.title, label, job.machine, job.branch, said].filter(Boolean).join(', ');
  return (
    <div className="cv-child" style={style} data-mood={mood} data-selected={selected}>
      <button
        type="button"
        className="cv-face cv-face--sub cv-child-open"
        aria-pressed={selected}
        aria-label={spoken}
        data-mood={mood}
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
          <span className="cv-meta">
            <span className="cv-state">{label}</span>
            {job.machine !== undefined && <span className="cv-model">{job.machine}</span>}
            {job.branch !== undefined && <span className="cv-model">{job.branch}</span>}
          </span>
          {error ? (
            <span className="cv-child-lines" data-error>
              {error}
            </span>
          ) : (
            <CardBody job={job} />
          )}
        </span>
      </button>
      {/* Outside the button, whose label hides what is inside it. */}
      <span role="alert" className="sr-only">
        {error}
      </span>
      {actions.length > 0 && (
        <span className="cv-child-actions">
          {actions.map((action) => (
            <button
              key={action}
              type="button"
              disabled={state.busy}
              aria-label={`${ACTION_WORDS[action]} ${job.title}`}
              onClick={() => void act(action)}
            >
              {ACTION_WORDS[action]}
            </button>
          ))}
        </span>
      )}
    </div>
  );
}, sameCard);
