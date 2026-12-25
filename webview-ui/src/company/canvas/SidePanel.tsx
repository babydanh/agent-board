/**
 * SidePanel: the projects, then the machines: where new work runs, and each machine with its
 * switch, its load and what waits for it. A strip at the top of a narrow window.
 */

import type { CSSProperties } from 'react';

import type { Orchestra } from '../../../../core/src/orchestra.js';
import { Icon } from '../components/Icon.js';
import { sessionFaceHue } from '../projects/projectTreeView.js';
import { HOME_NAME, loadOf, type MachineRow, machineRows } from './machines.js';
import { type Route, useRoute } from './route.js';
import { Switch } from './Switch.js';

export interface PanelProject {
  id: string;
  name: string;
  /** Somebody works there or waits for the user. */
  active: boolean;
}

interface Props {
  projects: readonly PanelProject[];
  chosen: string | null;
  onProject: (id: string) => void;
  orchestras: readonly Orchestra[];
}

const MODES = [
  ['', 'Tự chia'],
  ['home', 'Máy nhà'],
  ['cloud', 'Cloud'],
] as const;
const LIMITS = [1, 2, 3];

function Machine({ row, route }: { row: MachineRow; route: Route }) {
  const { slot, running, waiting } = row;
  const name = slot.machine || HOME_NAME;
  const others = route.slots.filter(
    (other) => other.machine !== slot.machine && other.machine !== '' && other.on,
  );
  return (
    <li className="cv-machine" data-on={slot.on}>
      <Icon name={slot.machine ? 'cloud' : 'monitor'} />
      <b>{name}</b>
      <em>{loadOf(slot.on, running, slot.limit)}</em>
      <select
        className="cv-limit"
        aria-label={`Số con cùng lúc trên ${name}`}
        value={slot.limit}
        onChange={(event) => route.flip({ ...slot, limit: Number(event.target.value) })}
      >
        {LIMITS.map((limit) => (
          <option key={limit} value={limit}>
            tối đa {limit}
          </option>
        ))}
      </select>
      <Switch
        on={slot.on}
        label={`${slot.on ? 'Tắt' : 'Bật'} ${name}`}
        onFlip={(on) => route.flip({ ...slot, on })}
      />
      {waiting.map((one) => (
        <label key={one.jobId} className="cv-machine-wait">
          {one.title}
          <select
            value={slot.machine}
            onChange={(event) => route.move(one.id, one.jobId, event.target.value)}
          >
            <option value={slot.machine}>đang đợi ở đây</option>
            {others.map((other) => (
              <option key={other.machine} value={other.machine}>
                chuyển sang {other.machine}
              </option>
            ))}
          </select>
        </label>
      ))}
    </li>
  );
}

function Machines({ route, orchestras }: { route: Route; orchestras: readonly Orchestra[] }) {
  return (
    <section className="cv-machines" aria-label="Máy">
      <h2>Máy</h2>
      <div className="cv-seg" role="group" aria-label="Chia việc">
        {MODES.map(([mode, words]) => (
          <button
            key={mode}
            type="button"
            aria-pressed={route.mode === mode}
            onClick={() => route.setMode(mode)}
          >
            {words}
          </button>
        ))}
      </div>
      <ul>
        {machineRows(route.slots, orchestras).map((row) => (
          <Machine key={row.slot.machine} row={row} route={route} />
        ))}
      </ul>
      {route.trouble && (
        <p className="cv-error" role="alert">
          {route.trouble}
        </p>
      )}
    </section>
  );
}

export function SidePanel({ projects, chosen, onProject, orchestras }: Props) {
  const route = useRoute();
  return (
    <aside className="cv-side">
      <section aria-label="Dự án">
        <h2>Dự án</h2>
        <ul className="cv-folders">
          {projects.map((project) => (
            <li key={project.id}>
              <button
                type="button"
                aria-pressed={chosen === project.id}
                data-active={project.active}
                title={project.name}
                style={{ '--face-hue': sessionFaceHue(project.id) } as CSSProperties}
                onClick={() => onProject(project.id)}
              >
                <Icon name="folder" />
                <span>{project.name}</span>
              </button>
            </li>
          ))}
        </ul>
      </section>
      {route !== null && <Machines route={route} orchestras={orchestras} />}
    </aside>
  );
}
