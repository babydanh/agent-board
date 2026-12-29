/** FactoryBand: the parts of one project, side by side in the stages they stand in. */

import { type CSSProperties, useState } from 'react';

import { sessionFaceHue } from '../projects/projectTreeView.js';
import { type Band, type Card, type PartRef, type Stage, STAGES } from './factory.js';
import { Place } from './Place.js';
import { StateIcon } from './StateIcon.js';
import { headWords, wordsOf } from './tasks.js';

const NAMES: Readonly<Record<Stage, string>> = {
  wait: 'Chờ',
  work: 'Đang làm',
  join: 'Ghép và test',
  review: 'Soát',
  done: 'Xong',
};

/** Cards of a stage before the rest is asked for: what is over takes less room than what is not. */
const FIRST = 6;
const FIRST_DONE = 3;

export interface Opening {
  /** The key of the open part. */
  opened: string;
  onOpen: (ref: PartRef) => void;
}

function CardButton({ card, opened, onOpen }: { card: Card } & Opening) {
  const { key, ref, task, note, planned } = card;
  const { state, ran, quiet, twins, total, done, machine } = task;
  const isOpen = key === opened;
  return (
    <button
      type="button"
      className="cv-fx-card"
      data-state={state}
      data-card={key}
      aria-expanded={isOpen}
      onClick={() => onOpen(ref)}
    >
      <StateIcon state={state} label={wordsOf(state)} />
      <span>
        <b>{task.title}</b>
        <small>
          {(state === 'ask' || state === 'failed') && <i>{wordsOf(state)}</i>}
          {machine !== undefined && <Place machine={machine || undefined} />}{' '}
          {planned ? 'chờ bạn duyệt' : note}
          {ran && ` · ${ran}`}
          {quiet && ` · ${quiet}`}
          {twins && ` · trùng ${twins}`}
        </small>
      </span>
      {total > 0 && (
        <em aria-label={`Xong ${done} trên ${total} bước`}>
          {done}/{total}
        </em>
      )}
    </button>
  );
}

interface ColumnProps extends Opening {
  stage: Stage;
  cards: readonly Card[];
  /** What just came here is shown, however many there are. */
  arrived: ReadonlyMap<string, Stage>;
}

function Column({ stage, cards, arrived, ...opening }: ColumnProps) {
  const [all, setAll] = useState(false);
  const first = stage === 'done' ? FIRST_DONE : FIRST;
  const shown = cards.filter(({ key }, at) => all || at < first || arrived.has(key));
  const left = cards.length - shown.length;
  return (
    <section
      className="cv-fx-stage"
      data-stage={stage}
      data-empty={cards.length === 0}
      aria-label={NAMES[stage]}
    >
      <h3>
        {NAMES[stage]} <span>{cards.length}</span>
      </h3>
      {shown.map((card) => (
        <CardButton key={card.key} card={card} {...opening} />
      ))}
      {(left > 0 || (all && cards.length > first)) && (
        <button
          type="button"
          className="cv-fx-more"
          aria-expanded={all}
          onClick={() => setAll(!all)}
        >
          {all ? 'Thu gọn' : stage === 'done' ? `Xem ${left} việc đã xong` : `Thêm ${left}`}
        </button>
      )}
    </section>
  );
}

function Spare({ tasks }: { tasks: Band['spare'] }) {
  if (tasks.length === 0) return null;
  return (
    <details className="cv-fx-quiet">
      <summary>{tasks.length} việc đã bỏ hoặc làm lại</summary>
      <ul>
        {tasks.map(({ jobId, title, note }) => (
          <li key={jobId}>
            {title} <small>{note}</small>
          </li>
        ))}
      </ul>
    </details>
  );
}

type Props = Opening & { band: Band; arrived: ReadonlyMap<string, Stage> };

export function FactoryBand({ band, ...rest }: Props) {
  const { id, name, goal, stages, spare, asks, done, total } = band;
  // A question of the conductor itself is on no part.
  const moves = headWords({ ...band, asking: Math.max(band.asking, asks) });
  return (
    <section
      className="cv-fx-band"
      aria-label={name}
      style={{ '--face-hue': sessionFaceHue(id) } as CSSProperties}
    >
      <header>
        <h2>{name}</h2>
        {goal && <p>{goal}</p>}
        <span>
          {total > 0 && `Xong ${done}/${total}`}
          {total > 0 && moves && ' · '}
          {moves}
        </span>
      </header>
      {STAGES.some((stage) => stages[stage].length > 0) && (
        <div className="cv-fx-stages">
          {STAGES.map((stage) => (
            <Column key={stage} stage={stage} cards={stages[stage]} {...rest} />
          ))}
        </div>
      )}
      <Spare tasks={spare} />
    </section>
  );
}
