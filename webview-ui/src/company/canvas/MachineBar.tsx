/**
 * MachineBar: every machine with its switch and how many children it takes at once. While it
 * shows, the server follows the parts that run elsewhere.
 */

import { useRef,useState } from 'react';

import type { Orchestra, OrchestraMachineSlot } from '../../../../core/src/orchestra.js';
import type { OrchestraClient } from '../../orchestra/client.js';
import { ClientContext, useTopic } from '../../orchestra/hooks.js';
import { HOME_NAME, type MachineRow, machineRows } from './machines.js';

interface Props {
  client: OrchestraClient;
  orchestras: readonly Orchestra[];
}

function Row({
  row,
  others,
  onSwitch,
  onMove,
}: {
  row: MachineRow;
  others: readonly OrchestraMachineSlot[];
  onSwitch: (slot: OrchestraMachineSlot) => void;
  onMove: (id: string, jobId: string, machine: string) => void;
}) {
  const { slot, running, waiting } = row;
  const name = slot.machine || HOME_NAME;
  return (
    <li data-on={slot.on}>
      <label>
        <input
          type="checkbox"
          role="switch"
          checked={slot.on}
          onChange={(event) => onSwitch({ ...slot, on: event.target.checked })}
        />
        {name}
      </label>
      <span>{slot.on ? `${running}/${slot.limit}` : 'tắt'}</span>
      <select
        aria-label={`Số con cùng lúc trên ${name}`}
        value={slot.limit}
        onChange={(event) => onSwitch({ ...slot, limit: Number(event.target.value) })}
      >
        {[1, 2, 3].map((limit) => (
          <option key={limit} value={limit}>
            {limit}
          </option>
        ))}
      </select>
      {waiting.map((one) => (
        <label key={one.jobId} className="cv-machines-wait">
          {one.title}
          <select value={slot.machine} onChange={(e) => onMove(one.id, one.jobId, e.target.value)}>
            <option value={slot.machine}>đang đợi ở đây</option>
            {others
              .filter((other) => other.machine !== slot.machine && other.machine !== '' && other.on)
              .map((other) => (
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

function Rows({ client, orchestras }: Props) {
  const { data, trouble: error, set } = useTopic('route', {});
  const [open, setOpen] = useState(false);
  const [failed, setFailed] = useState('');
  const slots = data?.machines ?? [];
  const latest = useRef(slots);
  latest.current = slots;
  // Alone, this computer has nothing to choose between.
  if (slots.length < 2) return null;
  const say = (result: { ok: boolean; message?: string }) =>
    setFailed(result.ok ? '' : (result.message ?? ''));
  // Shown at once: the server pushes only every so often, and the next press builds on this one.
  const flip = (slot: OrchestraMachineSlot) => {
    const withSlot = (list: OrchestraMachineSlot[], put: OrchestraMachineSlot) =>
      list.map((one) => (one.machine === put.machine ? put : one));
    const old = slots.find((one) => one.machine === slot.machine) ?? slot;
    latest.current = withSlot(slots, slot);
    set({ machines: latest.current });
    void client.request('route.switch', slot).then((result) => {
      // Only the refused one goes back: a later press on another stays.
      if (!result.ok) set({ machines: withSlot(latest.current, old) });
      say(result);
    });
  };
  return (
    <div className="cv-machines">
      <button type="button" aria-expanded={open} onClick={() => setOpen(!open)}>
        Máy
      </button>
      {open && (
        <ul>
          {machineRows(slots, orchestras).map((row) => (
            <Row
              key={row.slot.machine}
              row={row}
              others={slots}
              onSwitch={flip}
              onMove={(id, jobId, machine) =>
                void client.request('route.move', { id, jobId, machine }).then(say)
              }
            />
          ))}
        </ul>
      )}
      {(failed || error) && (
        <p className="cv-error" role="alert">
          {failed || error}
        </p>
      )}
    </div>
  );
}

export function MachineBar(props: Props) {
  return (
    <ClientContext value={props.client}>
      <Rows {...props} />
    </ClientContext>
  );
}
