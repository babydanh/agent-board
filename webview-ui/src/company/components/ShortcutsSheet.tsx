/**
 * ShortcutsSheet: the keyboard reference, opened with `?`. It lists the shortcut
 * registry grouped by surface, so the keys it shows are the keys the handlers
 * answer to. The caller passes the platform; the sheet does not read navigator.
 */

import { useEffect } from 'react';

import { matchShortcut, shortcutKeyTokens, shortcutsByGroup } from '../shortcuts.js';
import { DialogFrame, Section } from './ui.js';

/** The registry is static, so its grouping is computed once. */
const SECTIONS = shortcutsByGroup();

export interface ShortcutsSheetProps {
  /** Whether keys read as Mac symbols (⌘ ⇧ ⌥ ↵). */
  isMac: boolean;
  onClose: () => void;
}

export function ShortcutsSheet({ isMac, onClose }: ShortcutsSheetProps) {
  // Escape closes the sheet; the registry owns the key, so this stays in step with it.
  useEffect(() => {
    function onKeyDown(event: KeyboardEvent): void {
      if (!matchShortcut('board.escape', event)) return;
      event.preventDefault();
      onClose();
    }
    document.addEventListener('keydown', onKeyDown);
    return () => document.removeEventListener('keydown', onKeyDown);
  }, [onClose]);

  // The frame takes the focus on open and gives it back on close.
  return (
    <DialogFrame title="Phím tắt" scrimLabel="Đóng phím tắt" width={520} onClose={onClose}>
      <div
        className="flex flex-col gap-4"
        title="Áp dụng khi không đang nhập chữ, trừ những phím có ghi khác"
        aria-description="Phím tắt này áp dụng khi không đang nhập chữ, trừ những phím có ghi khác."
      >
        {SECTIONS.map((section) => (
          <Section key={section.group} title={section.label}>
            <dl className="flex flex-col">
              {section.shortcuts.map((def) => (
                <div key={def.id} className="flex items-center justify-between gap-3 py-1">
                  <dt className="min-w-0 text-sm text-text-secondary">{def.label}</dt>
                  <dd className="flex shrink-0 flex-wrap justify-end gap-1">
                    {shortcutKeyTokens(def, isMac).map((token, index) => (
                      <kbd key={`${def.id}-${index}`} className="ui-key">
                        {token}
                      </kbd>
                    ))}
                  </dd>
                </div>
              ))}
            </dl>
          </Section>
        ))}
      </div>
    </DialogFrame>
  );
}
