/** Talk: the short messages between the children of one conductor. */

import type { Orchestra, OrchestraTalk } from '../../../../core/src/orchestra.js';
import { childName } from './childName.js';

interface Props {
  talk?: readonly OrchestraTalk[];
  /** Whose children talk: they are shown under their names, and said by their titles. */
  of: Pick<Orchestra, 'id' | 'jobs'>;
  /** Only what this child sent or gets. */
  title?: string;
}

export function Talk({ talk = [], of, title }: Props) {
  // One who is no child, the conductor itself, keeps the name it has.
  const named = (who: string) => {
    const job = of.jobs.find((one) => one.title === who);
    return job ? childName(of.id, job.id) : who;
  };
  const shown = talk.filter((one) => !title || one.from === title || one.to === title);
  if (shown.length === 0) return null;
  return (
    <details className="cv-talk" open>
      <summary>Tin giữa các con ({shown.length})</summary>
      <ul>
        {shown.map((one) => (
          <li key={`${one.at} ${one.from} ${one.to}`}>
            <b>
              {named(one.from)} → {named(one.to)}
            </b>
            {!one.delivered && <i> đang chờ</i>}
            <p>{one.text}</p>
          </li>
        ))}
      </ul>
    </details>
  );
}
