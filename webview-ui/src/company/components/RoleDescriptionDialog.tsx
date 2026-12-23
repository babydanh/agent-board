/**
 * RoleDescriptionDialog: the note kept on what an agent is for. The parent saves the note and
 * reads the verdict. Saving empty text clears the note, which "Xoá mô tả" does as well. Escape
 * closes the dialog; Ctrl/Cmd+Enter saves it.
 */

import {
  type KeyboardEvent as ReactKeyboardEvent,
  useEffect,
  useId,
  useRef,
  useState,
} from 'react';
import { createPortal } from 'react-dom';

import type { WorkItemAssignee } from '../../../../core/src/messages.js';
import { assigneeKeyOf } from '../assigneeOptions.js';
import { AgentFace } from './AgentFace.js';
import { CompanyButton } from './CompanyButton.js';
import { DialogFrame, Note } from './ui.js';

/** The longest role note the board keeps; the field stops at this length. */
export const ROLE_DESCRIPTION_MAX_CHARS = 1000;

export interface RoleDescriptionDialogProps {
  /** The agent's name, for the title. */
  label: string;
  /** The folder the note belongs to, and the agent it describes; the parent saves it there. */
  workspacePath: string;
  agent: WorkItemAssignee;
  initialDescription: string;
  /** True while the parent waits for the server's verdict; the save is then disabled. */
  pending?: boolean;
  /** The reason the last save was refused, shown in the dialog; null when there is none. */
  notice?: string | null;
  onSave(description: string): void;
  onClose(): void;
}

export function RoleDescriptionDialog({
  label,
  agent,
  initialDescription,
  pending = false,
  notice = null,
  onSave,
  onClose,
}: RoleDescriptionDialogProps) {
  const [text, setText] = useState(initialDescription);
  const [opener] = useState<Element | null>(() => document.activeElement);
  const textRef = useRef<HTMLTextAreaElement>(null);
  const formId = useId();

  useEffect(() => {
    textRef.current?.focus();
  }, []);

  // Focus goes back to the control that opened the dialog.
  useEffect(() => {
    return () => {
      if (opener instanceof HTMLElement && opener.isConnected) opener.focus();
    };
  }, [opener]);

  function onKeyDown(event: ReactKeyboardEvent<HTMLDivElement>): void {
    if (event.nativeEvent.isComposing) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      onClose();
    } else if (event.key === 'Enter' && (event.ctrlKey || event.metaKey) && !pending) {
      event.preventDefault();
      onSave(text.trim());
    }
  }

  const dialog = (
    <div className="company-ui">
      <DialogFrame
        title={`Mô tả vai trò của ${label}`}
        titleId="role-description-title"
        scrimLabel="Đóng mô tả vai trò"
        width={420}
        tabIndex={-1}
        onClose={onClose}
        onKeyDown={onKeyDown}
        head={
          <AgentFace id={agent.paneId ?? agent.sessionId ?? assigneeKeyOf(agent)} tone="idle" />
        }
        foot={
          <>
            {initialDescription === '' ? null : (
              <CompanyButton
                type="button"
                variant="danger"
                className="mr-auto"
                disabled={pending}
                onClick={() => onSave('')}
              >
                Xoá mô tả
              </CompanyButton>
            )}
            <CompanyButton type="button" onClick={onClose}>
              Huỷ
            </CompanyButton>
            <CompanyButton type="submit" form={formId} variant="accent" disabled={pending}>
              Lưu
            </CompanyButton>
          </>
        }
      >
        <form
          id={formId}
          onSubmit={(event) => {
            event.preventDefault();
            if (!pending) onSave(text.trim());
          }}
          className="flex flex-col gap-2"
        >
          <label className="ui-field">
            Mô tả
            <textarea
              ref={textRef}
              value={text}
              rows={5}
              maxLength={ROLE_DESCRIPTION_MAX_CHARS}
              disabled={pending}
              placeholder="Agent này làm gì?"
              title="Ghi rõ agent này làm gì, để bạn nhớ khi giao việc."
              onChange={(event) => setText(event.target.value)}
              className="ui-input"
            />
          </label>
          <p className="self-end text-2xs text-text-muted tabular-nums">
            {text.length}/{ROLE_DESCRIPTION_MAX_CHARS}
          </p>
          {notice ? <Note tone="bad">{notice}</Note> : null}
        </form>
      </DialogFrame>
    </div>
  );
  return createPortal(dialog, document.body);
}
