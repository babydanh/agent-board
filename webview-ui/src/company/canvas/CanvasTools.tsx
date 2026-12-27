/** The bar at the foot of the canvas: what can be done here, one picture for each. */

import { Fragment } from 'react';

import { Icon } from '../components/Icon.js';
import type { IconName } from '../iconNames.js';

export interface Tool {
  label: string;
  icon: IconName;
  run: () => void;
  pressed?: boolean;
  count?: number;
}

/** Groups of tools, with a line between two groups. */
export function CanvasTools({ groups }: { groups: readonly (readonly Tool[])[] }) {
  return (
    <div className="cv-tools" role="toolbar" aria-label="Công cụ">
      {groups.map((tools, at) => (
        <Fragment key={at}>
          {at > 0 && <hr />}
          {tools.map(({ label, icon, run, pressed, count = 0 }) => (
            <button
              key={label}
              type="button"
              title={label}
              aria-label={count > 0 ? `${label}, ${count}` : label}
              aria-pressed={pressed}
              onClick={run}
            >
              <Icon name={icon} />
              {count > 0 && <em>{count}</em>}
            </button>
          ))}
        </Fragment>
      ))}
    </div>
  );
}
