/**
 * FloatingNotice: a refusal or a failed action, shown in a small panel under the control
 * that caused it, so the header keeps one row. The panel stays until its close button is
 * pressed or the next attempt replaces it.
 */

import type { ReactNode } from 'react';

import { IconButton } from './ui.js';

export interface FloatingNoticeProps {
  children: ReactNode;
  onClose: () => void;
  /** Which edge of the control the panel hangs from. */
  align: 'left' | 'right';
  testId?: string;
}

export function FloatingNotice({ children, onClose, align, testId }: FloatingNoticeProps) {
  return (
    <div
      role="alert"
      data-testid={testId}
      className={`absolute top-full z-40 mt-1 flex w-max max-w-[min(20rem,calc(100vw-1rem))] items-center gap-2 rounded-xl bg-raised py-1 pr-1 pl-3 text-xs text-warning shadow-lg ring-1 ring-hairline ${
        align === 'left' ? 'left-0' : 'right-0'
      }`}
    >
      <span className="min-w-0 break-words">{children}</span>
      <IconButton icon="close" label="Đóng thông báo" onClick={onClose} />
    </div>
  );
}
