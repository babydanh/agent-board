import { type KeyboardEvent, useRef } from 'react';

export type MicState = 'idle' | 'consent' | 'recording' | 'writing';

interface Props {
  state: MicState;
  note: string;
  onPress: () => void;
  onAgree: () => void;
  onCancel: () => void;
}

function MicIcon() {
  return (
    <svg className="icon" viewBox="0 0 24 24" aria-hidden="true">
      <rect x="9" y="3" width="6" height="11" rx="3" />
      <path d="M5 11a7 7 0 0 0 14 0M12 18v3" />
    </svg>
  );
}

/** The microphone and what it has to say. */
export function MicView({ state, note, onPress, onAgree, onCancel }: Props) {
  const mic = useRef<HTMLButtonElement>(null);
  const asking = state === 'consent' || (state === 'idle' && !!note);
  // Escape closes the box, not the panel behind it.
  const escape = (event: KeyboardEvent) => {
    if (!asking || event.key !== 'Escape' || event.nativeEvent.isComposing) return;
    event.stopPropagation();
    mic.current?.focus();
    onCancel();
  };
  return (
    <>
      {state === 'consent' && (
        <div className="micPop" role="group" aria-label="Gửi giọng nói" onKeyDown={escape}>
          <p>Âm thanh sẽ được gửi tới Groq để chép thành chữ.</p>
          <button type="button" className="b p" autoFocus onClick={onAgree}>
            Đồng ý
          </button>
          <button type="button" className="b" onClick={onCancel}>
            Thôi
          </button>
        </div>
      )}
      {note && state === 'idle' && (
        <div className="micPop" onKeyDown={escape}>
          <p className="err" role="alert">
            {note}
          </p>
          <button type="button" className="b" onClick={onCancel}>
            Đóng
          </button>
        </div>
      )}
      <button
        ref={mic}
        type="button"
        onKeyDown={escape}
        className={state === 'recording' ? 'mic on' : 'mic'}
        aria-label={state === 'recording' ? 'Dừng ghi âm' : 'Nói'}
        aria-pressed={state === 'recording'}
        disabled={state === 'writing'}
        onClick={onPress}
      >
        <MicIcon />
      </button>
    </>
  );
}
