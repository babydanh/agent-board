import './terminal.css';

import { useEffect, useRef, useState } from 'react';

import type { OrchestraTerminal } from '../../../../core/src/orchestra.js';
import type { ConductorProps } from '../features.js';
import { useClient } from '../hooks.js';
import { Icon } from '../Icon.js';
import { openScreen } from './screen.js';

/** A shell in the conductor's folder. It goes on while the tab is not shown, until it is closed. */
export default function TerminalTab({ orchestra }: ConductorProps) {
  const client = useClient();
  const box = useRef<HTMLDivElement>(null);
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
  return (
    // Escape and Ctrl K belong to the shell, not to the page around it.
    <div className="terminal" onKeyDown={(event) => event.stopPropagation()}>
      <div className="terminalBar">
        <span role="status">{over || terminal?.title || 'Đang mở…'}</span>
        {over ? (
          <button type="button" className="b" onClick={() => setRound(round + 1)}>
            Mở lại
          </button>
        ) : (
          <button
            type="button"
            className="x"
            aria-label="Đóng terminal"
            disabled={!terminal}
            onClick={() => void end()}
          >
            <Icon name="close" />
          </button>
        )}
      </div>
      <div className="terminalScreen" ref={box} />
    </div>
  );
}
