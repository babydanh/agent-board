import { memo } from 'react';

import type { Orchestra, OrchestraAsk, OrchestraJob } from '../../../core/src/orchestra.js';
import { Ask } from './Ask.js';
import { Avatar } from './Avatar.js';
import type { PanelTarget } from './hooks.js';
import { boardColumns, isBroken, jobLabel } from './view.js';

interface CardProps {
  orchestraId: string;
  name: string;
  /** Set when cards of several conductors are mixed. */
  look?: number;
  job?: OrchestraJob;
  ask?: OrchestraAsk;
  open: boolean;
  onOpen: (target: PanelTarget) => void;
}

const Card = memo(function Card({ orchestraId, name, look, job, ask, open, onOpen }: CardProps) {
  const line = job?.state === 'wait' || ask ? '' : job?.tail.at(-1);
  const broken = job && isBroken(job.state);
  return (
    <li
      className={`kt s-${job?.state ?? 'ask'}${open ? ' on' : ''}${look === undefined ? '' : ' faced'}`}
    >
      <button
        type="button"
        className="t"
        title={name}
        onClick={() => onOpen({ id: orchestraId, jobId: job?.id })}
      >
        {look !== undefined && <Avatar look={look} />}
        <span>{job ? job.title : `${name} hỏi`}</span>
      </button>
      {(line || broken) && (
        <p>
          {broken && (
            <b className={job.state}>
              <i className="st" aria-hidden="true" />
              {jobLabel(job.state)}
            </b>
          )}
          {line}
        </p>
      )}
      {ask && <Ask key={ask.id} orchestraId={orchestraId} ask={ask} />}
    </li>
  );
});

interface Props {
  orchestras: Orchestra[];
  all: boolean;
  selected?: PanelTarget;
  onOpen: (target: PanelTarget) => void;
}

export function Kanban({ orchestras, all, selected, onOpen }: Props) {
  const columns = boardColumns(orchestras);
  return (
    <div className="kb">
      {columns.map(({ key, title, cards }) => (
        <section
          key={key}
          className={`kc${cards.length ? '' : ' none'}${key === 'ask' && cards.length ? ' has-ask' : ''}`}
        >
          <h2>
            {title}
            <span>{cards.length || ''}</span>
          </h2>
          <ul>
            {cards.map(({ orchestra: o, job }) => (
              <Card
                key={`${o.id}/${job?.id ?? ''}`}
                orchestraId={o.id}
                name={o.name}
                look={all ? o.look : undefined}
                job={job}
                ask={job ? job.ask : o.ask}
                open={selected?.id === o.id && selected.jobId === job?.id}
                onOpen={onOpen}
              />
            ))}
          </ul>
        </section>
      ))}
      {columns.every((column) => column.cards.length === 0) && (
        <p className="empty">Chưa có việc nào.</p>
      )}
    </div>
  );
}
