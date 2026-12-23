import type { ReactNode } from 'react';

import type { Orchestra } from '../../../core/src/orchestra.js';
import { draftKey } from './client.js';
import { SIGN_IN } from './constants.js';
import { useClient, useOrchestra } from './hooks.js';
import { Icon } from './Icon.js';
import { Slot } from './slots.js';

interface Props {
  orchestra: Orchestra;
  jobId?: string;
  placeholder: string;
  className?: string;
  hidden?: boolean;
  /** What the send button says to a screen reader. */
  send: string;
  before?: ReactNode;
}

export function MessageForm(props: Props) {
  const { orchestra, jobId, placeholder, className = '', hidden, send, before } = props;
  const client = useClient();
  const draft = useOrchestra((s) => s.drafts[draftKey(orchestra.id, jobId)]);
  const readOnly = useOrchestra((s) => s.readOnly);
  const trouble = orchestra.state === 'signed_out' ? SIGN_IN : orchestra.error;
  if (readOnly) return null;
  return (
    <div className={`message ${className}`} hidden={hidden}>
      {trouble && <p className="err">{trouble}</p>}
      {draft?.error && (
        <p className="err" role="alert">
          {draft.error}
        </p>
      )}
      <form
        onSubmit={(event) => {
          event.preventDefault();
          client.sendDraft(orchestra.id, jobId);
        }}
      >
        {before}
        <input
          value={draft?.text ?? ''}
          readOnly={draft?.busy}
          placeholder={placeholder}
          aria-label={placeholder}
          autoComplete="off"
          onChange={(event) => client.setDraft(orchestra.id, jobId, event.target.value)}
        />
        <Slot
          name="messageBox"
          props={{
            orchestra,
            jobId,
            text: draft?.text ?? '',
            setText: (text) => client.setDraft(orchestra.id, jobId, text),
          }}
        />
        <button type="submit" className="go" aria-label={send}>
          <Icon name="send" />
        </button>
      </form>
    </div>
  );
}
