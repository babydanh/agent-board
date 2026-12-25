/** The name of a machine above its children, how full it is, and its switch. */

import type { Orchestra } from '../../../../core/src/orchestra.js';
import { Icon } from '../components/Icon.js';
import { HOME_NAME, loadOf, machineRows } from './machines.js';
import { useRoute } from './route.js';
import { Switch } from './Switch.js';

export function BandHead({ name, orchestras }: { name: string; orchestras: readonly Orchestra[] }) {
  const route = useRoute();
  const machine = name === HOME_NAME ? '' : name;
  const slot = route?.slots.find((one) => one.machine === machine);
  const row = slot && machineRows([slot], orchestras)[0];
  return (
    <span className="cv-band-head">
      <Icon name={machine ? 'cloud' : 'monitor'} />
      <b>{name}</b>
      {row && (
        <>
          <em>{loadOf(row.slot.on, row.running, row.slot.limit)}</em>
          <Switch
            on={row.slot.on}
            label={`${row.slot.on ? 'Tắt' : 'Bật'} ${name}`}
            onFlip={(on) => route!.flip({ ...row.slot, on })}
          />
        </>
      )}
    </span>
  );
}
