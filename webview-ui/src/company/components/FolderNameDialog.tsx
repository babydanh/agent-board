/**
 * FolderNameDialog: renames a folder's display name. An empty name clears it, and the
 * folder then shows its own name again. The name rules are checked here only for an
 * inline hint; the server's refusal is what the dialog reports.
 */

import {
  type FormEvent,
  type KeyboardEvent as ReactKeyboardEvent,
  useEffect,
  useId,
  useRef,
  useState,
} from 'react';
import { createPortal } from 'react-dom';

import { failureNotice } from '../commandResults.js';
import type { CompanyClient } from '../companyClient.js';
import { defaultFolderName, folderNameError } from '../folderName.js';
import { CompanyButton } from './CompanyButton.js';
import { DialogFrame, Note } from './ui.js';

export interface FolderNameDialogProps {
  client: CompanyClient;
  /** The folder's canonical path, as the server sent it. */
  path: string;
  /** The display name the folder has now; null when it has none and shows its own name. */
  currentName: string | null;
  onClose: () => void;
}

const RENAME_FALLBACK = 'Chưa đổi được tên thư mục.';
const CLEAR_HINT = 'Để trống để bỏ tên hiển thị và dùng tên thư mục.';

export function FolderNameDialog({ client, path, currentName, onClose }: FolderNameDialogProps) {
  const [name, setName] = useState(currentName ?? defaultFolderName(path));
  const [pending, setPending] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [opener] = useState<Element | null>(() => document.activeElement);
  const inputRef = useRef<HTMLInputElement>(null);
  const formId = useId();
  const problem = name.trim() === '' ? null : folderNameError(name.trim());

  useEffect(() => {
    inputRef.current?.focus();
    inputRef.current?.select();
  }, []);

  useEffect(() => {
    return () => {
      if (opener instanceof HTMLElement && opener !== document.body && opener.isConnected) {
        opener.focus();
      }
    };
  }, [opener]);

  async function save(event: FormEvent<HTMLFormElement>): Promise<void> {
    event.preventDefault();
    if (pending || problem !== null) return;
    setPending(true);
    setNotice(null);
    const verdict = await client.waitForCommand(client.renameFolder(path, name.trim()));
    if (verdict.ok) {
      onClose();
      return;
    }
    setPending(false);
    setNotice(failureNotice(verdict, RENAME_FALLBACK));
  }

  function onKeyDown(event: ReactKeyboardEvent<HTMLDivElement>): void {
    if (event.key !== 'Escape' || event.nativeEvent.isComposing) return;
    event.preventDefault();
    event.stopPropagation();
    onClose();
  }

  const dialog = (
    // The company scale (spacing, text sizes) and reduced motion live on .company-ui.
    <div className="company-ui">
      <DialogFrame
        title="Đổi tên thư mục"
        titleId="folder-name-title"
        scrimLabel="Đóng đổi tên"
        width={360}
        onClose={onClose}
        onKeyDown={onKeyDown}
        foot={
          <>
            <CompanyButton type="button" onClick={onClose}>
              Hủy
            </CompanyButton>
            <CompanyButton
              type="submit"
              form={formId}
              variant="accent"
              disabled={pending || problem !== null}
            >
              Lưu
            </CompanyButton>
          </>
        }
      >
        <p className="truncate font-mono text-xs text-text-muted" title={path}>
          {path}
        </p>
        <form id={formId} onSubmit={save} className="flex flex-col gap-2">
          <label className="ui-field">
            Tên hiển thị
            <input
              ref={inputRef}
              aria-describedby="folder-name-hint"
              aria-invalid={problem !== null}
              value={name}
              disabled={pending}
              placeholder={defaultFolderName(path)}
              title={CLEAR_HINT}
              onChange={(event) => setName(event.target.value)}
              className="ui-input"
            />
          </label>
          <p id="folder-name-hint" className={problem === null ? 'sr-only' : 'text-xs text-danger'}>
            {problem ?? CLEAR_HINT}
          </p>
          {notice !== null && <Note tone="bad">{notice}</Note>}
        </form>
      </DialogFrame>
    </div>
  );

  return createPortal(dialog, document.body);
}
