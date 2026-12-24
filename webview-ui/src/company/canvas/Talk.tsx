/** Talk: the short messages between the children of one conductor. */

import type { OrchestraTalk } from '../../../../core/src/orchestra.js';

interface Props {
  talk?: readonly OrchestraTalk[];
  /** Only what this child sent or gets. */
  title?: string;
}

export function Talk({ talk = [], title }: Props) {
  const shown = talk.filter((one) => !title || one.from === title || one.to === title);
  if (shown.length === 0) return null;
  return (
    <details className="cv-talk" open>
      <summary>Tin giữa các con ({shown.length})</summary>
      <ul>
        {shown.map((one) => (
          <li key={`${one.at} ${one.from} ${one.to}`}>
            <b>
              {one.from} → {one.to}
            </b>
            {!one.delivered && <i> đang chờ</i>}
            <p>{one.text}</p>
          </li>
        ))}
      </ul>
    </details>
  );
}
