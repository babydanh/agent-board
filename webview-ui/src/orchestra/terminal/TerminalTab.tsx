import './terminal.css';

import { type KeyboardEvent, useEffect, useRef, useState } from 'react';

import type { OrchestraTerminal } from '../../../../core/src/orchestra.js';
import type { ConductorProps } from '../features.js';
import { useClient } from '../hooks.js';
import { Icon } from '../Icon.js';
import { LEAVE_KEY, openScreen } from './screen.js';

/** A shell in the conductor's folder. It goes on while the tab is not shown, until it is closed. */
export default function TerminalTab({ orchestra }: ConductorProps) {
  const client = useClient();
  const box = useRef<HTMLDivElement>(null);
  const bar = useRef<HTMLDivElement>(null);
  const [terminal, setTerminal] = useState<OrchestraTerminal>();
  const [over, setOver] = useState('');
  const [round, setRound] = useState(0);
  useEffect(() => {
    setTerminal(undefined);
    setOver('');
    return openScreen(box.current!, client, orchestra.id, {
      onFound: setTerminal,
      onOver: setOver,
    });
  }, [client, orchestra.id, round]);

  const end = async () => {
    const { terminalId } = terminal!;
    const result = await client.request('terminal.end', { terminalId });
    if (!result.ok) setOver(result.message);
  };
  // Escape and Ctrl K belong to the shell, not to the page around it.
  const keys = (event: KeyboardEvent) => {
    event.stopPropagation();
    if (event.key !== LEAVE_KEY) return;
    event.preventDefault();
    bar.current?.focus();
  };
  return (
    <div className="terminal" onKeyDown={keys}>
      <div className="terminalBar" ref={bar} tabIndex={-1}>
        <span role="status">{over || terminal?.title || 'Đang mở…'}</span>
        <small>{LEAVE_KEY} để rời</small>
        {over ? (
          <button type="button" className="b" onClick={() => setRound(round + 1)}>
            Mở lại
          </button>
        ) : (
          <button
            type="button"
            className="x"
            title="Đóng terminal"
            aria-label="Đóng terminal"
            disabled={!terminal}
            onClick={() => void end()}
          >
            <Icon name="stop" />
          </button>
        )}
      </div>
      <div className="terminalScreen" ref={box} />
    </div>
  );
}
