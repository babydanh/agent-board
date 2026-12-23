import './past.css';

import type { OrchestraPastLine } from '../../../../core/src/orchestra.js';

const LOOK = { user: 'me', text: 'said', tool: 'tool', result: 'tool' } as const;

interface Props {
  lines: OrchestraPastLine[];
  /** There are older lines to ask for. */
  older: boolean;
  onOlder: () => void;
}

/** A conversation that is not in the page's own chat, as plain text. */
export function PastLines({ lines, older, onOlder }: Props) {
  return (
    <div className="past" role="log" aria-label="Trò chuyện cũ" tabIndex={0}>
      {older && (
        <button type="button" className="b" onClick={onOlder}>
          Cũ hơn
        </button>
      )}
      {lines.map((line, i) => (
        <div key={i} className={LOOK[line.kind]}>
          {line.text}
        </div>
      ))}
    </div>
  );
}
