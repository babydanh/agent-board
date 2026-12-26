/**
 * ConductorDock: the canvas's message box while no session is chosen: whom it writes to, one
 * field, one button. The full box, for any session, is one press away.
 */

import { type CSSProperties, type FormEvent, useState } from 'react';

import { Icon } from '../components/Icon.js';
import { sessionFaceHue } from '../projects/projectTreeView.js';
import { SessionFace } from '../projects/SessionFace.js';
import { drafts, sendDraft } from './conductorDrafts.js';

interface Props {
  id: string;
  name: string;
  /** The head conductor, whose face is its own. */
  head?: boolean;
  /** Resolves with whether it went, and why not. */
  send: (text: string) => Promise<{ ok: boolean; message?: string }>;
  onOpen: () => void;
  onOther: () => void;
}

export function ConductorDock({ id, name, head, send, onOpen, onOther }: Props) {
  const [text, setTyped] = useState(() => drafts.get(id) ?? '');
  const setText = (words: string) => {
    drafts.set(id, words);
    setTyped(words);
  };
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const words = text.trim();
    if (words === '' || busy) return;
    setBusy(true);
    setError('');
    const result = await sendDraft(id, words, send, setText);
    setBusy(false);
    if (!result.ok) setError(result.message ?? 'Chưa gửi được.');
  };
  return (
    <form className="cv-say" onSubmit={(event) => void submit(event)}>
      <button
        type="button"
        className="cv-who"
        style={{ '--face-hue': sessionFaceHue(id) } as CSSProperties}
        onClick={onOpen}
      >
        <SessionFace mood="idle" hue={sessionFaceHue(id)} variant={head ? 'head' : undefined} />
        <span>{name}</span>
      </button>
      <button type="button" className="cv-other" aria-label="Nhắn phiên khác" onClick={onOther}>
        <Icon name="chevron-down" />
      </button>
      <input
        value={text}
        onChange={(event) => setText(event.target.value)}
        placeholder="Giao việc"
        aria-label={`Giao việc cho ${name}`}
        autoComplete="off"
      />
      <button type="submit" className="cv-send" disabled={busy}>
        Gửi
      </button>
      {error && (
        <p className="cv-error" role="alert">
          {error}
        </p>
      )}
    </form>
  );
}
