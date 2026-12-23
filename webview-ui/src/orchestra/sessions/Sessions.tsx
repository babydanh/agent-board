import './sessions.css';

import { type KeyboardEvent, useRef, useState } from 'react';

import type { OrchestraSession } from '../../../../core/src/orchestra.js';
import { PastLines } from '../history/PastLines.js';
import { Icon } from '../Icon.js';
import { SessionList } from './SessionList.js';
import { TakeForm } from './TakeForm.js';
import { useSessions } from './useSessions.js';

function Window({ onClose }: { onClose: () => void }) {
  const { listed, reading, more, read, older, back } = useSessions();
  const [taking, setTaking] = useState<OrchestraSession>();
  const error = reading ? reading.error : listed.error;
  const inside = taking || reading;
  const leave = () => (taking ? setTaking(undefined) : back());
  // Escape goes back one step, then closes.
  const escape = (event: KeyboardEvent) => {
    if (event.key !== 'Escape' || event.nativeEvent.isComposing) return;
    event.stopPropagation();
    if (inside) leave();
    else onClose();
  };
  return (
    <div className="pop elsePop" role="dialog" aria-label="Phiên khác" onKeyDown={escape}>
      <header>
        {/* A new button at each step: it takes the focus the step's own button had. */}
        {inside && (
          <button
            key={taking ? 'take' : 'read'}
            type="button"
            className="x"
            aria-label="Lại"
            autoFocus
            onClick={leave}
          >
            <Icon name="back" />
          </button>
        )}
        <h2>{reading?.session.title ?? 'Phiên khác'}</h2>
        <button
          key={inside ? 'inside' : 'list'}
          type="button"
          className="x"
          aria-label="Đóng"
          autoFocus={!inside}
          onClick={onClose}
        >
          <Icon name="close" />
        </button>
      </header>
      {error && (
        <p className="err" role="alert">
          {error}
        </p>
      )}
      {taking && <TakeForm session={taking} onCancel={() => setTaking(undefined)} />}
      {!taking && reading && (
        <PastLines lines={reading.lines} older={!!reading.next} onOlder={older} />
      )}
      {!inside && !listed.sessions && <p role="status">Đang đọc…</p>}
      {!inside && listed.sessions && (
        <SessionList sessions={listed.sessions} onRead={read} onTake={setTaking} />
      )}
      {!inside && listed.next && (
        <button type="button" className="b" onClick={more}>
          Thêm
        </button>
      )}
    </div>
  );
}

/** One button in the view of all conductors. Nothing is read before it is pressed. */
export default function Sessions() {
  const [open, setOpen] = useState(false);
  const opener = useRef<HTMLButtonElement>(null);
  const close = () => {
    opener.current?.focus();
    setOpen(false);
  };
  return (
    <>
      <button ref={opener} type="button" className="b elseOpen" onClick={() => setOpen(true)}>
        Phiên khác
      </button>
      {open && <Window onClose={close} />}
    </>
  );
}
