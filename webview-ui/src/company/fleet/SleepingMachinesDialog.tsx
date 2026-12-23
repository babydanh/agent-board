import { type KeyboardEvent as ReactKeyboardEvent, useEffect, useRef } from 'react';
import { createPortal } from 'react-dom';

import type { FleetMachineSnapshot } from '../../../../core/src/messages.js';
import { AgentFace } from '../components/AgentFace.js';
import { CompanyButton } from '../components/CompanyButton.js';
import { DialogFrame, RowWords } from '../components/ui.js';
import { fleetStore } from './fleetClient.js';
import { lastSeenLabel } from './sleepingMachines.js';

/**
 * The cloud machines that are asleep, each with its own wake button. Waking is the user's click only: the board
 * never starts a machine on its own (a started machine bills until it suspends again).
 */
export function SleepingMachinesDialog({
  machines,
  wakingMachine,
  busy,
  onClose,
}: {
  machines: readonly FleetMachineSnapshot[];
  /** The machine a wake request is in flight for, if any. */
  wakingMachine: string | null;
  busy: boolean;
  onClose: () => void;
}) {
  const closeRef = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    closeRef.current?.focus();
  }, []);

  function onKeyDown(event: ReactKeyboardEvent<HTMLDivElement>): void {
    if (event.key !== 'Escape' || event.nativeEvent.isComposing) return;
    event.preventDefault();
    event.stopPropagation();
    onClose();
  }

  return createPortal(
    <div className="company-ui">
      <DialogFrame
        title={
          <>
            Máy đang ngủ<span className="ui-count ml-2">{machines.length}</span>
          </>
        }
        titleId="sleeping-machines-title"
        scrimLabel="Đóng danh sách máy ngủ"
        closeRef={closeRef}
        width={420}
        onClose={onClose}
        onKeyDown={onKeyDown}
      >
        <ul className="ui-list">
          {machines.map((machine) => (
            <li key={machine.agentId} className="ui-row">
              <RowWords
                lead={<AgentFace id={machine.agentId} tone="parked" cloud />}
                name={<span className="font-mono">{machine.agentId}</span>}
                meta={`Lần cuối thấy: ${lastSeenLabel(machine.receivedAt)}`}
              />
              <CompanyButton
                type="button"
                size="sm"
                variant="accent"
                disabled={busy}
                title="Bật máy này (máy tính tiền khi chạy). Mất 1–2 phút."
                onClick={() => fleetStore.wakeMachine(machine.agentId)}
              >
                {wakingMachine === machine.agentId ? 'Đang bật…' : 'Đánh thức'}
              </CompanyButton>
            </li>
          ))}
        </ul>
      </DialogFrame>
    </div>,
    document.body,
  );
}
