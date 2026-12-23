/**
 * ui: the parts every page, panel, dialog and menu of the Board is built from, in the canvas's
 * visual language (ui.css). They hold no data and know nothing of the company.
 */

import './ui.css';

import {
  type ButtonHTMLAttributes,
  type CSSProperties,
  type InputHTMLAttributes,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
  type Ref,
  type RefObject,
  useEffect,
  useId,
  useRef,
} from 'react';

import type { IconName } from '../iconNames.js';
import { SessionFace } from '../projects/SessionFace.js';
import { Icon } from './Icon.js';

export type Tone = 'plain' | 'accent' | 'good' | 'info' | 'warn' | 'bad';

/** A page of the rail: its name, what can be done with all of it, then its groups. */
export function Page({
  title,
  count,
  actions,
  wide = false,
  testId,
  children,
}: {
  title: string;
  count?: number | undefined;
  actions?: ReactNode;
  /** Uses the whole width, for tables and diffs. */
  wide?: boolean;
  testId?: string;
  children: ReactNode;
}) {
  return (
    <main className="ui-page" data-testid={testId}>
      <header className="ui-page-head">
        <h1 className="ui-title">{title}</h1>
        {count !== undefined && <span className="ui-count">{count}</span>}
        <div className="ui-page-actions">{actions}</div>
      </header>
      <div className="ui-page-body" data-wide={wide}>
        {children}
      </div>
    </main>
  );
}

/** Things that belong together, on their own ground, as a project is on the canvas. */
export function Group({
  title,
  count,
  actions,
  label,
  children,
}: {
  title?: ReactNode;
  count?: number | undefined;
  actions?: ReactNode;
  /** Its spoken name when it shows none. */
  label?: string;
  children: ReactNode;
}) {
  const id = useId();
  const named = title === undefined ? { 'aria-label': label } : { 'aria-labelledby': id };
  return (
    <section className="ui-group" {...named}>
      {(title !== undefined || actions !== undefined) && (
        <header className="ui-group-head">
          <h2 className="ui-group-title" id={id}>
            <span className="min-w-0 truncate">{title}</span>
            {count !== undefined && <span className="ui-count">{count}</span>}
          </h2>
          {actions}
        </header>
      )}
      {children}
    </section>
  );
}

/** A part of a panel or a dialog, under its own name. */
export function Section({
  title,
  aside,
  children,
}: {
  title: ReactNode;
  aside?: ReactNode;
  children: ReactNode;
}) {
  const id = useId();
  return (
    <section className="ui-section" aria-labelledby={id}>
      <h3 className="ui-section-title" id={id}>
        <span className="min-w-0 flex-1 truncate">{title}</span>
        {aside !== undefined && <span className="ui-count">{aside}</span>}
      </h3>
      {children}
    </section>
  );
}

export interface TabItem<T extends string> {
  id: T;
  label: string;
  count?: number | undefined;
}

/** The step an arrow key takes among `count` tabs; null when the key is not theirs. */
function tabStep(key: string, at: number, count: number): number | null {
  if (key === 'ArrowRight') return (at + 1) % count;
  if (key === 'ArrowLeft') return (at - 1 + count) % count;
  if (key === 'Home') return 0;
  if (key === 'End') return count - 1;
  return null;
}

/** The parts of a panel or a page, one shown at a time. */
export function Tabs<T extends string>({
  label,
  items,
  active,
  onPick,
}: {
  label: string;
  items: readonly TabItem<T>[];
  active: T;
  onPick: (id: T) => void;
}) {
  const onKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>): void => {
    const next = tabStep(
      event.key,
      items.findIndex((item) => item.id === active),
      items.length,
    );
    const item = next === null ? undefined : items[next];
    if (next === null || item === undefined) return;
    event.preventDefault();
    onPick(item.id);
    event.currentTarget.querySelectorAll<HTMLElement>('[role=tab]')[next]?.focus();
  };
  return (
    <div className="ui-tabs" role="tablist" aria-label={label} onKeyDown={onKeyDown}>
      {items.map((item) => (
        <button
          key={item.id}
          type="button"
          role="tab"
          aria-selected={item.id === active}
          tabIndex={item.id === active ? 0 : -1}
          className="ui-tab"
          onClick={() => onPick(item.id)}
        >
          {item.label}
          {item.count !== undefined && <span className="ui-count">{item.count}</span>}
        </button>
      ))}
    </div>
  );
}

/** One of a few answers: a filter, a range of time. */
export function Choices<T extends string | number>({
  label,
  items,
  active,
  onPick,
}: {
  label: string;
  items: readonly { id: T; label: string; count?: number | undefined }[];
  active: T;
  onPick: (id: T) => void;
}) {
  return (
    <div className="ui-tabs" role="group" aria-label={label}>
      {items.map((item) => (
        <button
          key={item.id}
          type="button"
          aria-pressed={item.id === active}
          className="ui-tab"
          onClick={() => onPick(item.id)}
        >
          {item.label}
          {item.count !== undefined && <span className="ui-count">{item.count}</span>}
        </button>
      ))}
    </div>
  );
}

/**
 * The words of a row: a face or an icon, its name and one muted line. Put it in a
 * `button.ui-row`, or in a `.ui-row-press` beside the row's own buttons.
 */
export function RowWords({
  lead,
  name,
  meta,
}: {
  lead?: ReactNode;
  name: ReactNode;
  meta?: ReactNode;
}) {
  return (
    <>
      {lead !== undefined && <span className="ui-lead">{lead}</span>}
      <span className="ui-words">
        <span className="ui-name">{name}</span>
        {meta !== undefined && meta !== null && meta !== '' && (
          <span className="ui-meta">{meta}</span>
        )}
      </span>
    </>
  );
}

export function Chip({
  tone = 'plain',
  title,
  children,
}: {
  tone?: Tone;
  title?: string | undefined;
  children: ReactNode;
}) {
  return (
    <span className="ui-chip" data-tone={tone} title={title}>
      <span>{children}</span>
    </span>
  );
}

export interface IconButtonProps extends Omit<
  ButtonHTMLAttributes<HTMLButtonElement>,
  'aria-label' | 'children'
> {
  icon: IconName;
  /** Its spoken name, and its tooltip unless `title` says more. */
  label: string;
  ref?: Ref<HTMLButtonElement>;
}

export function IconButton({ icon, label, className = '', ...rest }: IconButtonProps) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      {...rest}
      className={`ui-icon ${className}`}
    >
      <Icon name={icon} />
    </button>
  );
}

export function SearchBox({
  label,
  onValue,
  ...rest
}: { label: string; onValue: (value: string) => void } & Omit<
  InputHTMLAttributes<HTMLInputElement>,
  'onChange' | 'type'
>) {
  return (
    <span className="ui-search">
      <Icon name="search" />
      <input
        type="search"
        aria-label={label}
        placeholder={label}
        {...rest}
        className="ui-input"
        onChange={(event) => onValue(event.currentTarget.value)}
      />
    </span>
  );
}

/** What happened, in one line, with what to do about it. */
export function Note({
  tone = 'plain',
  testId,
  children,
}: {
  tone?: Tone;
  testId?: string;
  children: ReactNode;
}) {
  return (
    <div
      role={tone === 'bad' ? 'alert' : 'status'}
      className="ui-note"
      data-tone={tone}
      data-testid={testId}
    >
      {children}
    </div>
  );
}

/** Nothing to show: an agent asleep, a few words, and the way on when there is one. */
export function Empty({
  title,
  hint,
  children,
}: {
  title: string;
  hint?: string;
  children?: ReactNode;
}) {
  return (
    <div className="ui-empty">
      <span className="ui-empty-face">
        <SessionFace mood="sleep" hue={210} />
      </span>
      <p className="ui-empty-title">{title}</p>
      {hint !== undefined && <p className="ui-empty-hint">{hint}</p>}
      {children}
    </div>
  );
}

export function Meter({ label, share, tone }: { label: string; share: number; tone?: Tone }) {
  const percent = Math.round(Math.min(1, Math.max(0, share)) * 100);
  const fill = tone === 'bad' ? 'bg-danger' : tone === 'good' ? 'bg-status-success' : undefined;
  return (
    <div
      role="meter"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={percent}
      className="ui-meter flex-1"
    >
      <div className={fill} style={{ width: `${percent}%` }} />
    </div>
  );
}

const STOPS = 'button, input, select, textarea, summary, a[href], [tabindex="0"]';

/** For a dialog whose owner minds no keys: takes the focus, keeps Tab inside, Escape closes it. */
function useDialogKeys(scrim: RefObject<HTMLDivElement | null>, on: boolean, onClose: () => void) {
  useEffect(() => {
    if (!on) return;
    const opener = document.activeElement;
    const dialog = scrim.current?.querySelector('[role="dialog"]');
    if (dialog && !dialog.contains(opener))
      (
        dialog.querySelector<HTMLElement>('textarea, input:not([type="radio"])') ??
        dialog.querySelector<HTMLElement>(STOPS)
      )?.focus();
    return () => {
      if (opener instanceof HTMLElement && opener.isConnected) opener.focus();
    };
  }, [scrim, on]);
  if (!on) return {};
  return {
    onKeyDown: (event: ReactKeyboardEvent<HTMLDivElement>) => {
      if (event.key === 'Escape') {
        event.stopPropagation();
        onClose();
      }
      if (event.key !== 'Tab') return;
      const stops = Array.from(
        event.currentTarget.querySelectorAll<HTMLElement>(`[role="dialog"] :is(${STOPS})`),
      ).filter((stop) => !stop.matches(':disabled') && stop.offsetParent !== null);
      const edge = event.shiftKey ? stops[0] : stops.at(-1);
      if (document.activeElement !== edge) return;
      event.preventDefault();
      (event.shiftKey ? stops.at(-1) : stops[0])?.focus();
    },
  };
}

/** The frame of a dialog. Its owner keeps focus and Escape, as it did. */
export function DialogFrame({
  title,
  titleId,
  closeLabel = 'Đóng',
  scrimLabel,
  closeRef,
  width,
  onClose,
  head,
  foot,
  children,
  ...rest
}: {
  title: ReactNode;
  titleId?: string;
  closeLabel?: string;
  /** The spoken name of the dimmed ground, when the dialog has its own. */
  scrimLabel?: string;
  closeRef?: Ref<HTMLButtonElement>;
  /** In CSS pixels; a phone always gives it the whole width. */
  width?: number;
  onClose: () => void;
  /** Beside the title. */
  head?: ReactNode;
  foot?: ReactNode;
  children: ReactNode;
  ref?: Ref<HTMLDivElement>;
  onKeyDown?: (event: ReactKeyboardEvent<HTMLDivElement>) => void;
  'data-testid'?: string;
  /** For a dialog that takes the focus itself. */
  tabIndex?: number;
}) {
  const ownId = useId();
  const id = titleId ?? ownId;
  const scrim = useRef<HTMLDivElement>(null);
  const keeper = useDialogKeys(scrim, rest.onKeyDown === undefined, onClose);
  // A button that turns disabled drops the focus on the page, out of reach of Escape and Tab.
  useEffect(() => {
    if (document.activeElement !== document.body) return;
    scrim.current?.querySelector<HTMLElement>('[role="dialog"]')?.focus({ preventScroll: true });
  });
  return (
    <div ref={scrim} className="ui-scrim" {...keeper}>
      <button
        type="button"
        aria-label={scrimLabel ?? `${closeLabel} hộp thoại`}
        tabIndex={-1}
        className="ui-scrim-press"
        onClick={onClose}
      />
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby={id}
        className="ui-dialog"
        // A press on its words keeps the focus in the dialog.
        tabIndex={-1}
        style={(width === undefined ? {} : { '--ui-dialog-width': `${width}px` }) as CSSProperties}
        {...rest}
      >
        <header className="ui-dialog-head">
          <h2 id={id} className="ui-dialog-title">
            {title}
          </h2>
          {head}
          <IconButton ref={closeRef} icon="close" label={closeLabel} onClick={onClose} />
        </header>
        <div className="ui-dialog-body">{children}</div>
        {foot !== undefined && <footer className="ui-dialog-foot">{foot}</footer>}
      </div>
    </div>
  );
}
