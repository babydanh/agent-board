/** Dialog: the canvas's modal window. The browser keeps the keyboard inside and closes it on Escape. */

import { type ReactNode, useLayoutEffect, useRef } from 'react';

import type { OrchestraClient } from '../../orchestra/client.js';
import { ClientContext } from '../../orchestra/hooks.js';
import { Icon } from '../components/Icon.js';

interface Props {
  /** What Orchestra's own parts inside talk through. */
  client: OrchestraClient;
  title: string;
  onClose: () => void;
  children: ReactNode;
}

export function Dialog({ client, title, onClose, children }: Props) {
  const ref = useRef<HTMLDialogElement>(null);
  // A layout effect: its cleanup runs while the dialog is still on the page.
  useLayoutEffect(() => {
    const dialog = ref.current;
    if (dialog && !dialog.open) dialog.showModal();
    // Closed before it leaves the page, so the keyboard goes back to the button that opened it.
    return () => dialog?.close();
  }, []);
  return (
    <ClientContext value={client}>
      <dialog
        ref={ref}
        className="cv-dialog"
        aria-label={title}
        onClose={() => !ref.current?.open && onClose()}
      >
        <header>
          <h2>{title}</h2>
          <button type="button" aria-label="Đóng" onClick={onClose}>
            <Icon name="close" />
          </button>
        </header>
        {children}
      </dialog>
    </ClientContext>
  );
}
