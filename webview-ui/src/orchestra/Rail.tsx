import { memo, type Ref } from 'react';

import type { Orchestra } from '../../../core/src/orchestra.js';
import { Avatar } from './Avatar.js';
import { LOOKS } from './constants.js';
import { Icon } from './Icon.js';
import { askCount, folderName, info, runCount } from './view.js';

interface ItemProps {
  orchestra: Orchestra;
  pressed: boolean;
  onPick: (id: string) => void;
}

const RailItem = memo(function RailItem({ orchestra: o, pressed, onPick }: ItemProps) {
  const broken = o.state === 'error' || o.state === 'signed_out';
  const asks = askCount(o);
  const folder = folderName(o.folder);
  return (
    <button
      type="button"
      className="av"
      data-look={o.look % LOOKS}
      aria-pressed={pressed}
      aria-label={`${o.name}, ${folder}, ${info(o)}`}
      title={`${o.name} · ${folder}`}
      onClick={() => onPick(o.id)}
    >
      <Avatar look={o.look} />
      <span className={asks || broken ? 'n ask' : 'n'}>
        {broken ? '!' : asks ? '?' : runCount(o) || ''}
      </span>
    </button>
  );
});

interface Props {
  orchestras: Orchestra[];
  /** `null` is "all of them". */
  current: string | null;
  addRef: Ref<HTMLButtonElement>;
  onPick: (id: string) => void;
  onAll: () => void;
  /** Without it, nobody can be added. */
  onAdd?: () => void;
}

export function Rail({ orchestras, current, addRef, onPick, onAll, onAdd }: Props) {
  return (
    <nav className="rail" aria-label="Nhạc trưởng">
      {orchestras.length > 0 && (
        <button
          type="button"
          className="ic"
          aria-label="Xem tất cả"
          aria-pressed={current === null}
          onClick={onAll}
        >
          <Icon name="grid" />
        </button>
      )}
      {orchestras.map((o) => (
        <RailItem key={o.id} orchestra={o} pressed={o.id === current} onPick={onPick} />
      ))}
      {orchestras.length > 0 && onAdd && (
        <button
          type="button"
          className="ic"
          ref={addRef}
          aria-label="Thêm nhạc trưởng"
          onClick={onAdd}
        >
          <Icon name="plus" />
        </button>
      )}
    </nav>
  );
}
