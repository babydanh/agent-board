import type { Orchestra } from '../../../core/src/orchestra.js';
import { useCommand, useOrchestra } from './hooks.js';
import { Icon } from './Icon.js';
import { Slot } from './slots.js';
import { folderName, info } from './view.js';

export type ViewKind = 'canvas' | 'kanban';

export function StopButton({ orchestra }: { orchestra: Orchestra }) {
  const stop = useCommand();
  return (
    <>
      <button
        type="button"
        className="quiet"
        aria-label={`Dừng ${orchestra.name}`}
        disabled={stop.busy}
        onClick={() => void stop.run({ type: 'stop', id: orchestra.id })}
      >
        <Icon name="stop" />
        <span>Dừng</span>
      </button>
      {stop.error && (
        <em className="err" role="alert">
          {stop.error}
        </em>
      )}
    </>
  );
}

interface Props {
  /** `null` is "all of them". */
  orchestra: Orchestra | null;
  count: number;
  view: ViewKind;
  onView: (view: ViewKind) => void;
}

export function TopBar({ orchestra, count, view, onView }: Props) {
  const readOnly = useOrchestra((s) => s.readOnly);
  const active = orchestra?.state === 'running' || orchestra?.state === 'asking';
  return (
    <header className="bar">
      <h1>{orchestra ? orchestra.name : count ? 'Tất cả' : 'Orchestra'}</h1>
      {count > 0 && (
        <span className="info" aria-live="polite" title={orchestra?.folder}>
          {orchestra ? (
            <>
              <span>{folderName(orchestra.folder)}</span>
              <span>{info(orchestra)}</span>
            </>
          ) : (
            `${count} nhạc trưởng`
          )}
        </span>
      )}
      {orchestra && active && !readOnly && <StopButton key={orchestra.id} orchestra={orchestra} />}
      {count > 0 && (
        <div className="view" role="group" aria-label="Kiểu xem">
          <button type="button" aria-pressed={view === 'canvas'} onClick={() => onView('canvas')}>
            Canvas
          </button>
          <button type="button" aria-pressed={view === 'kanban'} onClick={() => onView('kanban')}>
            Kanban
          </button>
        </div>
      )}
      {!readOnly && <Slot name="titleBar" props={{ orchestra }} />}
    </header>
  );
}
